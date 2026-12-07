use super::models::ModelPicker;
use super::*;
use amplefile_core::{ChatMessage, ChatSummary, read_chat};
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
    pub form: Option<crate::interactions::AnswerForm>,
    pub refs: crate::attachments::References,
    pub scroll: gpui::ScrollHandle,
    pub busy: bool,
    pub tab: PanelTab,
    pub error: Option<String>,
    pub history: Vec<String>,
    pub generation: u64,
}

impl ChatPanel {
    pub fn new(window: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Message this Worker"));
        cx.subscribe_in(&input, window, |this, _, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { secondary: false }) {
                this.send(window, cx)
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
            form: None,
            refs: Default::default(),
            scroll: Default::default(),
            busy: false,
            tab: PanelTab::Info,
            error: None,
            history: vec![],
            generation: 0,
        }
    }
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<FileManager>) {
        self.generation += 1;
        self.id.clear();
        self.chats.clear();
        self.messages.clear();
        self.turns.clear();
        self.error = None;
        self.busy = false;
        self.models.reset();
        self.form = None;
        self.refs = Default::default();
        self.tab = PanelTab::Info;
        self.history.clear();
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
        self.chat.id = id.clone();
        self.chat.tab = PanelTab::Chat;
        self.panel = true;
        self.chat.messages.clear();
        self.chat.turns.clear();
        self.chat.form = None;
        self.chat.error = None;
        self.chat.models.reset();
        self.chat.busy = true;
        self.chat.generation += 1;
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
        let state = self.state.clone();
        let agent = self.agent;
        let read = cx.background_executor().spawn(async move {
            let messages = match read_chat(&root, &id) {
                Ok(messages) => messages,
                Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
                Err(e) => return Err(e),
            };
            let turns = HostClient::launch(&state)
                .and_then(|host| {
                    if agent {
                        host.list_agent()
                    } else {
                        host.list(Some(&id))
                    }
                })
                .map(|mut turns| {
                    turns.retain(|turn| {
                        if agent {
                            return turn.is_agent && turn.request.chat_id == id;
                        }
                        !turn.is_agent
                            && turn
                                .connected_folder_id
                                .as_ref()
                                .map_or(turn.request.cwd == root, |id| id == &folder_id)
                    });
                    turns.sort_by_key(|turn| turn.started_at_ms);
                    turns
                });
            Ok((messages, turns))
        });
        cx.spawn(async move |this, cx| {
            let result: io::Result<(_, io::Result<Vec<TurnRecord>>)> = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.chat.generation != generation {
                    return;
                }
                this.chat.busy = false;
                match result {
                    Ok((messages, turns)) => {
                        this.chat.messages = messages;
                        match turns {
                            Ok(rows) => this.chat.turns = rows,
                            Err(e) => this.chat.error = Some(e.to_string()),
                        };
                        this.chat.scroll.scroll_to_bottom();
                        if let Some(id) = this.chat.running() {
                            this.watch(id, cx);
                        }
                    }
                    Err(e) => this.chat.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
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
                        this.chat.scroll.scroll_to_bottom();
                        if this.chat.input.read(cx).value().trim() == prompt {
                            this.chat
                                .input
                                .update(cx, |state, cx| state.set_value("", window, cx));
                        }
                        let id = turn.request.id;
                        this.chat_for_folder.insert(key.0.clone(), key.1.clone());
                        this.chat.turns.push(turn);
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
    fn refresh_chat_list(&self, cx: &mut Context<Self>) {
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
    fn watch(&mut self, id: Uuid, cx: &mut Context<Self>) {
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
                                && (current.reply != turn.reply
                                    || current.status != turn.status
                                    || current.error != turn.error
                                    || current.tools != turn.tools
                                    || current.interaction != turn.interaction)
                            {
                                let at_bottom = this.chat.scroll.max_offset().height
                                    + this.chat.scroll.offset().y
                                    < px(20.);
                                *current = turn;
                                if at_bottom {
                                    this.chat.scroll.scroll_to_bottom();
                                }
                                cx.notify();
                            }
                            if done {
                                this.refresh_chat_list(cx);
                            }
                            !done
                        }
                        Err(e) => {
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
        let stop = cx
            .background_executor()
            .spawn(async move { HostClient::connect(&state)?.stop(id) });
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
        let Some(folder) = self.folder.clone() else {
            cx.notify();
            return;
        };
        let ticket = self.revision;
        let state = self.state.clone();
        let work = cx
            .background_executor()
            .spawn(async move { amplefile_core::list_checkpoints(&state, &folder.root) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.revision != ticket {
                    return;
                }
                match result {
                    Ok(rows) => {
                        this.chat.history = rows
                            .into_iter()
                            .map(|r| {
                                format!(
                                    "{}\n{} · {} files",
                                    r.label.unwrap_or(r.reason),
                                    r.created_at,
                                    r.file_count
                                )
                            })
                            .collect()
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
