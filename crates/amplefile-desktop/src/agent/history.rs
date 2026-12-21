use super::history_model::Projection;
use super::*;
use amplefile_engine::WorkerChatActivity;
use amplefile_host::{ManagementAct, Surface};
use gpui::Focusable;
use gpui_component::input::{InputEvent, InputState};

pub(crate) struct History {
    pub(crate) query: Entity<InputState>,
    pub(super) last_query: String,
    pub(super) draft_focus: gpui::FocusHandle,
    pub(crate) open: bool,
    pub(crate) rename: Entity<InputState>,
    pub(super) select_title: std::cell::Cell<bool>,
    pub(crate) editing: Option<Edit>,
    pub(crate) busy: bool,
    list_epoch: u64,
    pub(crate) error: Option<String>,
    pub(super) dirty: bool,
    pub(super) projection: Projection,
    pub(super) activity: HashMap<String, WorkerChatActivity>,
    pub(super) scroll: gpui::ScrollHandle,
    pub(super) resume: Option<session::HistoryPosition>,
    pub(super) child_fades: std::cell::RefCell<crate::motion::chat::RowFades>,
    observation: Option<gpui::Task<()>>,
    transcripts: Option<gpui::Task<()>>,
    pub(super) calendar: Option<gpui::Task<()>>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(crate) enum Edit {
    Menu(String),
    Rename(String),
}

impl History {
    fn title_field(w: &mut Window, cx: &mut Context<FileManager>) -> Entity<InputState> {
        let rename = cx.new(|cx| InputState::new(w, cx).placeholder("Chat Title"));
        cx.subscribe_in(&rename, w, |this, source, event, w, cx| {
            let Some(history) = this
                .chat
                .agent_history
                .as_ref()
                .filter(|history| history.rename == *source)
            else {
                return;
            };
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
            if matches!(event, InputEvent::PressEnter { .. })
                && let Some(Edit::Rename(id)) = history.editing.as_ref()
            {
                let id = id.clone();
                this.submit_agent_rename(id, w, cx);
            }
        })
        .detach();
        rename
    }

    pub(crate) fn new(w: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let query = cx.new(|cx| InputState::new(w, cx).placeholder("Search Chats"));
        let rename = Self::title_field(w, cx);
        cx.subscribe_in(&query, w, |this, input, event, _, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(history) = &mut this.chat.agent_history
                && input.read(cx).value().as_ref() != history.last_query
            {
                history.last_query = input.read(cx).value().to_string();
                history.resume = None;
                history.scroll.set_offset(Default::default());
                history.editing = None;
                this.invalidate_agent_history(cx);
                cx.notify();
            }
        })
        .detach();
        Self {
            query,
            last_query: String::new(),
            draft_focus: cx.focus_handle().tab_stop(true),
            open: false,
            rename,
            select_title: Default::default(),
            editing: None,
            busy: false,
            list_epoch: 0,
            error: None,
            activity: HashMap::new(),
            scroll: gpui::ScrollHandle::new(),
            resume: None,
            child_fades: Default::default(),
            dirty: false,
            projection: Projection::default(),
            observation: None,
            transcripts: None,
            calendar: None,
        }
    }
}

impl History {
    // Match the host's normalization, but let the person shorten a long
    // title before saving instead of silently dropping the end.
    pub(super) const TITLE_LIMIT: usize = 80;

