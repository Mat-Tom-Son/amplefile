use super::*;
use amplefile_host::HostClient;
use gpui::Global;
pub const SCOPE: &str = "amplefile-agent";
actions!(management, [OpenAgent]);
struct AgentHandle(gpui::AnyWindowHandle, gpui::WeakEntity<FileManager>);
impl Global for AgentHandle {}
pub fn open(state: PathBuf, cx: &mut App) {
    open_at(state, None, cx)
}
pub fn open_at(state: PathBuf, anchor: Option<(i32, i32)>, cx: &mut App) {
    if let Some(handle) = cx.try_global::<AgentHandle>().map(|h| h.0)
        && handle.update(cx, |_, w, _| w.activate_window()).is_ok()
    {
        return;
    }
    let mut bounds = Bounds::centered(None, size(px(510.), px(720.)), cx);
    if let Some((x, y)) = anchor {
        let p = gpui::point(px(x as f32), px(y as f32));
        if let Some(screen) = cx
            .displays()
            .iter()
            .map(|d| d.bounds())
            .find(|b| b.contains(&p))
        {
            bounds.size.width = bounds.size.width.min(screen.size.width);
            bounds.size.height = bounds.size.height.min(screen.size.height);
            bounds.origin = gpui::point(
                (p.x - bounds.size.width / 2.)
                    .clamp(screen.origin.x, screen.right() - bounds.size.width),
                p.y.clamp(screen.origin.y, screen.bottom() - bounds.size.height),
            );
        }
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(340.), px(340.))),
        titlebar: Some(TitlebarOptions {
            title: Some("AmpleFile Agent".into()),
            ..Default::default()
        }),
        app_id: Some("com.amplefile.desktop.rust-development".into()),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, move |w, cx| {
        let view = cx.new(|cx| FileManager::surface(state.join("management"), state, true, w, cx));
        cx.set_global(AgentHandle(w.window_handle(), view.downgrade()));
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
    open(state, cx);
    let handle = cx
        .try_global::<AgentHandle>()
        .ok_or_else(|| std::io::Error::other("Could not open the AmpleFile Agent."))?;
    let (window, view) = (handle.0, handle.1.clone());
    window
        .update(cx, move |_, w, cx| {
            view.update(cx, |s, cx| {
                s.overview.pending_drafts.push(text);
                if !s.overview.loading_chat {
                    s.stage_agent_drafts(w, cx);
                }
            })
        })
        .and_then(|result| result)
        .map_err(std::io::Error::other)
}
#[derive(Default)]
pub struct Overview {
    loading_chat: bool,
    pending_drafts: Vec<String>,
    pub open: bool,
    pub data: Option<serde_json::Value>,
    pub error: Option<String>,
    pub busy: bool,
}
impl FileManager {
    fn stage_agent_drafts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.overview.pending_drafts.is_empty() {
            return;
        }
        self.overview.open = false;
        self.chat.tab = chat::PanelTab::Chat;
        let staged = std::mem::take(&mut self.overview.pending_drafts);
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
    pub fn show_overview(&mut self, cx: &mut Context<Self>) {
        if self.overview.open {
            self.overview.open = false;
            cx.notify();
            return;
        }
        self.overview.open = true;
        self.read_overview(cx);
    }
    pub fn read_overview(&mut self, cx: &mut Context<Self>) {
        if self.overview.busy {
            return;
        }
        self.overview.busy = true;
        let state = self.state.clone();
        let job = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.management(
                Uuid::new_v4(),
                amplefile_host::ManagementAct::AgentOverview,
                amplefile_host::Surface::Popover,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.overview.busy = false;
                this.overview.error = None;
                match result {
                    Ok(data) => this.overview.data = Some(data),
                    Err(e) => this.overview.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub fn mark_overview_seen(&mut self, cursor: String, cx: &mut Context<Self>) {
        if self.overview.busy {
            return;
        }
        self.overview.busy = true;
        let state = self.state.clone();
        let job = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.management(
                Uuid::new_v4(),
                amplefile_host::ManagementAct::MarkOverviewSeen { cursor },
                amplefile_host::Surface::Popover,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.overview.busy = false;
                match result {
                    Ok(_) => this.read_overview(cx),
                    Err(e) => this.overview.error = Some(e.to_string()),
                };
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }

    pub fn chat_context(&self) -> Option<(PathBuf, String)> {
        if self.agent {
            Some((self.state.join("management"), SCOPE.into()))
        } else {
            self.folder.as_ref().map(|f| (f.root.clone(), f.id.clone()))
        }
    }
    pub fn load_agent(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.read_sidebar_chats(true, cx);
        self.overview.loading_chat = true;
        self.chat.tab = chat::PanelTab::Chat;
        self.chat.busy = true;
        self.chat.input.update(cx, |s, cx| {
            s.set_placeholder("Message the AmpleFile Agent", w, cx)
        });
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            let client = HostClient::launch(&state)?;
            let records = client.list_agent()?;
            let chats = amplefile_core::list_chats(&state.join("management"))?;
            let saved =
                crate::preferences::read::<String>(&state.join("native-window/agent-chat.json"))?;
            let latest = records
                .iter()
                .filter(|r| chats.iter().any(|chat| chat.id == r.request.chat_id))
                .max_by_key(|r| r.started_at_ms)
                .map(|r| r.request.chat_id.clone());
            let id = saved
                .filter(|id| chats.iter().any(|c| &c.id == id))
                .or(latest)
                .or_else(|| chats.first().map(|c| c.id.clone()))
                .unwrap_or_else(|| format!("conversation-{}", Uuid::new_v4()));
            Ok::<_, std::io::Error>((id, chats))
        });
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = this.update_in(w, |this, w, cx| {
                this.chat.busy = false;
                this.overview.loading_chat = false;
                match result {
                    Ok((id, chats)) => {
                        this.chat.chats = chats;
                        this.open_chat(id, w, cx)
                    }
                    Err(e) => this.chat.error = Some(e.to_string()),
                }
                this.stage_agent_drafts(w, cx);
                cx.notify()
            });
        })
        .detach()
    }

    pub(super) fn confirm_agent_chat_delete(
        &self,
        chat: &amplefile_core::ChatSummary,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = format!("Delete “{}”?", chat.title);
        let id = chat.id.clone();
        let view = cx.weak_entity();
        crate::dialog::FileDialog::new(title, || "Move this Chat to Recently Deleted")
            .confirm(
                "Delete",
                gpui_component::button::ButtonVariant::Danger,
                move |w, cx| {
                    let _ = view.update(cx, |view, cx| view.delete_agent_chat(id.clone(), w, cx));
                    true
                },
            )
            .show(w, cx);
    }

    fn delete_agent_chat(&mut self, chat: String, w: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let id = chat.clone();
        let work = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.management(
                Uuid::new_v4(),
                amplefile_host::ManagementAct::DeleteAgentChat { chat: id },
                amplefile_host::Surface::Popover,
            )
        });
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = this.update_in(w, |this, w, cx| {
                match result {
                    Ok(result) if result["recentlyDeleted"]["sourceRemoval"].is_null() => {
                        this.chat.chats.retain(|row| row.id != chat);
                        if this.chat.id == chat {
                            let next = this
                                .chat
                                .chats
                                .first()
                                .map(|row| row.id.clone())
                                .unwrap_or_else(|| format!("conversation-{}", Uuid::new_v4()));
                            this.open_chat(next, w, cx);
                        }
                    }
                    Ok(result) => {
                        this.chat.error = result["recentlyDeleted"]["note"]
                            .as_str()
                            .map(str::to_owned);
                    }
                    Err(e) => this.chat.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
