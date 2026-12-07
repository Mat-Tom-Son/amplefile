use super::models::ModelPicker;
use super::*;
use amplefile_core::{ChatMessage, ChatSummary, EntryKind};
use amplefile_engine::{TurnRecord, TurnRequest};
use amplefile_host::HostClient;
use gpui_component::input::{InputEvent, InputState};
use std::{io, time::Duration};

#[derive(Copy, Clone, Eq, PartialEq)]
pub enum PanelTab {
    Info,
    History,
    Chat,
}

pub struct ChatPanel {
    pub input: Entity<InputState>,
    pub id: String,
    pub chats: Vec<ChatSummary>,
    pub messages: Vec<ChatMessage>,
    pub turns: Vec<TurnRecord>,
    pub models: ModelPicker,
    pub pictures: crate::chat_pictures::Pictures,
    pub form: Option<crate::interactions::AnswerForm>,
    pub questions: crate::person_questions::Questions,
    pub refs: crate::attachments::References,
    pub transcript: crate::transcript::Transcript,
    pub busy: bool,
    pub tab: PanelTab,
    pub error: Option<String>,
    pub history: Vec<crate::history_panel::Row>,
    pub history_limit: usize,
    pub history_ticket: u64,
    pub restoring: bool,
    pub history_undo: Option<crate::history_panel::Restore>,
    pub history_undo_token: Option<Uuid>,
    pub worker_changes: serde_json::Value,
    pub generation: u64,
    pub events: Option<gpui::Task<()>>,
    watching: BTreeSet<Uuid>,
}

impl ChatPanel {
    pub fn new(window: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Message this Worker"));
        cx.subscribe_in(&input, window, |this, _, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { secondary: false }) {
                this.send(window, cx)
            } else if matches!(ev, InputEvent::Change) && this.accessibility.is_listening() {
                cx.notify();
            }
        })
        .detach();
        Self {
            input,
            id: String::new(),
            chats: vec![],
            messages: vec![],
            turns: vec![],
            models: ModelPicker::new(window, cx),
            pictures: Default::default(),
            form: None,
            questions: Default::default(),
            refs: Default::default(),
            transcript: crate::transcript::Transcript::new(cx.focus_handle()),
            busy: false,
            tab: PanelTab::Info,
            error: None,
            history: vec![],
            history_ticket: 0,
            history_limit: 5,
            restoring: false,
            history_undo: None,
            history_undo_token: None,
            worker_changes: Default::default(),
            generation: 0,
            events: None,
            watching: BTreeSet::new(),
        }
    }
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<FileManager>) {
        self.events = None;
        self.pictures = Default::default();
        self.watching.clear();
        self.generation += 1;
        self.id.clear();
        self.chats.clear();
        self.messages.clear();
        self.turns.clear();
        self.transcript.load(&[], &[]);
        self.error = None;
        self.busy = false;
        self.models.reset();
        self.form = None;
        self.questions = Default::default();
        self.refs = Default::default();
        self.tab = PanelTab::Info;
        self.history.clear();
        self.history_ticket += 1;
        self.history_limit = 5;
        self.restoring = false;
        self.history_undo = None;
        self.history_undo_token = None;
        self.worker_changes = Default::default();
        self.input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }
    pub fn running(&self) -> Option<Uuid> {
        self.turns
            .iter()
            .find(|turn| !turn.status.is_terminal())
            .map(|turn| turn.request.id)
    }
}

