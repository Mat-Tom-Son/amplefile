use super::*;
use amplefile_core::{ChatSummary, list_chats};
use amplefile_host::{HostClient, ManagementAct, Surface};
use serde_json::Value;
use std::time::{Duration, Instant};
#[derive(Clone)]
pub struct SidebarChat {
    pub folder: ConnectedFolder,
    pub chat: ChatSummary,
}
#[derive(Default)]
pub struct FolderPanel {
    pub chats: Vec<SidebarChat>,
    roots: Vec<(String, PathBuf)>,
    scan: u64,
    last: Option<Instant>,
    pub pending: Option<(String, String)>,
    pub templates: Vec<Value>,
    template_scope: Option<String>,
    pub changing: bool,
}
impl FileManager {
    pub fn read_sidebar_chats(&mut self, force: bool, cx: &mut Context<Self>) {
        let roots = self
            .folders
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
        self.extras.roots = roots;
        self.extras.last = Some(Instant::now());
        self.extras.scan += 1;
        let scan = self.extras.scan;
        let folders = self.folders.clone();
        let read = cx.background_executor().spawn(async move {
            let now = chrono::Utc::now();
            let mut chats = Vec::new();
            for folder in folders {
                let Ok(rows) = list_chats(&folder.root) else {
                    continue;
                };
                chats.extend(
                    rows.into_iter()
                        .filter(|c| {
                            c.archived_at.is_none()
                                && c.snoozed_until
                                    .as_ref()
                                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                                    .is_none_or(|t| t <= now)
                        })
                        .map(|chat| SidebarChat {
                            folder: folder.clone(),
                            chat,
                        }),
                );
            }
            chats.sort_by(|a, b| b.chat.updated_at.cmp(&a.chat.updated_at));
            chats.truncate(6);
            chats
        });
        cx.spawn(async move |this, cx| {
            let rows = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.extras.scan == scan {
                    this.extras.chats = rows;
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
        if !force && self.extras.template_scope == scope {
            return;
        }
        self.extras.template_scope = scope.clone();
        self.extras.templates.clear();
        self.extras.changing = false;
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
                if this.extras.template_scope.as_ref() == Some(&scope)
                    && let Ok(result) = result
                {
                    this.extras.templates = result["suggestions"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub fn toggle_template(&mut self, template: String, enabled: bool, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.as_ref().map(|f| f.id.clone()) else {
            return;
        };
        if self.extras.changing {
            return;
        }
        self.extras.changing = true;
        let state = self.state.clone();
        let scope = folder.clone();
        let act = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.management(
                Uuid::new_v4(),
                ManagementAct::SetTemplateEnabled {
                    folder,
                    template,
                    enabled,
                },
                Surface::MainWindow,
            )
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
    pub fn suggestions(&self) -> Vec<String> {
        if self.selected.len() > 1 {
            return vec!["Summarize each".into(), "Put these in a folder".into()];
        }
        if let Some(f) = self
            .cursor
            .and_then(|i| self.entries.get(i))
            .filter(|f| self.selected.contains(&f.path))
        {
            if f.kind == amplefile_core::EntryKind::Folder {
                return vec![
                    format!("Explain what’s in {}", f.name),
                    "Organize this folder".into(),
                ];
            }
            return vec![
                format!("Summarize {}", f.name),
                format!("Suggest a name for {}", f.name),
            ];
        }
        let mut suggestions = vec![];
        if let Some((base, _)) = self
            .entries
            .iter()
            .find_map(|f| f.name.split_once(".before-"))
        {
            suggestions.push(format!("Put {base} backups in one folder"));
            suggestions.push(format!("What changed across {base} backups?"));
        }
        if let Some(f) = self
            .entries
            .iter()
            .find(|f| f.name.ends_with(".py") && f.name.len() < 35)
        {
            suggestions.push(format!("Explain what {} does", f.name));
        }
        if let Some(f) = self
            .entries
            .iter()
            .find(|f| f.kind == amplefile_core::EntryKind::Folder && f.name.len() < 37)
        {
            suggestions.push(format!("Explain what’s in {}", f.name));
        }
        if suggestions.len() < 4 {
            suggestions.push("What’s in here?".into());
        }
        if suggestions.len() < 4 {
            suggestions.push("Organize this folder".into());
        }
        suggestions
    }
    pub fn send_suggestion(&mut self, text: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.folder.is_none() || self.chat.running().is_some() || self.chat.busy {
            return;
        }
        self.chat.input.update(cx, |s, cx| s.set_value(text, w, cx));
        self.send(w, cx)
    }
}
