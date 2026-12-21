use super::models::ModelPicker;
use super::*;
use amplefile_core::{ChatMessage, ChatSummary};
use amplefile_engine::{TurnRecord, TurnRequest};
use amplefile_host::HostClient;
use gpui_component::input::{InputEvent, InputState};
use std::{io, time::Duration};

enum SendError {
    NeedsAiSetup,
    Prepare(io::Error),
    Transport(io::Error),
}

impl From<io::Error> for SendError {
    fn from(error: io::Error) -> Self {
        Self::Transport(error)
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum PanelTab {
    Info,
    History,
    Chat,
}

#[derive(Clone, Copy)]
pub(super) enum NoticeRetry {
    Read,
    Send,
}

pub struct ChatPanel {
    pub(super) branches: crate::child_chats::Branches,
    pub(super) drafts: chat_drafts::Drafts,
    pub(super) reading_places: crate::transcript::ReadingPlaces,
    pub(super) worker_registry: chat_mentions::WorkerRegistry,
    pub(super) agent_state: agent::State,
    pub(super) agent_history: Option<agent::History>,
    pub input: Entity<InputState>,
    hint: String,
    hint_layout: Option<(gpui::Pixels, u64)>,
    hint_pending: bool,
    pub has_message: bool,
    pub(super) draft_write: Option<gpui::Task<()>>,
    pub(super) delivery: crate::chat_delivery::Delivery,
    pub(super) mentions: crate::chat_mentions::Menu,
    pub(super) role_purposes: crate::chat_mentions::RolePurposes,
    pub id: String,
    pub child: Option<amplefile_engine::ChildChat>,
    pub chats: Vec<ChatSummary>,
    pub messages: Vec<ChatMessage>,
    pub(super) expanded_steps: BTreeSet<String>,
    pub(super) mounted_steps: std::cell::RefCell<HashMap<String, std::time::Instant>>,
    pub(super) reply_files: HashMap<String, Vec<crate::chat_steps::ReplyFile>>,
    pub turns: Vec<TurnRecord>,
    pub(super) announcement: crate::chat_views::announcement::State,
    pub models: ModelPicker,
    pub pictures: crate::chat_pictures::Pictures,
    pub form: Option<crate::interactions::AnswerForm>,
    pub(super) answer_drafts: crate::interactions::AnswerDrafts,
    pub questions: crate::person_questions::Questions,
    pub refs: crate::attachments::References,
    pub transcript: crate::transcript::Transcript,
    pub(super) swap: crate::motion::chat::ChatSwap,
    pub(super) send_focus: FocusHandle,
    pub(super) composer_motion: crate::motion::ComposerMotion,
    pub(super) send_motion: std::cell::RefCell<crate::motion::SendMotion>,
    pub file_links: Option<Entity<crate::chat_file_links::FileLinks>>,
    pub busy: bool,
    pub stopping: bool,
    pub opening: bool,
    pub unavailable: bool,
    pub copied_message: Option<(String, std::time::Instant)>,
    /// Enter during the initial read belongs to this exact Chat and draft.
    pub deferred_send: Option<(String, Vec<String>, gpui::AnyWindowHandle)>,
    pub tab: PanelTab,
    pub return_to_history: bool,
    pub error: Option<String>,
    pub(super) retry_error: Option<(String, NoticeRetry)>,
    pub history: Vec<crate::history_panel::Row>,
    history_target: Option<(String, Option<PathBuf>)>,
    pub history_expanded: bool,
    pub history_read_error: Option<String>,
    pub history_loading: bool,
    pub history_ticket: u64,
    pub restoring: bool,
    pub history_undo: Option<crate::history_panel::Restore>,
    pub history_undo_token: Option<Uuid>,
    pub(super) history_toast: Option<(Uuid, String)>,
    pub worker_changes: Option<crate::history_panel::WorkerReceipt>,
    pub receipt_scope: Option<String>,
    pub other_workers: BTreeSet<Uuid>,
    pub receipt_ticket: u64,
    pub generation: u64,
    pub events: Option<gpui::Task<()>>,
    watching: BTreeSet<Uuid>,
}

impl ChatPanel {
    fn composer(
        value: String,
        placeholder: &str,
        window: &mut Window,
        cx: &mut Context<FileManager>,
    ) -> Entity<InputState> {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(1, 5)
                .placeholder(placeholder.to_owned())
                .default_value(value)
        });
        cx.subscribe_in(&input, window, |this, source, ev, _, cx| {
            if source != &this.chat.input {
                return;
            }
            if matches!(ev, InputEvent::Change) {
                let addressing_changed = this.refresh_draft_addressing(cx);
                let has_message = !this.chat.input.read(cx).value().trim().is_empty();
                let message_changed = this.chat.has_message != has_message;
                this.chat.has_message = has_message;
                this.schedule_draft_write(cx);
                // Whitespace also counts as a draft for Generate Automation Ideas.
                if message_changed
                    || (this.chat.tab == PanelTab::Info && !has_message)
                    || addressing_changed
                    || this.accessibility.is_listening()
                {
                    cx.notify();
                }
            }
        })
        .detach();
        cx.observe_in(&input, window, |this, source, window, cx| {
            if source == this.chat.input {
                this.refresh_worker_mentions(window, cx);
            }
        })
        .detach();
        let focus = input.read(cx).focus_handle(cx);
        let source = input.downgrade();
        cx.on_blur(&focus, window, move |this, _, cx| {
            if source
                .upgrade()
                .is_some_and(|source| source == this.chat.input)
            {
                this.dismiss_worker_mentions(cx);
            }
        })
        .detach();
        input
    }

