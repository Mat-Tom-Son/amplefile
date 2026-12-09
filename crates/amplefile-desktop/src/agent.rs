use super::*;
mod history;
mod history_model;
mod history_view;
mod references;
mod session;
mod submission;
mod view;
mod window;
use amplefile_host::HostClient;
use gpui::Global;
pub(super) use history::{Edit as HistoryEdit, History};
pub const SCOPE: &str = "amplefile-agent";
actions!(management, [OpenAgent, ToggleAgent]);
struct AgentHandle(gpui::AnyWindowHandle, gpui::WeakEntity<FileManager>);
impl Global for AgentHandle {}
pub fn bind(cx: &mut App) {
    // A popover-level New Chat shortcut also applies when a text input has focus.
    cx.intercept_keystrokes(|event, w, cx| {
        let modifiers = event.keystroke.modifiers;
        let command = if cfg!(target_os = "macos") {
            modifiers.platform
        } else {
            modifiers.control
        };
        if event.keystroke.key != "n" || !command || modifiers.number_of_modifiers() != 1 {
            return;
        }
        if let Some(AgentHandle(_, view)) = cx
            .try_global::<AgentHandle>()
            .filter(|handle| handle.0 == w.window_handle())
        {
            let view = view.clone();
            let _ = view.update(cx, |agent, cx| agent.new_agent_chat(w, cx));
            cx.stop_propagation();
        }
    })
    .detach();
}

pub(super) fn dismiss(origin: gpui::AnyWindowHandle, cx: &mut App) -> bool {
    let Some(view) = cx
        .try_global::<AgentHandle>()
        .filter(|handle| handle.0 == origin)
        .map(|handle| handle.1.clone())
    else {
        return false;
    };
    origin
        .update(cx, |_, w, cx| {
            view.update(cx, |agent, cx| agent.dismiss_agent(w, cx))
                .is_ok()
        })
        .unwrap_or(false)
}

pub fn toggle(state: PathBuf, anchor: Option<(i32, i32)>, cx: &mut App) {
    toggle_at(state, anchor, None, cx);
}

pub fn toggle_from(state: PathBuf, w: &Window, cx: &mut App) {
    toggle_at(state, None, Some(window::Invocation::new(w)), cx);
}

fn toggle_at(
    state: PathBuf,
    anchor: Option<(i32, i32)>,
    source: Option<window::Invocation>,
    cx: &mut App,
) {
    if let Some(handle) = cx.try_global::<AgentHandle>().map(|h| h.0)
        && dismiss(handle, cx)
    {
        return;
    }
    show(state, anchor, source, cx);
}

pub fn open_at(state: PathBuf, anchor: Option<(i32, i32)>, cx: &mut App) {
    show(state, anchor, None, cx);
}

