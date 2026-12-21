//! The persisted tab session and restoration of a tab's view state.
use super::*;
use serde::{Deserialize, Serialize};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

// The two stacks are saved independently, starting with their newest entries.
pub(super) const SAVED_NAVIGATION_DEPTH: usize = 20;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct SavedTabs {
    pub(super) version: u8,
    pub(super) active: usize,
    pub(super) show_bar: bool,
    #[serde(default)]
    pub(super) chats_filter: crate::sidebar_chats::Filter,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) active_connected_folder: Option<String>,
    pub(super) tabs: Vec<SavedTab>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct SavedTab {
    pub(super) location: Vec<u8>,
    #[cfg(target_os = "macos")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) volume: Option<amplefile_platform::MacVolumeBinding>,
    #[cfg(target_os = "macos")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) history_volumes: Vec<amplefile_platform::MacVolumeBinding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) folder_drafts: Vec<folder_drafts::FolderDraft>,
    pub(super) back: Vec<SavedPlace>,
    pub(super) forward: Vec<SavedPlace>,
    #[serde(default)]
    pub(super) recents: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) trash: Option<trash::SavedTrash>,
    #[serde(default)]
    pub(super) view: SavedView,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SavedView {
    pub(super) panel: Option<bool>,
    pub(super) selected: Vec<Vec<u8>>,
    pub(super) offset: [f32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) icon_anchor: Option<file_list::IconAnchor>,
    pub(super) chat: Option<(String, String)>,
    pub(super) query: Option<String>,
    #[serde(default)]
    pub(super) search_scope: search::Scope,
    pub(super) history: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum SavedPlace {
    Folder(Vec<u8>),
    Recents { recents: bool },
    Trash { trash: bool },
}
impl SavedPlace {
    pub(super) fn from_place(loc: &Location) -> Self {
        match loc {
            Location::Folder(p) => Self::Folder(p.as_os_str().as_bytes().to_vec()),
            Location::Special(SpecialPlace::Recents) => Self::Recents { recents: true },
            Location::Special(SpecialPlace::Trash) => Self::Trash { trash: true },
        }
    }
    pub(super) fn read(&self) -> Option<Location> {
        match self {
            Self::Folder(bytes) => {
                let p = PathBuf::from(std::ffi::OsString::from_vec(bytes.clone()));
                p.is_absolute().then_some(Location::Folder(p))
            }
            Self::Recents { recents } => {
                recents.then_some(Location::Special(SpecialPlace::Recents))
            }
            Self::Trash { trash } => trash.then_some(Location::Special(SpecialPlace::Trash)),
        }
    }
}
impl SavedTab {
    pub(super) fn special(&self) -> Option<SpecialPlace> {
        if self.trash.is_some() {
            Some(SpecialPlace::Trash)
        } else {
            self.recents.then_some(SpecialPlace::Recents)
        }
    }
    pub(super) fn at(path: &std::path::Path) -> Self {
        Self {
            location: path.as_os_str().as_bytes().to_vec(),
            ..Default::default()
        }
    }
    // A redirected tab keeps its unrelated folder drafts and history. A
    // selection, search, Chat and scroll position belong to one location.
    pub(super) fn redirect(&mut self, path: &Path, _cx: &App) {
        self.location = path.as_os_str().as_bytes().to_vec();
        if self.special().is_none() {
            self.view = SavedView {
                panel: self.view.panel,
                ..Default::default()
            };
        }
        #[cfg(target_os = "macos")]
        {
            self.volume = drives::mounts::Inventory::binding(path, _cx);
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn with_current_volume(mut self, cx: &App) -> Self {
        self.volume = drives::mounts::Inventory::binding(&self.path(), cx);
        self
    }

    pub(super) fn path(&self) -> PathBuf {
        PathBuf::from(std::ffi::OsString::from_vec(self.location.clone()))
    }
    pub(super) fn from_view(view: &FileManager, cx: &App) -> Self {
        let history = |paths: &[Location]| {
            paths
                .iter()
                .skip(paths.len().saturating_sub(SAVED_NAVIGATION_DEPTH))
                .map(SavedPlace::from_place)
                .collect()
        };
        let offset = view.browser.scroll.0.borrow().base_handle.offset();
        let saved_view = view.nav.restoring.clone().unwrap_or_else(|| SavedView {
            panel: Some(
                view.inspector
                    .panel_before_special
                    .unwrap_or(view.inspector.visible),
            ),
            selected: view
                .browser
                .selected
                .iter()
                .map(|p| p.as_os_str().as_bytes().to_vec())
                .collect(),
            offset: [offset.x.into(), offset.y.into()],
            icon_anchor: view.browser.visible_icon(),
            chat: view
                .nav
                .folder
                .as_ref()
                .filter(|_| view.chat.tab == chat::PanelTab::Chat && !view.chat.id.is_empty())
                .map(|f| {
                    (
                        f.id.clone(),
                        view.chat
                            .drafts
                            .last_chat
                            .get(&f.id)
                            .cloned()
                            .unwrap_or_else(|| view.chat.id.clone()),
                    )
                }),
            query: view
                .search
                .has_query
                .then(|| view.search.input.read(cx).value().to_string()),
            search_scope: view.search.scope,
            history: view.chat.tab == chat::PanelTab::History || view.chat.return_to_history,
        });
        Self {
            view: saved_view,
            folder_drafts: view.folder_drafts(cx),
            location: view.nav.path.as_os_str().as_bytes().to_vec(),
            #[cfg(target_os = "macos")]
            volume: view.nav.volume.clone(),
            #[cfg(target_os = "macos")]
            history_volumes: view.nav.history_volumes(cx),
            recents: view.nav.special == Some(SpecialPlace::Recents),
            trash: view
                .nav
                .is_trash()
                .then(|| view.browser.trash.saved.clone()),
            back: history(&view.nav.back),
            forward: history(&view.nav.forward),
        }
    }
}
impl FileTabs {
    pub fn save(&self, cx: &App) {
        if let Some(tab) = self.tabs.get(self.active).and_then(|tab| tab.view.as_ref()) {
            tab.read(cx).flush_chat_draft(cx);
        }
        self.save_session(cx);
    }

    pub(super) fn save_session(&self, cx: &App) {
        let Some(file) = &self.session else { return };
        let tabs = self
            .tabs
            .iter()
            .map(|tab| {
                tab.view.as_ref().map_or_else(
                    || tab.saved.clone(),
                    |v| SavedTab::from_view(v.read(cx), cx),
                )
            })
            .collect();
        let saved = SavedTabs {
            version: 1,
            active: self.active,
            show_bar: self.show_bar,
            chats_filter: self.chats_filter,
            active_connected_folder: self.active_connected_folder.borrow().clone(),
            tabs,
        };
        if let Err(e) = crate::preferences::write(file, &saved) {
            eprintln!("Could not save folder tabs: {e}");
        }
    }
}

pub(super) fn hidden_files_path(state: &Path) -> PathBuf {
    state.join("native-window/show-hidden-files.json")
}
impl FileManager {
    pub fn restore_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.nav.restoring.take() else {
            return;
        };
        self.browser.selected = saved
            .selected
            .into_iter()
            .map(|b| PathBuf::from(std::ffi::OsString::from_vec(b)))
            .collect();
        self.browser.reconcile_listing_selection();
        self.refresh_item_info(cx);
        if let Some(panel) = saved.panel {
            if self.nav.special.is_some() {
                self.inspector.visible = false;
                if panel {
                    self.inspector.panel_before_special = Some(true);
                }
            } else {
                self.inspector.visible = panel;
            }
        }
        self.chat.return_to_history = saved.history;
        if saved.offset.iter().all(|n| n.is_finite()) && saved.offset != [0., 0.] {
            self.browser
                .scroll
                .0
                .borrow()
                .base_handle
                .set_offset(gpui::point(
                    gpui::Pixels::from(saved.offset[0]),
                    gpui::Pixels::from(saved.offset[1]),
                ));
        }
        self.browser.restore_icon(saved.icon_anchor);
        let saved_chat = saved.chat.filter(|(id, chat)| {
            self.chat.drafts.last_chat.insert(id.clone(), chat.clone());
            self.nav.folder.as_ref().is_some_and(|f| f.id == *id)
        });
        if let Some((_, chat)) = saved_chat {
            if saved.history {
                self.chat.tab = chat::PanelTab::History;
            }
            self.restore_chat(chat, w, cx);
        } else if saved.history && self.nav.folder.is_some() {
            self.show_history(cx);
        }
        self.search.scope = saved.search_scope;
        if let Some(q) = saved.query
            && self.nav.special != Some(SpecialPlace::Recents)
        {
            self.search.input.update(cx, |s, cx| s.set_value(q, w, cx));
            self.search_files(false, cx);
        }
    }
}