    pub(super) fn title(&self, cx: &App) -> String {
        self.rename
            .read(cx)
            .value()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(super) fn edit_index(&self) -> Option<usize> {
        let (Edit::Menu(id) | Edit::Rename(id)) = self.editing.as_ref()?;
        self.results()
            .find(|(_, row)| &row.chat.id == id)
            .map(|(index, _)| index)
    }

    pub(super) fn reveal_edit(&self) {
        if let Some(index) = self.edit_index() {
            self.scroll.scroll_to_item(index);
        }
    }

    pub(super) fn navigation_rows<'a>(
        &'a self,
        chat: &'a ChatPanel,
    ) -> Vec<(&'a String, &'a gpui::FocusHandle)> {
        // Follow the same visible tree as the pointer. A parent with
        // children is a single scroll item, but each row has its own focus.
        let branches = &chat.branches;
        let mut rows = Vec::new();
        if self.projection.show_draft
            && let Some(id) = &chat.agent_state.new_chat
        {
            rows.push((id, &self.draft_focus));
        }
        for (_, entry) in self.results() {
            let id = &entry.chat.id;
            rows.push((id, &entry.focus));
            if branches.expanded.contains(&(SCOPE.into(), id.clone())) {
                for (_, child) in branches.visible(SCOPE, id) {
                    if let Some(focus) = self.projection.child_focus.get(&child.chat) {
                        rows.push((&child.chat, focus));
                    }
                }
            }
        }
        rows
    }

    fn results(&self) -> impl Iterator<Item = (usize, &history_model::HistoryRow)> {
        let mut offset =
            usize::from(self.error.is_some()) + usize::from(self.projection.show_draft);
        self.projection.groups.iter().flat_map(move |group| {
            // Each date group has one heading before its rows.
            let start = offset + 1;
            offset = start + group.rows.len();
            group
                .rows
                .iter()
                .enumerate()
                .map(move |(i, row)| (start + i, row))
        })
    }
}

impl FileManager {
    pub(super) fn navigate_agent_history(
        &mut self,
        event: &gpui::KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = self.chat.agent_history.as_ref() else {
            return;
        };
        if history.busy
            || history.dirty
            || history.editing.is_some()
            || event.keystroke.modifiers.number_of_modifiers() != 0
        {
            return;
        }
        let searching = history.query.read(cx).focus_handle(cx).is_focused(w);
        let key = event.keystroke.key.as_str();
        if !matches!(key, "down" | "up" | "home" | "end" | "left" | "right") {
            return;
        }
        let branches = &self.chat.branches;
        let rows = history.navigation_rows(&self.chat);
        if rows.is_empty() {
            return;
        }
        let current = rows.iter().position(|(_, focus)| focus.is_focused(w));
        let target = match (current, key) {
            (None, "down") if searching => 0,
            (None, "up") if searching => rows.len() - 1,
            (Some(0), "up") => {
                history.query.update(cx, |input, cx| input.focus(w, cx));
                cx.stop_propagation();
                return;
            }
            (Some(i), "up") => i - 1,
            (Some(i), "down") => (i + 1).min(rows.len() - 1),
            (Some(_), "home") => 0,
            (Some(_), "end") => rows.len() - 1,
            (Some(i), "right" | "left") => {
                let id = rows[i].0;
                let open = branches.expanded.contains(&(SCOPE.into(), id.clone()));
                let has_children = branches.children(SCOPE, id).next().is_some();
                if has_children && open == (key == "left") {
                    let id = id.clone();
                    cx.stop_propagation();
                    self.toggle_branch(SCOPE, &id, cx);
                    return;
                }
                if key == "right" {
                    if !has_children {
                        return;
                    }
                    (i + 1).min(rows.len() - 1)
                } else {
                    let Some(child) = branches.find(SCOPE, id) else {
                        return;
                    };
                    rows.iter()
                        .position(|(root, _)| *root == &child.parent)
                        .unwrap_or(i)
                }
            }
            _ => return,
        };
        rows[target].1.focus(w);
        cx.stop_propagation();
        cx.notify();
    }