fn show(
    state: PathBuf,
    anchor: Option<(i32, i32)>,
    source: Option<window::Invocation>,
    cx: &mut App,
) {
    if let Some(handle) = cx.try_global::<AgentHandle>().map(|h| h.0)
        && handle.update(cx, |_, w, _| w.activate_window()).is_ok()
    {
        return;
    }
    let options = window::options(anchor, source, cx);
    // Wayland can move keyboard focus to another client on the initial press.
    // The data offer arrives only when the drag reaches this surface. Keep the
    // floating Agent available until explicit dismissal. The compositor owns
    // dismissal of the grabbed Agent popup.
    let dismiss_on_blur = cx.compositor_name() != "Wayland";
    if let Err(e) = cx.open_window(options, move |w, cx| {
        w.set_window_title("AmpleFile Agent");
        #[cfg(target_os = "linux")]
        crate::application_menu::apply_zoom(w, cx);
        let handle = w.window_handle();
        let fallback_state = state.clone();
        w.on_anchored_popup_rejected(cx, move |cx| {
            if cx
                .try_global::<AgentHandle>()
                .is_some_and(|agent| agent.0 == handle)
            {
                cx.remove_global::<AgentHandle>();
                show(fallback_state, None, None, cx);
            }
        });
        #[cfg(target_os = "linux")]
        w.on_next_frame(|_, cx| {
            cx.background_executor()
                .spawn(async { window::set_x11_hints() })
                .detach();
        });
        let view = cx.new(|cx| {
            let view = FileManager::surface(state.join("management"), state, true, w, cx);
            if dismiss_on_blur {
                cx.observe_window_activation(w, |this, w, cx| {
                    if w.is_window_active() {
                        this.agent_state.has_received_focus = true;
                    } else if this.agent_state.has_received_focus {
                        this.dismiss_agent(w, cx);
                    }
                })
                .detach();
            }
            view
        });
        cx.set_global(AgentHandle(handle, view.downgrade()));
        cx.new(|cx| Root::new(view, w, cx))
    }) {
        eprintln!("Could not open AmpleFile Agent: {e}");
    }
}
pub fn open_draft(state: PathBuf, text: String, cx: &mut App) -> std::io::Result<()> {
    if text.trim().is_empty() || text.encode_utf16().count() > 4096 {
        return Err(std::io::Error::other(
            "The AmpleFile Agent draft is too long or empty.",
        ));
    }
    open_at(state, None, cx);
    let handle = cx
        .try_global::<AgentHandle>()
        .ok_or_else(|| std::io::Error::other("Could not open the AmpleFile Agent."))?;
    let (window, view) = (handle.0, handle.1.clone());
    window
        .update(cx, move |_, w, cx| {
            view.update(cx, |s, cx| {
                s.agent_state.pending_drafts.push(text);
                if !s.agent_state.loading_chat {
                    s.stage_agent_drafts(w, cx);
                }
            })
        })
        .and_then(|result| result)
        .map_err(std::io::Error::other)
}
#[derive(Default)]
pub struct State {
    pub(super) loading_chat: bool,
    pub(crate) sending: bool,
    pending_drafts: Vec<String>,
    load_error: Option<String>,
    has_received_focus: bool,
    new_chat: Option<String>,
    drafts_present: std::collections::HashSet<String>,
    pending_references: Vec<session::PendingReferences>,
}
impl FileManager {
    fn stage_agent_drafts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.agent_state.sending || self.agent_state.pending_drafts.is_empty() {
            return;
        }
        if let Some(history) = &mut self.agent_history {
            history.open = false;
        }
        self.chat.tab = chat::PanelTab::Chat;
        let staged = std::mem::take(&mut self.agent_state.pending_drafts);
        self.chat.input.update(cx, |input, cx| {
            let mut text = input.value().to_string();
            for draft in staged {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&draft);
            }
            input.set_value(text, w, cx);
            input.focus(w, cx);
        });
        cx.notify();
    }
    pub fn chat_context(&self) -> Option<(PathBuf, String)> {
        if self.agent {
            Some((self.state.join("management"), SCOPE.into()))
        } else {
            self.folder.as_ref().map(|f| (f.root.clone(), f.id.clone()))
        }
    }
    pub(crate) fn agent_send_pending(&self) -> bool {
        self.agent && self.agent_state.sending
    }

    pub(crate) fn new_agent_chat(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.agent_state.loading_chat
            || self.agent_state.load_error.is_some()
            || self.agent_state.sending
        {
            return;
        }
        let draft = self
            .agent_state
            .new_chat
            .as_ref()
            .filter(|id| {
                !self.chat.chats.iter().any(|chat| &chat.id == *id)
                    && !(self.chat.id == **id && !self.chat.turns.is_empty())
            })
            .cloned()
            .unwrap_or_else(|| format!("conversation-{}", Uuid::new_v4()));
        let _ = preferences::write(&self.state.join("native-window/agent-draft.json"), &draft);
        self.agent_state.new_chat = Some(draft.clone());
        self.select_agent_chat(draft, w, cx);
    }

    pub(super) fn is_agent_new_draft(&self) -> bool {
        self.agent && self.agent_state.new_chat.as_ref() == Some(&self.chat.id)
    }

    fn agent_has_unsaved_draft(&self) -> bool {
        let Some(id) = &self.agent_state.new_chat else {
            return false;
        };
        if self.chat.chats.iter().any(|chat| &chat.id == id) {
            return false;
        }
        self.agent_state.drafts_present.contains(id)
    }

    pub(super) fn update_agent_draft_presence(&mut self, cx: &App) {
        if self.agent && self.chat.child.is_none() && !self.chat.id.is_empty() {
            let present = !self.chat.input.read(cx).value().trim().is_empty()
                || !self.chat.refs.items.is_empty();
            let changed = if present {
                self.agent_state.drafts_present.insert(self.chat.id.clone())
            } else {
                self.agent_state.drafts_present.remove(&self.chat.id)
            };
            if changed {
                self.invalidate_agent_history();
            }
        }
    }

    pub fn load_agent(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.read_sidebar_chats(true, cx);
        self.agent_state.loading_chat = true;
        self.agent_state.load_error = None;
        self.chat.tab = chat::PanelTab::Chat;
        self.chat.busy = true;
        self.chat.input.update(cx, |s, cx| {
            s.set_placeholder("Message the AmpleFile Agent", w, cx)
        });
        let state = self.state.clone();
        let executor = cx.background_executor().clone();
        let work = executor.clone().spawn(async move {
            let client = HostClient::launch(&state)?;
            submission::wait_for_agent_send(&state, &executor).await?;
            let records = client.list_agent()?;
            let chats = amplefile_core::list_chats(&state.join("management"))?;
            let folders = amplefile_core::Registry::load(&state)?.folders().to_vec();
            let saved =
                crate::preferences::read::<String>(&state.join("native-window/agent-chat.json"))?;
            let saved_draft =
                crate::preferences::read::<String>(&state.join("native-window/agent-draft.json"))?
                    .filter(|id| {
                        amplefile_core::valid_chat_id(id)
                            && !chats.iter().any(|chat| &chat.id == id)
                    });
            let latest = records
                .iter()
                .filter(|record| chats.iter().any(|chat| chat.id == record.request.chat_id))
                .max_by_key(|r| r.started_at_ms)
                .map(|r| r.request.chat_id.clone());
            let id = saved
                .filter(|id| saved_draft.as_ref() == Some(id) || chats.iter().any(|c| &c.id == id))
                .or(latest)
                .or_else(|| chats.first().map(|c| c.id.clone()));
            let drafts_present = chats
                .iter()
                .map(|chat| &chat.id)
                .chain(saved_draft.iter())
                .filter(|id| {
                    let key = (SCOPE.to_owned(), (*id).clone());
                    crate::chat_drafts::read(&state, &key).is_some_and(|draft| {
                        !draft.text.trim().is_empty() || !draft.items.is_empty()
                    })
                })
                .cloned()
                .collect();
            Ok::<_, std::io::Error>((
                id,
                saved_draft,
                chats,
                folders,
                drafts_present,
                session::read(&state),
            ))
        });
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = this.update_in(w, |this, w, cx| {
                this.chat.busy = false;
                this.agent_state.loading_chat = false;
                match result {
                    Ok((id, saved_draft, chats, folders, drafts_present, session)) => {
                        this.agent_state.load_error = None;
                        this.agent_state.new_chat = saved_draft;
                        this.agent_state.drafts_present = drafts_present;
                        this.chat.chats = chats;
                        this.invalidate_agent_history();
                        this.folders = folders;
                        this.refresh_worker_registry(w, cx);
                        this.observe_agent_activity(cx);
                        if let Some(id) = id {
                            this.open_chat(id, w, cx);
                        } else {
                            this.new_agent_chat(w, cx);
                        }
                        this.restore_agent_session(session, w, cx);
                    }
                    Err(e) => this.agent_state.load_error = Some(e.to_string()),
                }
                this.stage_agent_drafts(w, cx);
                cx.notify()
            });
        })
        .detach()
    }
}

impl FileManager {
    fn dismiss_agent(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.stash_draft(cx);
        self.save_agent_session(cx);
        w.remove_window();
    }
}
