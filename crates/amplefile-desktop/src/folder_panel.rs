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
#[derive(Clone)]
pub struct FolderStyle {
    pub color: u32,
    pub icon: Option<&'static str>,
}
impl FolderStyle {
    fn from_record(id: &str, value: &Value) -> Self {
        let hex = value["primary"]["referenceHex"]
            .as_str()
            .or_else(|| value["color"].as_str());
        // Released Connected Folders without an explicit color keep the
        // same named palette entry when they move between devices.
        let palette = [
            0x60646c, 0xce2c31, 0xcc4e00, 0xab6400, 0x5c7c2e, 0x1a7f37, 0x0e7490, 0x0d74ce,
            0x6550b9, 0x953ea3, 0xc2298a, 0x815e46,
        ];
        let hash = id.encode_utf16().fold(0u32, |hash, ch| {
            hash.wrapping_mul(31).wrapping_add(u32::from(ch))
        });
        let color = hex
            .and_then(|h| u32::from_str_radix(h.strip_prefix('#')?, 16).ok())
            .unwrap_or(palette[(hash as usize) % palette.len()]);
        let icon = match value["iconName"].as_str() {
            Some("download" | "downloads" | "inbox" | "archive") => Some("downloads"),
            Some("file" | "document" | "documents" | "file-text") => Some("documents"),
            Some("image" | "photo" | "camera" | "picture") => Some("pictures"),
            Some("settings" | "cog") => Some("settings"),
            Some("home" | "house") => Some("home"),
            Some("messages" | "chat" | "message-square") => Some("chat"),
            Some("database" | "hard-drive") => Some("drive"),
            Some("desktop" | "monitor" | "laptop") => Some("desktop"),
            Some("folder") => Some("folder"),
            _ => None,
        };
        Self { color, icon }
    }
}
#[derive(Default)]
pub struct FolderPanel {
    pub setup_offer: bool,
    pub prompt_busy: bool,
    pub chats: Vec<SidebarChat>,
    pub styles: std::collections::HashMap<String, FolderStyle>,
    roots: Vec<(String, PathBuf)>,
    scan: u64,
    last: Option<Instant>,
    pub pending: Option<(String, String)>,
    pub templates: Vec<Value>,
    template_scope: Option<String>,
    pub changing: bool,
    pub show_all_templates: bool,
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
        let state = self.state.clone();
        let read = cx.background_executor().spawn(async move {
            let now = chrono::Utc::now();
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
            (chats, styles)
        });
        cx.spawn(async move |this, cx| {
            let (rows, styles) = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.extras.scan == scan {
                    this.extras.chats = rows;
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
        if !force && self.extras.template_scope == scope {
            return;
        }
        self.extras.template_scope = scope.clone();
        self.extras.templates.clear();
        if !force {
            self.extras.show_all_templates = false;
        }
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
        if !self.selected.is_empty() {
            self.attach_selected(cx);
        }
        self.chat.input.update(cx, |s, cx| s.set_value(text, w, cx));
        self.send(w, cx)
    }
}
