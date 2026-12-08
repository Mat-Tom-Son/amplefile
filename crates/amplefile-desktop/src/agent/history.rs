use super::history_model::{HistoryRow, Projection};
use super::*;
use amplefile_engine::WorkerChatActivity;
use amplefile_host::{ManagementAct, Surface};
use gpui_component::input::{InputEvent, InputState};

pub(crate) struct History {
    pub(crate) query: Entity<InputState>,
    pub(super) last_query: String,
    pub(crate) open: bool,
    pub(crate) rename: Entity<InputState>,
    pub(crate) editing: Option<Edit>,
    pub(crate) busy: bool,
    list_epoch: u64,
    pub(crate) error: Option<String>,
    pub(super) dirty: bool,
    pub(super) projection: Projection,
    pub(super) activity: HashMap<String, WorkerChatActivity>,
    observation: Option<gpui::Task<()>>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub(crate) enum Edit {
    Menu(String),
    Rename(String),
}

impl History {
    pub(crate) fn new(w: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let query = cx.new(|cx| InputState::new(w, cx).placeholder("Search Chats"));
        let rename = cx.new(|cx| InputState::new(w, cx).placeholder("Chat Title"));
        cx.subscribe_in(&query, w, |this, input, event, _, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(history) = &mut this.agent_history
                && input.read(cx).value().as_ref() != history.last_query
            {
                history.last_query = input.read(cx).value().to_string();
                history.editing = None;
                history.dirty = true;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&rename, w, |this, _, event, w, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
            if matches!(event, InputEvent::PressEnter { .. })
                && let Some(Edit::Rename(id)) =
                    this.agent_history.as_ref().and_then(|h| h.editing.as_ref())
            {
                let id = id.clone();
                this.submit_agent_rename(id, w, cx);
            }
        })
        .detach();
        Self {
            query,
            last_query: String::new(),
            open: false,
            rename,
            editing: None,
            busy: false,
            list_epoch: 0,
            error: None,
            activity: HashMap::new(),
            dirty: true,
            projection: Projection::default(),
            observation: None,
        }
    }
}

impl FileManager {
    pub(crate) fn agent_filtered_chats(&self) -> impl Iterator<Item = &HistoryRow> {
        self.agent_history.iter().flat_map(|history| {
            history
                .projection
                .groups
                .iter()
                .flat_map(|group| group.rows.iter())
        })
    }

    pub(crate) fn agent_unsaved_draft_visible(&self) -> bool {
        self.agent_history
            .as_ref()
            .is_some_and(|history| history.projection.show_draft)
    }

    pub(crate) fn agent_history_escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(history) = &mut self.agent_history {
            if history.busy {
                return;
            }
            if history.editing.take().is_some() {
                history.query.update(cx, |input, cx| input.focus(w, cx));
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
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if history.busy {
            return;
        }
        history.open = !history.open;
        history.editing = None;
        if history.open {
            history.query.update(cx, |input, cx| {
                input.set_value("", w, cx);
                input.focus(w, cx);
            });
            self.refresh_chat_list(cx);
        } else {
            self.chat.input.update(cx, |input, cx| input.focus(w, cx));
        }
        cx.notify();
    }

    pub(crate) fn select_agent_chat(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.agent_send_pending() {
            return;
        }
        if let Some(history) = &mut self.agent_history {
            if history.busy {
                return;
            }
            history.open = false;
            history.editing = None;
        }
        self.open_chat(id, w, cx);
    }

    pub(crate) fn read_agent_chat_list(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if history.busy {
            return;
        }
        history.list_epoch += 1;
        let epoch = history.list_epoch;
        let root = self.state.join("management");
        let read = cx
            .background_executor()
            .spawn(async move { amplefile_core::list_chats(&root) });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                let Some(history) = &mut view.agent_history else {
                    return;
                };
                if history.list_epoch != epoch {
                    return;
                }
                match result {
                    Ok(chats) => {
                        if history.editing.is_none() {
                            history.error = None;
                        }
                        view.chat.chats = chats;
                        history.dirty = true;
                    }
                    Err(error) => history.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn observe_agent_activity(&mut self, cx: &mut Context<Self>) {
        let Some(history) = &mut self.agent_history else {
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
                        if let (Some(history), Ok(rows)) = (&mut view.agent_history, rows) {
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
                            history.dirty = true;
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
        self.agent_history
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
        if let Some(history) = &mut self.agent_history
            && history.open
            && !history.busy
        {
            history.editing = match &history.editing {
                Some(Edit::Menu(open)) if open == &id => None,
                _ => Some(Edit::Menu(id)),
            };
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
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if let Some(chat) = self.chat.chats.iter().find(|chat| chat.id == id) {
            history.editing = Some(Edit::Rename(id));
            history.rename.update(cx, |input, cx| {
                input.set_value(chat.title.clone(), w, cx);
                input.focus(w, cx);
            });
            cx.notify();
        }
    }

    pub(crate) fn submit_agent_rename(
        &mut self,
        id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(history) = &self.agent_history else {
            return;
        };
        let title = history
            .rename
            .read(cx)
            .value()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if title.is_empty() {
            return;
        }
        self.edit_agent_chat(ManagementAct::RenameAgentChat { chat: id, title }, w, cx);
    }

    fn edit_agent_chat(&mut self, act: ManagementAct, w: &Window, cx: &mut Context<Self>) {
        let Some(history) = &mut self.agent_history else {
            return;
        };
        if history.busy || self.agent_state.sending {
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
                let Some(history) = &mut view.agent_history else {
                    return;
                };
                history.busy = false;
                match result {
                    Ok(chats) => {
                        history.editing = None;
                        history.query.update(cx, |input, cx| input.focus(w, cx));
                        view.chat.chats = chats;
                        history.dirty = true;
                        if let Some(deleted) = deleting {
                            view.drafts.remove(&(SCOPE.into(), deleted.clone()));
                            view.agent_state.drafts_present.remove(&deleted);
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