impl FileManager {
    pub fn stash_draft(&mut self, cx: &App) {
        if let Some((_, scope)) = self.chat_context() {
            let key = (scope.clone(), self.chat.id.clone());
            let value = self.chat.input.read(cx).value().to_string();
            if value.is_empty() && self.chat.refs.items.is_empty() {
                self.drafts.remove(&key);
            } else {
                self.chat_for_folder.insert(scope, self.chat.id.clone());
                self.drafts.insert(
                    key,
                    crate::attachments::Draft {
                        text: value,
                        items: self.chat.refs.items.clone(),
                    },
                );
            }
        }
    }
    pub fn open_chat(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some((root, folder_id)) = self.chat_context() else {
            return;
        };
        if self.chat.id != id || !self.chat.input.read(cx).value().is_empty() {
            self.stash_draft(cx);
        }
        if self.agent {
            let _ =
                crate::preferences::write(&self.state.join("native-window/agent-chat.json"), &id);
        }
        self.chat_for_folder.insert(folder_id.clone(), id.clone());
        self.overview.open = false;
        self.chat.id = id.clone();
        self.chat.tab = PanelTab::Chat;
        self.panel = true;
        self.chat.messages.clear();
        self.chat.turns.clear();
        self.chat.transcript.load(&[], &[]);
        self.chat.form = None;
        self.chat.error = None;
        self.chat.models.reset();
        self.read_saved_model(false, cx);
        self.chat.busy = true;
        self.chat.generation += 1;
        self.chat.pictures = Default::default();
        let generation = self.chat.generation;
        let value = self
            .drafts
            .get(&(folder_id.clone(), id.clone()))
            .cloned()
            .unwrap_or_default();
        self.chat.refs = Default::default();
        self.chat.refs.items = value.items;
        self.chat.input.update(cx, |state, cx| {
            state.set_value(value.text, window, cx);
            state.focus(window, cx)
        });
        self.chat.watching.clear();
        self.observe_chat(root, folder_id, id, generation, true, cx);
        cx.notify()
    }
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((cwd, scope)) = self.chat_context() else {
            return;
        };
        let agent = self.agent;
        if self.chat.busy || self.chat.running().is_some() {
            return;
        }
        let prompt = self.chat.input.read(cx).value().trim().to_owned();
        if prompt.is_empty() {
            return;
        }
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
        let message = prompt.clone();
        let references = self.chat.refs.items.clone();
        let send_refs = references.clone();
        let key = (scope.clone(), self.chat.id.clone());
        let generation = self.chat.generation;
        let state = self.state.clone();
        self.chat.tab = PanelTab::Chat;
        self.chat.busy = true;
        self.chat.error = None;
        self.chat.models.open = false;
        let work = cx.background_executor().spawn(async move {
            let client = HostClient::launch(&state)?;
            let choice = client.resolve_model(Some(&scope), Some(&chat_id))?;
            let request = TurnRequest {
                id: Uuid::new_v4(),
                chat_id,
                cwd,
                harness: choice.id,
                model: Some(choice.model.clone()),
                prompt: message,
            };
            Ok::<_, io::Error>((
                if agent {
                    client.start_agent_attached(request, send_refs)?
                } else {
                    client.start_worker_attached(request, &scope, send_refs)?
                },
                choice,
            ))
        });
        cx.spawn_in(window, async move |this, window| {
            let result = work.await;
            let _ = this.update_in(window, |this, window, cx| {
                if result.is_ok()
                    && this
                        .drafts
                        .get(&key)
                        .is_some_and(|s| s.text.trim() == prompt && s.items == references)
                {
                    this.drafts.remove(&key);
                }
                if this.chat.generation != generation {
                    return;
                }
                this.chat.busy = false;
                match result {
                    Ok((turn, choice)) => {
                        self::clear_sent_references(&mut this.chat.refs.items, &references);
                        this.chat.models.selected = Some(choice);
                        if this.chat.input.read(cx).value().trim() == prompt {
                            this.chat
                                .input
                                .update(cx, |state, cx| state.set_value("", window, cx));
                        }
                        let id = turn.request.id;
                        this.chat_for_folder.insert(key.0.clone(), key.1.clone());
                        if !this.chat.turns.iter().any(|r| r.request.id == id) {
                            this.chat.turns.push(turn);
                        }
                        this.chat.transcript.update(&this.chat.turns, true);
                        this.watch(id, cx);
                    }
                    Err(e) => this.chat.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn refresh_chat_list(&self, cx: &mut Context<Self>) {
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
                            if let Some(current) =
                                this.chat.turns.iter_mut().find(|t| t.request.id == id)
                                && (!current.status.is_terminal() || turn.status.is_terminal())
                                && (turn.status.is_terminal()
                                    || current.reply.len() <= turn.reply.len())
                                && (current.reply != turn.reply
                                    || current.status != turn.status
                                    || current.error != turn.error
                                    || current.can_steer != turn.can_steer
                                    || current
                                        .file_changes
                                        .as_ref()
                                        .map(|x| &x.after_checkpoint_id)
                                        != turn
                                            .file_changes
                                            .as_ref()
                                            .map(|x| &x.after_checkpoint_id)
                                    || current.tools != turn.tools
                                    || current.interaction != turn.interaction)
                            {
                                *current = turn;
                                this.chat.transcript.update(&this.chat.turns, false);
                                cx.notify();
                            }
                            if done {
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
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.chat.running() else {
            return;
        };
        let state = self.state.clone();
        let generation = self.chat.generation;
        let agent = self.agent;
        let stop = cx.background_executor().spawn(async move {
            let host = HostClient::connect(&state)?;
            if agent {
                host.management(
                    Uuid::new_v4(),
                    amplefile_host::ManagementAct::StopAgent {
                        task: id.to_string(),
                    },
                    amplefile_host::Surface::MainWindow,
                )
                .map(|_| ())
            } else {
                host.stop(id).map(|_| ())
            }
        });
        cx.spawn(async move |this, cx| {
            if let Err(e) = stop.await {
                let _ = this.update(cx, |this, cx| {
                    if this.chat.generation == generation {
                        this.chat.error = Some(e.to_string());
                        cx.notify()
                    }
                });
            }
        })
        .detach()
    }
    pub fn show_history(&mut self, cx: &mut Context<Self>) {
        self.chat.tab = PanelTab::History;
        self.chat.error = None;
        self.chat.history.clear();
        self.chat.worker_changes = Default::default();
        let Some(folder) = self.folder.clone() else {
            cx.notify();
            return;
        };
        self.chat.history_ticket += 1;
        self.chat.history_limit = 5;
        let ticket = self.chat.history_ticket;
        let selected = self
            .selected
            .iter()
            .next()
            .filter(|_| self.selected.len() == 1)
            .and_then(|p| {
                self.entries
                    .iter()
                    .find(|e| e.path == *p && e.kind == EntryKind::File)
            })
            .and_then(|e| e.path.strip_prefix(&folder.root).ok())
            .map(Path::to_path_buf);
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            let rows = crate::history_panel::read(&state, &folder, selected.as_deref())?;
            let changes = HostClient::connect(&state)?
                .window_action(amplefile_host::WindowAction::WorkerChanges { folder: folder.id })?;
            Ok::<_, std::io::Error>((rows, changes))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat.history_ticket != ticket || this.chat.tab != PanelTab::History {
                    return;
                }
                match result {
                    Ok((rows, changes)) => {
                        this.chat.worker_changes = changes;
                        this.chat.history = rows;
                    }
                    Err(e) => this.chat.error = Some(e.to_string()),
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
            &self.folder,
            self.chat.worker_changes["beforeCheckpointId"].as_str(),
            self.chat.worker_changes["afterCheckpointId"].as_str(),
        ) else {
            return;
        };
        let action = amplefile_host::WindowAction::UndoWorkerChanges {
            folder: folder.id.clone(),
            before: before.into(),
            after: after.into(),
        };
        let state = self.state.clone();
        let scope = folder.id.clone();
        let jobs = self.edits.jobs.clone();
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
                if this.folder.as_ref().is_none_or(|f| f.id != scope) {
                    return;
                }
                match result {
                    Ok(r) => {
                        let count = |key: &str| r[key].as_array().map_or(0, Vec::len);
                        this.operation_notice = Some(format!(
                            "Undid changes to {} items. Kept {} items with newer changes.",
                            count("undone"),
                            count("kept")
                        ));
                        this.load(w, cx);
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
