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
    pub chats: Vec<SidebarChat>,
    pub sidebar_chats: crate::sidebar_chats::ChatList,
    pub branches: crate::child_chats::Branches,
    pub styles: std::collections::HashMap<String, FolderStyle>,
    roots: Vec<(String, PathBuf)>,
    transcript_watches: std::collections::HashMap<PathBuf, gpui::Task<()>>,
    scan: u64,
    last: Option<Instant>,
    pub pending: Option<(String, String)>,
    pub templates: Vec<Value>,
    pub(super) suggestion_read: Option<crate::folder_suggestions::Reading>,
    template_scope: Option<String>,
    template_read: u64,
    pub(super) templates_loading: bool,
    pub(super) templates_error: Option<String>,
    pub changing: bool,
    pub templates_collapsed: bool,
    pub worker_configured: Option<bool>,
}
const AUTOMATIONS_COLLAPSED: &str = "native-window/automations-collapsed.json";

impl FolderPanel {
    pub fn new(state: &Path) -> Self {
        Self {
            sidebar_chats: crate::sidebar_chats::ChatList::load(state),
            templates_collapsed: preferences::read(&state.join(AUTOMATIONS_COLLAPSED))
                .ok()
                .flatten()
                .unwrap_or_default(),
            ..Self::default()
        }
    }
}

impl FileManager {
    pub fn toggle_automation_list(&mut self, cx: &mut Context<Self>) {
        self.extras.templates_collapsed = !self.extras.templates_collapsed;
        if let Err(err) = preferences::write(
            &self.state.join(AUTOMATIONS_COLLAPSED),
            &self.extras.templates_collapsed,
        ) {
            self.error = Some(err.to_string());
        }
        cx.notify();
    }

    pub fn read_sidebar_chats(&mut self, force: bool, cx: &mut Context<Self>) {
        let folders = if self.agent {
            Vec::new()
        } else {
            self.folders.clone()
        };
        let roots = folders
            .iter()
            .map(|f| (f.id.clone(), f.root.clone()))
            .collect::<Vec<_>>();
        if !force
            && self.extras.roots == roots
            && self
                .extras
                .last
                .is_some_and(|t| t.elapsed() < Duration::from_secs(15))
        {
            return;
        }
        self.extras
            .transcript_watches
            .retain(|path, _| roots.iter().any(|(_, root)| root == path));
        let watched = self
            .extras
            .transcript_watches
            .keys()
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        self.extras.roots = roots;
        self.extras.last = Some(Instant::now());
        self.extras.scan += 1;
        let scan = self.extras.scan;
        let current_folder = self.folder.as_ref().map(|f| f.id.clone());
        let state = self.state.clone();
        let agent = self.agent;
        let need_watch = self.extras.branches.watcher.is_none();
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
                if this.extras.scan == scan {
                    if let Some((scope, chats)) = current_chats
                        && this.folder.as_ref().is_some_and(|f| f.id == scope)
                    {
                        this.chat.chats = chats;
                    }
                    for (folder, events) in added {
                        let watch = cx.spawn(async move |view, cx| {
                            while events.changed_children().await.is_ok() {
                                cx.background_executor()
                                    .timer(Duration::from_millis(80))
                                    .await;
                                if view
                                    .update(cx, |v, cx| {
                                        v.read_sidebar_chats(true, cx);
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        });
                        this.extras.transcript_watches.insert(folder, watch);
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
                        if this.extras.branches.rows != branches {
                            this.extras.branches.rows = branches;
                            this.invalidate_agent_history(cx);
                        }
                    }
                    rows.retain(|r| {
                        this.extras
                            .branches
                            .find(&r.folder.id, &r.chat.id)
                            .is_none()
                    });
                    this.extras.chats = rows;
                    this.mark_current_reply_seen();
                    this.refresh_folder_activity();
                    this.update_chat_order(cx);
                    if let Some(watch) = watch {
                        this.extras.branches.watcher = Some(cx.spawn(async move |view, cx| {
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
                                cx.background_executor()
                                    .timer(Duration::from_millis(175))
                                    .await;
                                if view
                                    .update(cx, |v, cx| v.read_sidebar_chats(true, cx))
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        }));
                    }
                    this.extras.styles = styles;
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub fn visit_chat(
        &mut self,
        folder: ConnectedFolder,
        id: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder.as_ref().is_some_and(|f| f.id == folder.id) {
            self.open_chat(id, w, cx)
        } else {
            self.extras.pending = Some((folder.id, id));
            self.go(folder.root, w, cx)
        }
    }
    pub fn read_templates(&mut self, force: bool, cx: &mut Context<Self>) {
        let scope = self.folder.as_ref().map(|f| f.id.clone());
        let scope_changed = self.extras.template_scope != scope;
        if !force && !scope_changed {
            return;
        }
        // Keep this folder's switches mounted while refreshing their state.
        if scope_changed {
            self.extras.templates.clear();
            self.extras.changing = false;
        }
        self.extras.template_scope = scope.clone();
        self.extras.template_read += 1;
        let ticket = self.extras.template_read;
        self.extras.templates_loading = scope.is_some();
        self.extras.templates_error = None;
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
                if this.extras.template_read != ticket {
                    return;
                }
                this.extras.templates_loading = false;
                match result {
                    Ok(result) => {
                        this.extras.templates = result["suggestions"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                    }
                    Err(error) => this.extras.templates_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach()
    }
    pub fn toggle_template(&mut self, row: Value, enabled: bool, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.as_ref().map(|f| f.id.clone()) else {
            return;
        };
        if self.extras.changing
            || self.extras.templates_loading
            || self.extras.templates_error.is_some()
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
        self.extras.changing = true;
        let state = self.state.clone();
        let scope = folder.clone();
        let act = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.management(Uuid::new_v4(), act, Surface::MainWindow)
        });
        cx.spawn(async move |this, cx| {
            let result = act.await;
            let _ = this.update(cx, |this, cx| {
                if this.folder.as_ref().is_some_and(|f| f.id == scope) {
                    this.extras.changing = false;
                    if let Err(e) = result {
                        this.error = Some(e.to_string())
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
        if self.folder.is_none() || self.chat.running().is_some() || self.chat.busy {
            return;
        }
        self.chat.input.update(cx, |s, cx| s.set_value(text, w, cx));
        self.send(w, cx)
    }
}