    /// Each conversation gets its own input. set_value alone leaves the
    /// previous composer's undo and redo stacks attached to the new Chat.
    pub(super) fn load_text(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<FileManager>,
    ) {
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        self.has_message = !text.trim().is_empty();
        self.input = Self::composer(text, &self.hint, window, cx);
        if focused {
            self.input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn restore_draft(
        &mut self,
        key: &(String, String),
        draft: crate::attachments::Draft,
        window: &mut Window,
        cx: &mut Context<FileManager>,
    ) {
        self.refs.items = draft.items;
        let position = self.drafts.carets.take(key, &draft.text);
        if !draft.text.is_empty() {
            self.load_text(draft.text, window, cx);
            crate::chat_drafts::place_caret(&self.input, position, window, cx);
        }
    }

    pub fn new(agent: bool, window: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let input = Self::composer(String::new(), "", window, cx);
        Self {
            branches: Default::default(),
            drafts: Default::default(),
            reading_places: Default::default(),
            worker_registry: Default::default(),
            agent_state: Default::default(),
            agent_history: agent.then(|| agent::History::new(window, cx)),
            input,
            hint: String::new(),
            hint_layout: None,
            hint_pending: false,
            has_message: false,
            draft_write: None,
            delivery: Default::default(),
            mentions: Default::default(),
            role_purposes: Default::default(),
            id: String::new(),
            child: None,
            chats: vec![],
            messages: vec![],
            expanded_steps: BTreeSet::new(),
            mounted_steps: Default::default(),
            reply_files: HashMap::new(),
            turns: vec![],
            announcement: Default::default(),
            models: ModelPicker::new(window, cx),
            pictures: Default::default(),
            form: None,
            answer_drafts: Default::default(),
            questions: Default::default(),
            refs: Default::default(),
            transcript: crate::transcript::Transcript::new(cx.focus_handle(), cx.weak_entity()),
            swap: Default::default(),
            send_focus: cx.focus_handle().tab_stop(true),
            composer_motion: Default::default(),
            send_motion: Default::default(),
            file_links: None,
            busy: false,
            stopping: false,
            opening: false,
            unavailable: false,
            copied_message: None,
            deferred_send: None,
            tab: PanelTab::Info,
            return_to_history: false,
            error: None,
            retry_error: None,
            history: vec![],
            history_target: None,
            history_ticket: 0,
            history_expanded: false,
            history_read_error: None,
            history_loading: false,
            restoring: false,
            history_undo: None,
            history_undo_token: None,
            history_toast: None,
            worker_changes: Default::default(),
            receipt_scope: None,
            other_workers: BTreeSet::new(),
            receipt_ticket: 0,
            generation: 0,
            events: None,
            watching: BTreeSet::new(),
        }
    }
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<FileManager>) {
        self.return_to_history |= self.tab == PanelTab::History;
        self.clear_conversation(window, cx);
        self.chats.clear();
        self.tab = PanelTab::Info;
        self.history.clear();
        self.history_target = None;
        self.history_ticket += 1;
        self.history_expanded = false;
        self.history_read_error = None;
        self.history_loading = false;
        self.restoring = false;
        self.history_undo = None;
        self.history_undo_token = None;
        self.history_toast = None;
        self.worker_changes = Default::default();
        self.receipt_scope = None;
        self.other_workers.clear();
        self.receipt_ticket += 1;
    }

    pub(super) fn clear_conversation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<FileManager>,
    ) {
        self.events = None;
        self.draft_write = None;
        self.pictures = Default::default();
        self.watching.clear();
        self.generation += 1;
        self.file_links = None;
        self.id.clear();
        self.child = None;
        self.messages.clear();
        self.expanded_steps.clear();
        self.mounted_steps.get_mut().clear();
        self.transcript.message_entrance = Default::default();
        self.transcript.reply_entrance = Default::default();
        self.reply_files.clear();
        self.turns.clear();
        self.announcement = Default::default();
        self.transcript.load(&[], &[]);
        self.error = None;
        self.retry_error = None;
        self.busy = false;
        self.stopping = false;
        self.opening = false;
        self.unavailable = false;
        self.copied_message = None;
        self.deferred_send = None;
        self.models.reset();
        self.stash_answers(None, cx);
        self.questions = Default::default();
        self.refs = Default::default();
        self.mentions = Default::default();
        self.role_purposes = Default::default();
        self.delivery = Default::default();
        self.load_text(String::new(), window, cx);
    }
    pub fn running(&self) -> Option<Uuid> {
        self.turns
            .iter()
            .find(|turn| !turn.status.is_terminal())
            .map(|turn| turn.request.id)
    }
}