    pub(crate) fn agent_history_escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(history) = &mut self.chat.agent_history {
            if history.busy {
                return;
            }
            if let Some(Edit::Menu(id) | Edit::Rename(id)) = history.editing.take() {
                let focus = history
                    .results()
                    .find(|(_, entry)| entry.chat.id == id)
                    .map(|(_, entry)| entry.focus.clone());
                if let Some(focus) = focus {
                    focus.focus(w);
                } else {
                    history.query.update(cx, |input, cx| input.focus(w, cx));
                }
                cx.notify();
                return;
            }
            if !history.query.read(cx).value().trim().is_empty() {
                history.query.update(cx, |input, cx| {
                    input.set_value("", w, cx);
                    input.focus(w, cx);
                });
                return;
            }
        }
        self.toggle_agent_chats(w, cx);
    }

    pub(crate) fn toggle_agent_chats(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(history) = &mut self.chat.agent_history else {
            return;
        };
        if history.busy {
            return;
        }
        history.open = !history.open;
        history.resume = None;
        history.scroll.set_offset(Default::default());
        history.editing = None;
        if history.open {
            history.query.update(cx, |input, cx| {
                input.set_value("", w, cx);
                input.focus(w, cx);
            });
            self.refresh_chat_list(cx);
        } else if self.chat.child.is_some() || self.chat_archived() {
            self.chat.transcript.focus.focus(w);
        } else {
            self.chat.input.update(cx, |input, cx| input.focus(w, cx));
        }
        cx.notify();
    }

    pub(crate) fn select_agent_chat(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.agent_send_pending() {
            return;
        }
        if let Some(history) = &mut self.chat.agent_history {
            if history.busy {
                return;
            }
            history.open = false;
            history.editing = None;
        }
        self.open_chat(id, w, cx);
    }

    pub(crate) fn read_agent_chat_list(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.chat.agent_history else {
            return;
        };
        if history.busy {
            return;
        }
        history.list_epoch += 1;
        let epoch = history.list_epoch;
        let root = self.state.join("management");
        // A generated title arrives after its request has settled. Subscribe
        // before the read so the popover also catches that last write.
        let subscribe = history.transcripts.is_none();
        let read = cx.background_executor().spawn(async move {
            let watch = subscribe
                .then(|| crate::folder_watch::Subscription::chat_transcripts(&root).ok())
                .flatten();
            (amplefile_core::list_chats(&root), watch)
        });
        cx.spawn(async move |view, cx| {
            let (result, watch) = read.await;
            let _ = view.update(cx, |view, cx| {
                let Some(history) = &mut view.chat.agent_history else {
                    return;
                };
                if history.list_epoch != epoch {
                    return;
                }
                if let Some(watch) = watch {
                    history.transcripts = Some(cx.spawn(async move |view, cx| {
                        while watch.changed_children().await.is_ok() {
                            if view
                                .update(cx, |view, cx| view.read_agent_chat_list(cx))
                                .is_err()
                            {
                                break;
                            }
                        }
                    }));
                }
                match result {
                    Ok(chats) => {
                        if history.editing.is_none() {
                            history.error = None;
                        }
                        view.chat.chats = chats;
                        view.invalidate_agent_history(cx);
                    }
                    Err(error) => history.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn observe_agent_activity(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.chat.agent_history else {
            return;
        };
        if history.observation.is_some() {
            return;
        }
        let state = self.state.clone();
        history.observation = Some(cx.spawn(async move |view, cx| {
            let setup = cx
                .background_executor()
                .spawn(async move {
                    let host = HostClient::connect(&state)?;
                    let watch =
                        crate::folder_watch::Subscription::open(state.join("requests"), false)?;
                    Ok::<_, std::io::Error>((host, watch))
                })
                .await;
            let Ok((host, watch)) = setup else { return };
            loop {
                let client = host.clone();
                let rows = cx
                    .background_executor()
                    .spawn(async move { client.worker_chat_activity() })
                    .await;
                if view
                    .update(cx, |view, cx| {
                        if let (Some(history), Ok(rows)) = (&mut view.chat.agent_history, rows) {
                            let activity = rows
                                .into_iter()
                                .filter(|row| row.folder == SCOPE && (row.working || row.question))
                                .map(|row| (row.chat.clone(), row))
                                .collect::<HashMap<_, _>>();
                            if activity == history.activity {
                                return;
                            }
                            let known = view
                                .chat
                                .chats
                                .iter()
                                .map(|chat| chat.id.as_str())
                                .collect::<std::collections::HashSet<_>>();
                            let missing = activity.keys().any(|id| !known.contains(id.as_str()));
                            history.activity = activity;
                            view.invalidate_agent_history(cx);
                            if missing {
                                view.read_agent_chat_list(cx);
                            }
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
                if watch.changed_children().await.is_err() {
                    return;
                }
            }
        }));
    }

    pub(crate) fn agent_chat_status(&self, id: &str) -> Option<&'static str> {
        self.chat
            .agent_history
            .as_ref()?
            .projection
            .statuses
            .get(id)
            .copied()
    }

    pub(crate) fn toggle_agent_chat_actions(&mut self, id: String, cx: &mut Context<Self>) {
        if self.agent_chat_status(&id) == Some("Working") {
            return;
        }
        if let Some(history) = &mut self.chat.agent_history
            && history.open
            && !history.busy
        {
            history.editing = match &history.editing {
                Some(Edit::Menu(open)) if open == &id => None,
                _ => Some(Edit::Menu(id)),
            };
            history.reveal_edit();
            cx.notify();
        }
    }

    pub(crate) fn delete_agent_chat(&mut self, id: String, w: &Window, cx: &mut Context<Self>) {
        self.edit_agent_chat(ManagementAct::DeleteAgentChat { chat: id }, w, cx);
    }

    pub(crate) fn begin_agent_rename(
        &mut self,
        id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = &mut self.chat.agent_history else {
            return;
        };
        if let Some(chat) = self.chat.chats.iter().find(|chat| chat.id == id) {
            history.editing = Some(Edit::Rename(id));
            history.reveal_edit();
            // The title's undo stack is local to this edit, even after Cancel.
            history.rename = History::title_field(w, cx);
            history.rename.update(cx, |input, cx| {
                input.set_value(chat.title.clone(), w, cx);
                input.focus(w, cx);
            });
            history.select_title.set(true);
            cx.notify();
        }
    }

    pub(crate) fn submit_agent_rename(
        &mut self,
        id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = &self.chat.agent_history else {
            return;
        };
        let title = history.title(cx);
        if title.is_empty() || title.encode_utf16().count() > History::TITLE_LIMIT {
            return;
        }
        self.edit_agent_chat(ManagementAct::RenameAgentChat { chat: id, title }, w, cx);
    }

    fn edit_agent_chat(&mut self, act: ManagementAct, w: &Window, cx: &mut Context<Self>) {
        let Some(history) = &mut self.chat.agent_history else {
            return;
        };
        if history.busy || self.chat.agent_state.sending {
            return;
        }
        history.busy = true;
        history.list_epoch += 1;
        history.error = None;
        let deleting = match &act {
            ManagementAct::DeleteAgentChat { chat } => Some(chat.clone()),
            _ => None,
        };
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.management(Uuid::new_v4(), act, Surface::Popover)?;
            amplefile_core::list_chats(&state.join("management"))
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, w, cx| {
                let Some(history) = &mut view.chat.agent_history else {
                    return;
                };
                history.busy = false;
                match result {
                    Ok(chats) => {
                        history.editing = None;
                        history.query.update(cx, |input, cx| input.focus(w, cx));
                        view.chat.chats = chats;
                        view.invalidate_agent_history(cx);
                        if let Some(deleted) = deleting {
                            view.chat
                                .drafts
                                .by_chat
                                .remove(&(SCOPE.into(), deleted.clone()));
                            view.chat.agent_state.drafts_present.remove(&deleted);
                            if view.chat.id == deleted {
                                view.chat.clear_conversation(w, cx);
                                view.chat.id.clear();
                                view.new_agent_chat(w, cx);
                                view.toggle_agent_chats(w, cx);
                            }
                        }
                    }
                    Err(error) => history.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
