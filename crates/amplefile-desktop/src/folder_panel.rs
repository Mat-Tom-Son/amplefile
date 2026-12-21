use super::*;
use amplefile_core::{ChatSummary, list_chats};
use amplefile_host::{HostClient, ManagementAct, Surface};
use serde_json::Value;
use std::time::{Duration, Instant};
#[derive(Clone)]
pub struct SidebarChat {
    pub folder: ConnectedFolder,
    pub chat: ChatSummary,
    pub working: bool,
    pub question: bool,
    pub replied_at: Option<String>,
}
#[derive(Clone)]
pub struct FolderStyle {
    pub color: u32,
    pub icon: Option<&'static str>,
}
impl FolderStyle {
    pub(crate) fn from_record(id: &str, value: &Value) -> Self {
        let color = amplefile_core::folder_accent(id, value);
        let icon = value["iconName"].as_str().and_then(|name| {
            crate::connected_folder_icons::resolve(name).or(match name {
                "download" | "downloads" | "inbox" => Some("archive"),
                "file" | "documents" | "file-text" => Some("document-text"),
                "image" | "photo" | "picture" => Some("camera"),
                "cog" => Some("settings"),
                "house" => Some("home"),
                "chat" | "message-square" => Some("messages"),
                "hard-drive" => Some("storage"),
                "monitor" => Some("desktop"),
                _ => None,
            })
        });
        Self { color, icon }
    }
}
#[derive(Default)]
pub struct FolderPanel {
    pub setup_offer: bool,
    pub prompt_busy: bool,
    pub pending: Option<(String, String)>,
    pub templates: Vec<Value>,
    pub(super) suggestion_read: Option<crate::folder_suggestions::Reading>,
    pub(super) suggestion_update_queued: bool,
    template_scope: Option<String>,
    template_read: u64,
    pub(super) templates_loading: bool,
    pub(super) templates_error: Option<String>,
    pub changing: bool,
    pub templates_collapsed: bool,
    pub(super) automations_focus: Option<gpui::FocusHandle>,
    pub worker_configured: Option<bool>,
}
const AUTOMATIONS_COLLAPSED: &str = "native-window/automations-collapsed.json";

impl FolderPanel {
    pub fn new(state: &Path) -> Self {
        Self {
            templates_collapsed: preferences::read(&state.join(AUTOMATIONS_COLLAPSED))
                .ok()
                .flatten()
                .unwrap_or_default(),
            ..Self::default()
        }
    }
}

// Every transcript watcher and the request journal refresh the same list.
// A window needs one read per burst, plus one more if a write arrives after
// that read started. Explicit navigation and Agent loads still start at once.
#[derive(Default, Debug, PartialEq, Eq)]
pub(super) enum ChatRefresh {
    #[default]
    Idle,
    Scheduled,
    Reading,
    ChangedDuringRead,
}

impl ChatRefresh {
    fn schedule(&mut self) -> bool {
        match self {
            Self::Idle => {
                *self = Self::Scheduled;
                true
            }
            Self::Reading => {
                *self = Self::ChangedDuringRead;
                false
            }
            Self::Scheduled | Self::ChangedDuringRead => false,
        }
    }

    fn finish(&mut self) -> bool {
        let again = *self == Self::ChangedDuringRead;
        *self = if again { Self::Scheduled } else { Self::Idle };
        again
    }
}

impl FileManager {
    pub fn toggle_automation_list(&mut self, cx: &mut Context<Self>) {
        self.inspector.folder_panel.templates_collapsed =
            !self.inspector.folder_panel.templates_collapsed;
        if let Err(err) = preferences::write(
            &self.state.join(AUTOMATIONS_COLLAPSED),
            &self.inspector.folder_panel.templates_collapsed,
        ) {
            self.chrome.error = Some(err.to_string());
        }
        cx.notify();
    }

    pub fn read_sidebar_chats(&mut self, force: bool, cx: &mut Context<Self>) {
        self.scan_sidebar_chats(force, cx).detach();
    }