impl FileManager {
    pub fn composer_hint(&self) -> String {
        if self.agent {
            crate::agent::MESSAGE_HINT.into()
        } else if self.chat.tab == PanelTab::Chat {
            if self.draft_for_next_message() {
                "Draft for Next Message".into()
            } else {
                "Message Worker".into()
            }
        } else {
            match self.reference_summary() {
                (1, Some((_, true))) => "Work on this folder".into(),
                (1, Some(_)) => "Work on this file".into(),
                (n, _) if n > 1 => format!("Work on these {n} items"),
                _ if self.nav.folder.is_some() => format!("Work in {}", self.nav.place_name()),
                _ => String::new(),
            }
        }
    }

    fn hint_layout(&self, window: &Window) -> (gpui::Pixels, u64) {
        let width =
            amplefile_desktop::ui::Field::composer_text_width(self.panel_width(window).into());
        (width, crate::appearance::revision())
    }

    pub(super) fn resize_composer_hint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.agent && self.chat.hint_layout != Some(self.hint_layout(window)) {
            self.refresh_composer_hint(window, cx);
        }
    }

    pub(super) fn refresh_composer_hint(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use amplefile_desktop::ui::{Field, tokens::Text};
        let mut hint = self.composer_hint();
        if !self.agent {
            let layout = self.hint_layout(window);
            self.chat.hint_layout = Some(layout);
            if !hint.is_empty() {
                hint = Field::composer_placeholder(
                    hint,
                    layout.0,
                    crate::appearance::interface_family(),
                    crate::appearance::ui().metrics.font(Text::Body),
                    window,
                );
            }
        }
        if self.chat.hint != hint {
            self.chat.hint.clone_from(&hint);
            self.chat
                .input
                .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
    }

    pub(super) fn invalidate_composer_hint(&mut self, cx: &mut Context<Self>) {
        if self.agent || std::mem::replace(&mut self.chat.hint_pending, true) {
            return;
        }
        let window = self.window;
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, w, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.chat.hint_pending = false;
                    view.refresh_composer_hint(w, cx);
                });
            });
        });
    }

    pub fn stash_draft(&mut self, cx: &mut Context<Self>) {
        self.update_agent_draft_presence(cx);
        self.flush_chat_draft(cx);
        if self.chat.id.is_empty() || self.chat.child.is_some() {
            return;
        }
        if let Some((_, scope)) = self.chat_context() {
            let key = (scope, self.chat.id.clone());
            if self.chat.tab == PanelTab::Chat && !self.chat.opening && !self.chat.unavailable {
                if let Some(place) = self
                    .chat
                    .transcript
                    .reading_place(&self.chat.messages, &self.chat.turns)
                {
                    self.chat.reading_places.insert(key.clone(), place);
                } else {
                    self.chat.reading_places.remove(&key);
                }
            }
            let input = self.chat.input.read(cx);
            self.chat.drafts.carets.save(&key, input);
            let value = input.value().to_string();
            if value.is_empty() && self.chat.refs.items.is_empty() {
                self.chat.drafts.by_chat.remove(&key);
                if self.chat.tab != PanelTab::Chat {
                    self.chat
                        .drafts
                        .folder_ids
                        .remove(&(key.0, self.nav.path.clone()));
                }
            } else {
                if self.chat.tab != PanelTab::Chat {
                    self.chat
                        .drafts
                        .folder_ids
                        .insert((key.0.clone(), self.nav.path.clone()), self.chat.id.clone());
                }
                self.chat.drafts.by_chat.insert(
                    key,
                    crate::attachments::Draft {
                        text: value,
                        items: self.chat.refs.items.clone(),
                    },
                );
            }
        }
    }
    pub fn back_label(&self) -> &'static str {
        if self.chat.return_to_history {
            "Back to History"
        } else {
            "Back to Info"
        }
    }

    pub fn restore_folder_composer(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = &self.nav.folder else {
            return;
        };
        let id = self
            .chat
            .drafts
            .folder_composer(folder, &self.nav.path)
            .unwrap_or_else(|| format!("conversation-{}", Uuid::new_v4()));
        let key = (folder.id.clone(), id.clone());
        let draft = self
            .chat
            .drafts
            .by_chat
            .get(&key)
            .cloned()
            .unwrap_or_default();
        self.chat.id = id;
        self.chat.restore_draft(&key, draft, w, cx);
        self.refresh_draft_addressing(cx);
        self.refresh_composer_hint(w, cx);
        self.read_saved_model(false, cx);
        self.refresh_folder_suggestions(cx);
    }

    pub fn show_folder_panel(&mut self, history: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.agent {
            return;
        }
        let tab = if history && self.nav.folder.is_some() {
            PanelTab::History
        } else {
            PanelTab::Info
        };
        if self.nav.folder.is_some() {
            self.chat.return_to_history = history;
        }
        if self.chat.tab == PanelTab::Chat {
            self.stash_draft(cx);
            if let Some(folder) = &self.nav.folder {
                self.chat.drafts.last_chat.remove(&folder.id);
            }
            self.chat.clear_conversation(w, cx);
            self.chat.tab = PanelTab::Info;
            self.restore_folder_composer(w, cx);
            if self.nav.front_tab {
                self.focus.focus(w);
            }
        }
        if tab == PanelTab::History {
            self.show_history(cx);
        } else {
            self.chat.tab = PanelTab::Info;
            self.refresh_item_info(cx);
            self.read_smart_search(cx);
        }
        cx.notify();
    }

    pub fn new_worker_message(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav.folder.is_none() {
            return;
        }
        self.inspector.visible = true;
        let history = self.chat.tab == PanelTab::History
            || (self.chat.tab == PanelTab::Chat && self.chat.return_to_history);
        self.show_folder_panel(history, w, cx);
        self.chat.input.update(cx, |input, cx| input.focus(w, cx));
    }

    pub(super) fn enter_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.tab != PanelTab::Chat {
            self.cancel_size_walk();
            self.chat.return_to_history = self.chat.tab == PanelTab::History;
            self.chat.tab = PanelTab::Chat;
            self.refresh_folder_suggestions(cx);
        }
        self.refresh_composer_hint(window, cx);
    }

    pub fn open_chat(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.load_chat(id, true, window, cx);
    }

    pub fn restore_chat(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.load_chat(id, false, window, cx);
    }

    fn load_chat(
        &mut self,
        id: String,
        focus_chat: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((root, folder_id)) = self.chat_context() else {
            return;
        };
        let child = self.chat.branches.find(&folder_id, &id).cloned();
        let Some((log, root_chat)) = self.chat.branches.lineage(&folder_id, &id) else {
            return;
        };
        let (id, root_chat) = (log.to_owned(), root_chat.to_owned());
        self.stash_draft(cx);
        self.cancel_size_walk();
        self.chat.clear_conversation(window, cx);
        self.chat.child = child;
        if self.agent {
            let _ =
                crate::preferences::write(&self.state.join("native-window/agent-chat.json"), &id);
        }
        self.chat
            .drafts
            .last_chat
            .insert(folder_id.clone(), root_chat);
        self.chat.id = id.clone();
        self.invalidate_agent_history(cx);
        self.update_agent_reference_checks();
        // Restoring a Chat also restores its panel state. Only an explicit
        // open should expose the transcript and allow it to count as read.
        if focus_chat {
            self.inspector.visible = true;
        }
        self.chat.busy = true;
        self.chat.opening = true;
        let generation = self.chat.generation;
        let key = (folder_id.clone(), id.clone());
        // A first send may have settled after the tab session was saved.
        // The transcript now owns this id. Only a Chat draft belongs here.
        if !self.agent && self.chat.drafts.forget_folder_composer(&key) {
            self.chat.drafts.by_chat.remove(&key);
            cx.emit(tabs::TabEvent::FolderDraftChanged);
        }
        let value = self
            .chat
            .drafts
            .by_chat
            .get(&key)
            .cloned()
            .or_else(|| crate::chat_drafts::read(&self.state, &key))
            .unwrap_or_default();
        self.chat.restore_draft(&key, value, window, cx);
        self.refresh_draft_addressing(cx);
        self.enter_chat(window, cx);
        self.read_saved_model(false, cx);
        if focus_chat {
            self.focus_chat(window, cx);
        }
        self.observe_chat(root, folder_id, id, generation, true, cx);
        cx.notify()
    }

    // Restore focus while the submitting window is still active. The
    // transient form can disappear as soon as its answer is sent.
    pub(super) fn focus_chat(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.child.is_some() || self.chat_archived() {
            self.chat.transcript.focus.focus(window);
        } else {
            self.chat
                .input
                .update(cx, |state, cx| state.focus(window, cx));
        }
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.unavailable
            || self.agent && (self.agent_send_pending() || self.chat.opening)
            || self.chat.child.is_some()
            || self.chat_archived()
        {
            return;
        }
        let prompt = self.chat.input.read(cx).value().trim().to_owned();
        if self.chat.opening && !prompt.is_empty() && self.chat.refs.checking == 0 {
            self.chat.deferred_send =
                Some((prompt, self.effective_references(), window.window_handle()));
            cx.notify();
            return;
        }
        if self.chat.busy || self.chat.refs.checking > 0 || prompt.is_empty() {
            return;
        }
        if let Some(instructions) = prompt.strip_prefix("/compact")
            && instructions.chars().next().is_none_or(char::is_whitespace)
        {
            let extra = instructions.trim();
            self.compact_current_chat(
                (!extra.is_empty()).then(|| extra.to_owned()),
                Some(prompt),
                window,
                cx,
            );
            return;
        }
        if self.chat.running().is_some() {
            self.send_during_turn(prompt, window, cx);
            return;
        }
        if !self.blocks_new_message() {
            self.start_message(prompt, true, window, cx);
        }
    }

    pub(super) fn send_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.busy || self.request_stop_task().is_some() || self.chat_archived() {
            return;
        }
        self.start_message("Continue where you left off.".into(), false, window, cx);
    }

    fn start_message(
        &mut self,
        prompt: String,
        consume_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((cwd, scope)) = self.chat_context() else {
            return;
        };
        let agent = self.agent;
        let chat_id = self.chat.id.clone();
        if self.chat.events.is_none() {
            self.observe_chat(
                cwd.clone(),
                scope.clone(),
                chat_id.clone(),
                self.chat.generation,
                false,
                cx,
            );
        }
        if agent && consume_draft {
            self.submit_agent_message(&prompt, window, cx);
            return;
        }
        let addressed = self.addressed_workers(&prompt);
        let message = prompt.clone();
        let saved_draft_refs = self.chat.refs.items.clone();
        let references = if consume_draft {
            self.effective_references()
        } else {
            Vec::new()
        };
        let send_refs = references.clone();
        // The references the person saw in Info travel with the draft into
        // its Chat. A failed first send can therefore be retried unchanged.
        if consume_draft {
            self.chat.refs.drop_error = None;
            self.chat.refs.items = references.clone();
        }
        let key = (scope.clone(), self.chat.id.clone());
        let generation = self.chat.generation;
        let state = self.state.clone();
        self.chat.busy = true;
        self.chat.error = None;
        self.chat.retry_error = None;
        self.chat.models.open = false;
        let work = cx.background_executor().spawn(async move {
            let client = HostClient::launch(&state).map_err(SendError::Prepare)?;
            let choice = client
                .resolve_model(Some(&scope), Some(&chat_id))
                .map_err(|error| {
                    if error.kind() == io::ErrorKind::NotConnected {
                        SendError::NeedsAiSetup
                    } else {
                        SendError::Prepare(error)
                    }
                })?;
            let request = TurnRequest {
                id: Uuid::new_v4(),
                chat_id,
                cwd,
                harness: choice.id,
                model: Some(choice.model.clone()),
                prompt: message,
            };
            Ok::<_, SendError>((
                if agent {
                    client.start_agent_message(request, send_refs, addressed)?
                } else {
                    client.start_worker_message(request, &scope, send_refs, addressed)?
                },
                choice,
            ))
        });
        cx.spawn_in(window, async move |this, window| {
            let result = work.await;
            let _ = this.update_in(window, |this, window, cx| {
                if result.is_ok() {
                    if this.agent {
                        this.refresh_chat_list(cx);
                    } else {
                        this.read_sidebar_chats(true, cx);
                    }
                }
                if consume_draft
                    && result.is_ok()
                    && this.chat.drafts.by_chat.get(&key).is_some_and(|s| {
                        s.text.trim() == prompt
                            && (s.items == saved_draft_refs || s.items == references)
                    })
                {
                    this.chat.drafts.by_chat.remove(&key);
                    let _ = crate::chat_drafts::write(&this.state, &key, None);
                    if !this.agent
                        && this.chat.generation != generation
                        && this.chat.drafts.forget_folder_composer(&key)
                    {
                        cx.emit(tabs::TabEvent::FolderDraftChanged);
                    }
                }
                if this.chat.generation != generation {
                    return;
                }
                this.chat.busy = false;
                match result {
                    Ok((turn, choice)) => {
                        if !this.agent && this.chat.tab != PanelTab::Chat {
                            this.chat.drafts.forget_folder_composer(&key);
                            cx.emit(tabs::TabEvent::FolderDraftChanged);
                        }
                        this.enter_chat(window, cx);
                        self::clear_sent_references(&mut this.chat.refs.items, &references);
                        this.chat.models.selected = Some(choice);
                        if consume_draft && this.chat.input.read(cx).value().trim() == prompt {
                            this.chat
                                .input
                                .update(cx, |state, cx| state.set_value("", window, cx));
                        }
                        let id = turn.request.id;
                        this.chat
                            .drafts
                            .last_chat
                            .insert(key.0.clone(), key.1.clone());
                        if !this.chat.turns.iter().any(|r| r.request.id == id) {
                            this.chat.turns.push(turn);
                        }
                        this.chat.transcript.update(&this.chat.turns, true);
                        this.refresh_composer_hint(window, cx);
                        this.watch(id, cx);
                    }
                    Err(SendError::NeedsAiSetup) => {
                        if agent {
                            this.open_composer_settings(true, window, cx);
                        } else {
                            this.open_panel_ai_setup(window, cx);
                        }
                    }
                    Err(SendError::Prepare(error)) => {
                        let message = error.to_string();
                        if consume_draft && this.chat.input.read(cx).value().trim() == prompt {
                            this.chat.retry_error = Some((message.clone(), NoticeRetry::Send));
                        }
                        this.chat.error = Some(message);
                    }
                    Err(SendError::Transport(error)) => this.chat.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn refresh_chat_list(&mut self, cx: &mut Context<Self>) {
        if self.agent {
            self.read_agent_chat_list(cx);
            return;
        }
        let Some((root, id)) = self.chat_context() else {
            return;
        };
        let read = cx
            .background_executor()
            .spawn(async move { amplefile_core::list_chats(&root) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat_context().is_some_and(|(_, scope)| scope == id) {
                    match result {
                        Ok(chats) => this.chat.chats = chats,
                        Err(e) => this.chat.error = Some(e.to_string()),
                    }
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub(super) fn watch(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if !self.chat.watching.insert(id) {
            return;
        }
        let state = self.state.clone();
        let generation = self.chat.generation;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let state = state.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { HostClient::connect(&state)?.get(id) })
                    .await;
                let keep = this.update(cx, |this, cx| {
                    if this.chat.generation != generation {
                        return false;
                    }
                    match result {
                        Ok(turn) => {
                            let done = turn.status.is_terminal();
                            this.sync_native_children(&turn, cx);
                            if let Some(current) =
                                this.chat.turns.iter_mut().find(|t| t.request.id == id)
                                && (!current.status.is_terminal() || turn.status.is_terminal())
                                && (turn.status.is_terminal()
                                    || current.reply.len() <= turn.reply.len())
                                && (current.reply != turn.reply
                                    || current.status != turn.status
                                    || current.error != turn.error
                                    || current.history_notices != turn.history_notices
                                    || current.can_steer != turn.can_steer
                                    || current.advertised_compaction != turn.advertised_compaction
                                    || current
                                        .file_changes
                                        .as_ref()
                                        .map(|x| &x.after_checkpoint_id)
                                        != turn
                                            .file_changes
                                            .as_ref()
                                            .map(|x| &x.after_checkpoint_id)
                                    || current.native_children != turn.native_children
                                    || current.native_question != turn.native_question
                                    || current.tools != turn.tools
                                    || current.interaction != turn.interaction)
                            {
                                *current = turn;
                                this.chat.transcript.update(&this.chat.turns, false);
                                this.invalidate_composer_hint(cx);
                                cx.notify();
                            }
                            if done {
                                this.chat.stopping = false;
                                this.chat.watching.remove(&id);
                                this.refresh_chat_list(cx);
                            }
                            !done
                        }
                        Err(e) => {
                            this.chat.watching.remove(&id);
                            this.chat.error = Some(e.to_string());
                            cx.notify();
                            false
                        }
                    }
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }
    pub fn stop(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.chat.stopping {
            return;
        }
        let Some(id) = self.request_stop_task() else {
            return;
        };
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        let chat = self.chat.id.clone();
        let key = (scope.clone(), chat.clone());
        let queue_version = self.stoppable_queue_version();
        let state = self.state.clone();
        let generation = self.chat.generation;
        let agent = self.agent;
        self.chat.stopping = true;
        cx.notify();
        let stop = cx.background_executor().spawn(async move {
            let host = HostClient::connect(&state)?;
            let taken = queue_version.and_then(|version| {
                host.edit_chat_queue(&scope, &chat, version, None)
                    .ok()?
                    .taken
            });
            let stopped = if agent {
                host.management(
                    Uuid::new_v4(),
                    amplefile_host::ManagementAct::StopAgent {
                        task: id.to_string(),
                    },
                    amplefile_host::Surface::Popover,
                )
                .map(|receipt| {
                    if receipt["stopped"] == false {
                        return Some("The work had already ended.".to_owned());
                    }
                    let mut names = Vec::new();
                    if receipt["ampleFileAgentAborted"] == true {
                        names.push("AmpleFile Agent".to_owned());
                    }
                    names.extend(receipt["children"].as_array().into_iter().flatten().map(
                        |child| {
                            child["connectedFolderName"]
                                .as_str()
                                .unwrap_or("Worker")
                                .to_owned()
                        },
                    ));
                    (!names.is_empty()).then(|| format!("Stopped {}", names.join(", ")))
                })
            } else {
                host.stop(id).map(|_| None)
            };
            Ok::<_, io::Error>((taken, stopped))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = stop.await;
            let _ = this.update_in(cx, |v, w, cx| {
                let current = v.chat.generation == generation;
                let stopped = match result {
                    Ok((taken, stopped)) => {
                        if let Some(taken) = taken {
                            v.restore_from_queue(key, taken, current, w, cx);
                        }
                        stopped
                    }
                    Err(error) => Err(error),
                };
                if current {
                    match stopped {
                        Ok(Some(notice)) => {
                            v.chat.stopping = false;
                            v.chat.error = Some(notice);
                        }
                        Ok(None) => {}
                        Err(error) => {
                            v.chat.stopping = false;
                            v.chat.error = Some(error.to_string());
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub fn show_history(&mut self, cx: &mut Context<Self>) {
        let entering = self.chat.tab != PanelTab::History;
        self.cancel_size_walk();
        self.chat.return_to_history = true;
        self.chat.tab = PanelTab::History;
        self.invalidate_composer_hint(cx);
        self.refresh_folder_suggestions(cx);
        self.chat.error = None;
        // Refresh the same list in place. Removing its rows for a background
        // read loses keyboard focus, the disclosure and the scroll position.
        let selected = self.history_file().map(Path::to_owned);
        let target = self
            .nav
            .folder
            .as_ref()
            .map(|folder| (folder.id.clone(), selected.clone()));
        if entering || target.is_none() || self.chat.history_target != target {
            self.chat.history.clear();
            self.chat.history_expanded = false;
        }
        self.chat.history_target = target;
        self.chat.history_ticket += 1;
        self.chat.history_read_error = None;
        self.chat.history_loading = false;
        self.refresh_worker_receipt(entering, cx);
        let Some(folder) = self.nav.folder.clone() else {
            cx.notify();
            return;
        };
        self.chat.history_loading = self.chat.history.is_empty();
        let ticket = self.chat.history_ticket;
        let state = self.state.clone();
        let work = cx
            .background_executor()
            .spawn(async move { crate::history_panel::read(&state, &folder, selected.as_deref()) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat.history_ticket != ticket || this.chat.tab != PanelTab::History {
                    return;
                }
                this.chat.history_loading = false;
                match result {
                    Ok(rows) => this.chat.history = rows,
                    Err(e) => {
                        this.chat.history.clear();
                        this.chat.history_read_error = Some(e.to_string());
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}

fn clear_sent_references(items: &mut Vec<String>, sent: &[String]) {
    items.retain(|p| !sent.contains(p));
}

impl FileManager {
    pub fn undo_worker_interval(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (Some(folder), Some(before), Some(after)) = (
            &self.nav.folder,
            self.chat
                .worker_changes
                .as_ref()
                .map(|r| r.before_checkpoint_id.as_str()),
            self.chat
                .worker_changes
                .as_ref()
                .map(|r| r.after_checkpoint_id.as_str()),
        ) else {
            return;
        };
        let undone_checkpoint = before.to_owned();
        let action = amplefile_host::WindowAction::UndoWorkerChanges {
            folder: folder.id.clone(),
            before: before.into(),
            after: after.into(),
        };
        let state = self.state.clone();
        let scope = folder.id.clone();
        let jobs = self.browser.name_editor.jobs.clone();
        if let Some(j) = &jobs
            && !j.update(cx, |j, _| j.undo.begin())
        {
            return;
        }
        let work = cx
            .background_executor()
            .spawn(async move { HostClient::connect(&state)?.window_action(action) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            if let Some(j) = &jobs {
                let _ = j.update(cx, |j, cx| {
                    j.undo.external_restore(result.as_ref().ok(), None, true);
                    j.next_reversal(cx)
                });
            }
            let _ = this.update_in(cx, |this, w, cx| {
                if this.nav.folder.as_ref().is_none_or(|f| f.id != scope) {
                    return;
                }
                match result {
                    Ok(r) => {
                        let count = |key: &str| r[key].as_array().map_or(0, Vec::len);
                        this.chrome.operation_notice = Some(OperationNotice::Notice(format!(
                            "Undid changes to {} items. Kept {} items with newer changes.",
                            count("undone"),
                            count("kept")
                        )));
                        this.load(w, cx);
                        if this
                            .chat
                            .worker_changes
                            .as_ref()
                            .is_some_and(|r| r.before_checkpoint_id == undone_checkpoint)
                        {
                            this.dismiss_worker_receipt(cx);
                        }
                        this.show_history(cx);
                    }
                    Err(e) => this.chat.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