    fn schedule_chat_refresh(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if !self.sidebar.chat_refresh.schedule() {
            return;
        }
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(delay).await;
                let Ok(scan) = view.update(cx, |v, cx| {
                    v.sidebar.chat_refresh = ChatRefresh::Reading;
                    v.scan_sidebar_chats(true, cx)
                }) else {
                    break;
                };
                scan.await;
                if !view
                    .update(cx, |v, _| v.sidebar.chat_refresh.finish())
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn scan_sidebar_chats(
        &mut self,
        force: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Task<()> {
        let folders = if self.agent {
            Vec::new()
        } else {
            self.sidebar.folders.clone()
        };
        let roots = folders
            .iter()
            .map(|f| (f.id.clone(), f.root.clone()))
            .collect::<Vec<_>>();
        if !force
            && self.sidebar.chat_roots == roots
            && self
                .sidebar
                .chats_read
                .is_some_and(|t| t.elapsed() < Duration::from_secs(15))
        {
            return gpui::Task::ready(());
        }
        self.sidebar
            .chat_watches
            .retain(|path, _| roots.iter().any(|(_, root)| root == path));
        let watched = self
            .sidebar
            .chat_watches
            .keys()
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        self.sidebar.chat_roots = roots;
        self.sidebar.chats_read = Some(Instant::now());
        self.sidebar.chat_scan += 1;
        let scan = self.sidebar.chat_scan;
        let current_folder = self.nav.folder.as_ref().map(|f| f.id.clone());
        let state = self.state.clone();
        let agent = self.agent;
        let need_watch = self.chat.branches.watcher.is_none();
        let read = cx.background_executor().spawn(async move {
            let scopes = if agent {
                vec![crate::agent::SCOPE.into()]
            } else {
                folders.iter().map(|f| f.id.clone()).collect()
            };
            let host = (!scopes.is_empty())
                .then(|| HostClient::launch(&state))
                .transpose();
            let watch = need_watch
                .then(|| {
                    crate::folder_watch::Subscription::open(state.join("requests"), false).ok()
                })
                .flatten();
            let activity: HashMap<_, _> = host
                .as_ref()
                .ok()
                .and_then(|host| host.as_ref())
                .and_then(|host| host.worker_chat_activity().ok())
                .unwrap_or_default()
                .into_iter()
                .map(|r| ((r.folder.clone(), r.chat.clone()), r))
                .collect();
            let branches = host
                .and_then(|h| h.map(|h| h.child_chats(scopes)).transpose())
                .map(Option::unwrap_or_default);
            let mut chats = Vec::new();
            let customizations = amplefile_core::read_appearances(&state).unwrap_or_default();
            let styles = folders
                .iter()
                .map(|f| {
                    let style = FolderStyle::from_record(
                        &f.id,
                        customizations.get(&f.id).unwrap_or(&Value::Null),
                    );
                    (f.id.clone(), style)
                })
                .collect();
            let mut added = Vec::new();
            let mut current_chats = None;
            for folder in folders {
                if !watched.contains(&folder.root)
                    && let Ok(events) =
                        crate::folder_watch::Subscription::chat_transcripts(&folder.root)
                {
                    added.push((folder.root.clone(), events));
                }
                let Ok(rows) = list_chats(&folder.root) else {
                    continue;
                };
                if !agent && current_folder.as_ref() == Some(&folder.id) {
                    current_chats = Some((folder.id.clone(), rows.clone()));
                }
                chats.extend(rows.into_iter().map(|chat| {
                    let status = activity.get(&(folder.id.clone(), chat.id.clone()));
                    SidebarChat {
                        folder: folder.clone(),
                        chat,
                        working: status.is_some_and(|status| status.working),
                        question: status.is_some_and(|status| status.question),
                        replied_at: status.and_then(|status| status.replied_at.clone()),
                    }
                }));
            }
            chats.sort_by(|a, b| b.chat.updated_at.cmp(&a.chat.updated_at));
            (chats, styles, branches, watch, added, current_chats)
        });
        cx.spawn(async move |this, cx| {
            let (mut rows, styles, branches, watch, added, current_chats) = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.sidebar.chat_scan == scan {
                    if let Some((scope, chats)) = current_chats
                        && this.nav.folder.as_ref().is_some_and(|f| f.id == scope)
                    {
                        this.chat.chats = chats;
                    }
                    for (folder, events) in added {
                        let watch = cx.spawn(async move |view, cx| {
                            while let Ok(paths) = events.changed_children().await {
                                if paths.is_some_and(|p| p.is_empty()) {
                                    continue;
                                }
                                if view
                                    .update(cx, |v, cx| {
                                        v.schedule_chat_refresh(Duration::from_millis(80), cx);
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        });
                        this.sidebar.chat_watches.insert(folder, watch);
                    }
                    if let Ok(mut branches) = branches {
                        for child in &mut branches {
                            if let Some(r) = rows.iter().find(|r| {
                                r.folder.id == child.folder
                                    && r.chat.id == child.chat
                                    && r.chat.title != "New Chat"
                            }) {
                                child.title = r.chat.title.clone();
                            }
                        }
                        if this.chat.branches.rows != branches {
                            this.chat.branches.rows = branches;
                            this.invalidate_agent_history(cx);
                        }
                    }
                    rows.retain(|r| this.chat.branches.find(&r.folder.id, &r.chat.id).is_none());
                    this.sidebar.chats = rows;
                    this.mark_current_reply_seen(cx);
                    this.refresh_folder_activity();
                    this.update_chat_order(cx);
                    if let Some(watch) = watch {
                        this.chat.branches.watcher = Some(cx.spawn(async move |view, cx| {
                            while let Ok(paths) = watch.changed_children().await {
                                if paths.is_some_and(|p| {
                                    !p.iter().any(|v| {
                                        v.file_name().is_some_and(|n| {
                                            n == "requests.jsonl" || n == "questions.jsonl"
                                        })
                                    })
                                }) {
                                    continue;
                                }
                                // Batch journal writes from the same admission or settle.
                                if view
                                    .update(cx, |v, cx| {
                                        v.schedule_chat_refresh(Duration::from_millis(175), cx)
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        }));
                    }
                    this.sidebar.styles = styles;
                    cx.notify()
                }
            });
        })
    }
    pub fn visit_chat(
        &mut self,
        folder: ConnectedFolder,
        id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.folder.as_ref().is_some_and(|f| f.id == folder.id) {
            self.open_chat(id, w, cx)
        } else {
            self.inspector.folder_panel.pending = Some((folder.id, id));
            self.go(folder.root, w, cx)
        }
    }
    pub fn read_templates(&mut self, force: bool, cx: &mut Context<Self>) {
        let scope = self.nav.folder.as_ref().map(|f| f.id.clone());
        let scope_changed = self.inspector.folder_panel.template_scope != scope;
        if !force && !scope_changed {
            return;
        }
        // Keep this folder's switches mounted while refreshing their state.
        if scope_changed {
            self.inspector.folder_panel.templates.clear();
            self.inspector.folder_panel.changing = false;
        }
        self.inspector.folder_panel.template_scope = scope.clone();
        self.inspector.folder_panel.template_read += 1;
        let ticket = self.inspector.folder_panel.template_read;
        self.inspector.folder_panel.templates_loading = scope.is_some();
        self.inspector.folder_panel.templates_error = None;
        let Some(scope) = scope else { return };
        let state = self.state.clone();
        let id = scope.clone();
        let read = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.management(
                Uuid::new_v4(),
                ManagementAct::FolderAutomationSuggestions { folder: id },
                Surface::MainWindow,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.folder_panel.template_read != ticket {
                    return;
                }
                this.inspector.folder_panel.templates_loading = false;
                match result {
                    Ok(result) => {
                        this.inspector.folder_panel.templates = result["suggestions"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                    }
                    Err(error) => {
                        this.inspector.folder_panel.templates_error = Some(error.to_string())
                    }
                }
                cx.notify();
            });
        })
        .detach()
    }
    pub fn toggle_template(&mut self, row: Value, enabled: bool, cx: &mut Context<Self>) {
        let Some(folder) = self.nav.folder.as_ref().map(|f| f.id.clone()) else {
            return;
        };
        if self.inspector.folder_panel.changing
            || self.inspector.folder_panel.templates_loading
            || self.inspector.folder_panel.templates_error.is_some()
        {
            return;
        }
        let act = if row["existing"] == true {
            let Some(id) = row["automationId"].as_str() else {
                return;
            };
            ManagementAct::SetAutomationEnabled {
                id: id.to_owned(),
                enabled,
            }
        } else {
            let Some(id) = row["templateId"].as_str() else {
                return;
            };
            ManagementAct::SetTemplateEnabled {
                folder: folder.clone(),
                template: id.to_owned(),
                enabled,
            }
        };
        self.inspector.folder_panel.changing = true;
        let state = self.state.clone();
        let scope = folder.clone();
        let act = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.management(Uuid::new_v4(), act, Surface::MainWindow)
        });
        cx.spawn(async move |this, cx| {
            let result = act.await;
            let _ = this.update(cx, |this, cx| {
                if this.nav.folder.as_ref().is_some_and(|f| f.id == scope) {
                    this.inspector.folder_panel.changing = false;
                    if let Err(e) = result {
                        this.chrome.error = Some(e.to_string())
                    } else {
                        this.read_templates(true, cx)
                    }
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify()
    }
    pub fn send_suggestion(&mut self, text: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav.folder.is_none() || self.chat.running().is_some() || self.chat.busy {
            return;
        }
        self.chat.input.update(cx, |s, cx| s.set_value(text, w, cx));
        self.send(w, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::ChatRefresh;

    #[test]
    fn simultaneous_watches_share_a_read_and_an_edit_during_it_gets_one_more() {
        let mut queue = ChatRefresh::default();
        assert!(queue.schedule());
        for _ in 0..64 {
            assert!(!queue.schedule());
        }
        assert_eq!(queue, ChatRefresh::Scheduled);
        queue = ChatRefresh::Reading;
        for _ in 0..64 {
            assert!(!queue.schedule());
        }
        assert!(queue.finish());
        assert!(!queue.schedule());
        queue = ChatRefresh::Reading;
        assert!(!queue.finish());
        assert_eq!(queue, ChatRefresh::Idle);
        assert!(queue.schedule());
    }
}
