mod chat_menu;
mod labels;
pub(super) mod release;
use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::ControlFeedback;
use crate::motion::{ClosingTab, TAB_GAP, TAB_HEIGHT, TAB_WIDTH, TabEntry, control_glyph};
use amplefile_platform::OpenTarget;
use gpui::{EventEmitter, ScrollHandle, Subscription, div};
use gpui_component::tooltip::Tooltip;
use serde::{Deserialize, Serialize};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

actions!(
    folder_tabs,
    [NewTab, CloseTab, NextTab, PriorTab, ToggleTabBar]
);
pub fn bind(cx: &mut App) {
    let cmd = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.bind_keys([
        KeyBinding::new(&format!("{cmd}-t"), NewTab, None),
        KeyBinding::new(&format!("{cmd}-w"), CloseTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PriorTab, None),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-]"
            } else {
                "ctrl-pagedown"
            },
            NextTab,
            None,
        ),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-["
            } else {
                "ctrl-pageup"
            },
            PriorTab,
            None,
        ),
    ]);
}
const TAB_LIMIT: usize = 64;

fn tab_hover_colors() -> (gpui::Rgba, gpui::Rgba) {
    use crate::appearance::{Palette, is_light, settings};
    let (color, tab, control) = match (settings().palette, is_light()) {
        (Palette::Original, true) => (gpui::rgb(0x000000), 0.05, 0.09),
        (Palette::Original, false) => (gpui::rgb(0xffffff), 0.06, 0.14),
        _ => (rgb(Color::Text), 0.06, 0.11),
    };
    (
        gpui::Rgba { a: tab, ..color },
        gpui::Rgba {
            a: control,
            ..color
        },
    )
}

pub enum TabEvent {
    Navigated,
    MeasuredSizeChanged,
    HiddenFiles(bool),
    ChatsFilter(crate::sidebar_chats::Filter),
    Open(PathBuf),
    OpenSpecial(SpecialPlace),
    OpenLocation(Location, bool),
    DriveEjected {
        mounts: Vec<PathBuf>,
        fallback: PathBuf,
        name: String,
    },
}
impl EventEmitter<TabEvent> for FileManager {}

#[derive(Default, Serialize, Deserialize)]
struct SavedTabs {
    version: u8,
    active: usize,
    show_bar: bool,
    #[serde(default)]
    chats_filter: crate::sidebar_chats::Filter,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_connected_folder: Option<String>,
    tabs: Vec<SavedTab>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct SavedTab {
    location: Vec<u8>,
    back: Vec<SavedPlace>,
    forward: Vec<SavedPlace>,
    #[serde(default)]
    recents: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trash: Option<trash::SavedTrash>,
    #[serde(default)]
    view: SavedView,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SavedView {
    panel: Option<bool>,
    selected: Vec<Vec<u8>>,
    offset: [f32; 2],
    chat: Option<(String, String)>,
    query: Option<String>,
    #[serde(default)]
    search_scope: search::Scope,
    history: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum SavedPlace {
    Folder(Vec<u8>),
    Recents { recents: bool },
    Trash { trash: bool },
}
impl SavedPlace {
    fn from_place(loc: &Location) -> Self {
        match loc {
            Location::Folder(p) => Self::Folder(p.as_os_str().as_bytes().to_vec()),
            Location::Special(SpecialPlace::Recents) => Self::Recents { recents: true },
            Location::Special(SpecialPlace::Trash) => Self::Trash { trash: true },
        }
    }
    fn read(&self) -> Option<Location> {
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
    fn special(&self) -> Option<SpecialPlace> {
        if self.trash.is_some() {
            Some(SpecialPlace::Trash)
        } else {
            self.recents.then_some(SpecialPlace::Recents)
        }
    }
    fn at(path: &std::path::Path) -> Self {
        Self {
            location: path.as_os_str().as_bytes().to_vec(),
            ..Default::default()
        }
    }
    fn path(&self) -> PathBuf {
        PathBuf::from(std::ffi::OsString::from_vec(self.location.clone()))
    }
    fn from_view(view: &FileManager, cx: &App) -> Self {
        let history = |paths: &[Location]| {
            paths
                .iter()
                .skip(paths.len().saturating_sub(20))
                .map(SavedPlace::from_place)
                .collect()
        };
        let offset = view.scroll.0.borrow().base_handle.offset();
        let saved_view = view.restoring.clone().unwrap_or_else(|| SavedView {
            panel: Some(view.panel),
            selected: view
                .selected
                .iter()
                .map(|p| p.as_os_str().as_bytes().to_vec())
                .collect(),
            offset: [offset.x.into(), offset.y.into()],
            chat: view
                .folder
                .as_ref()
                .filter(|_| view.chat.tab == chat::PanelTab::Chat && !view.chat.id.is_empty())
                .map(|f| {
                    (
                        f.id.clone(),
                        view.chat_for_folder
                            .get(&f.id)
                            .cloned()
                            .unwrap_or_else(|| view.chat.id.clone()),
                    )
                }),
            query: view
                .search
                .open
                .then(|| view.search.input.read(cx).value().to_string()),
            search_scope: view.search.scope,
            history: view.chat.tab == chat::PanelTab::History || view.chat.return_to_history,
        });
        Self {
            view: saved_view,
            location: view.path.as_os_str().as_bytes().to_vec(),
            recents: view.special == Some(SpecialPlace::Recents),
            trash: view.is_trash().then(|| view.trash.saved.clone()),
            back: history(&view.direction),
            forward: history(&view.forward),
        }
    }
}
struct Tab {
    id: u64,
    saved: SavedTab,
    view: Option<Entity<FileManager>>,
    _events: Option<Subscription>,
    paint: gpui::PaintCapture,
    entry: TabEntry,
}
impl Tab {
    fn from(saved: SavedTab) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            saved,
            view: None,
            _events: None,
            paint: Default::default(),
            entry: TabEntry::default(),
        }
    }
    fn path(&self, cx: &App) -> PathBuf {
        self.view
            .as_ref()
            .map_or_else(|| self.saved.path(), |v| v.read(cx).path.clone())
    }
}
struct TabLabel {
    name: gpui::SharedString,
    tooltip: Option<gpui::SharedString>,
}

pub struct FileTabs {
    pub(super) dialogs: Entity<crate::dialog::DialogLayer>,
    jobs: Entity<crate::file_jobs::FileJobs>,
    tab_menu: crate::file_menu_popup::FileMenuPopup,
    strip_focus: FocusHandle,
    strip_scroll: ScrollHandle,
    tab_chrome: Rc<RefCell<crate::motion::TabChrome>>,
    closing_tabs: Vec<ClosingTab>,
    revealed_tab: Option<u64>,
    tabs: Vec<Tab>,
    labels: Vec<TabLabel>,
    drop_mark: Option<(u64, DropSide)>,
    active: usize,
    show_bar: bool,
    hidden: bool,
    chats_filter: crate::sidebar_chats::Filter,
    session: Option<PathBuf>,
    mark_ready: bool,
    state: PathBuf,
    active_connected_folder: Rc<RefCell<Option<String>>>,
}
impl FileTabs {
    fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    pub fn new(
        target: OpenTarget,
        state: PathBuf,
        file: PathBuf,
        explicit: bool,
        mark_ready: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let OpenTarget {
            folder: path,
            selected,
        } = target;
        let session = Some(file);
        let saved = session
            .as_ref()
            .and_then(|p| {
                crate::preferences::read::<SavedTabs>(p)
                    .map_err(|e| eprintln!("Could not restore folder tabs: {e}"))
                    .ok()
                    .flatten()
            })
            .filter(|s| s.version == 1)
            .unwrap_or_default();
        let mut tabs: Vec<_> = saved
            .tabs
            .into_iter()
            .take(TAB_LIMIT)
            .filter(|t| t.path().is_absolute())
            .map(Tab::from)
            .collect();
        if tabs.is_empty() {
            tabs.push(Tab::from(SavedTab::at(&path)))
        }
        let active = saved.active.min(tabs.len() - 1);
        if explicit && (tabs[active].saved.special().is_some() || tabs[active].saved.path() != path)
        {
            tabs[active] = Tab::from(SavedTab::at(&path));
        }
        let hidden = preferences::read(&hidden_files_path(&state))
            .ok()
            .flatten()
            .or_else(|| {
                amplefile_core::identity::RELEASED_LINUX
                    .then(|| {
                        crate::appearance::legacy::value(&state, "hidden-files")
                            .ok()
                            .flatten()
                    })
                    .flatten()
                    .and_then(|value| value.as_bool())
            })
            .unwrap_or(false);
        let mut view = Self {
            dialogs: cx.new(|_| crate::dialog::DialogLayer::default()),
            jobs: cx.new(|_| crate::file_jobs::FileJobs::new(state.clone())),
            tab_menu: Default::default(),
            strip_focus: cx.focus_handle().tab_stop(true),
            strip_scroll: ScrollHandle::new(),
            tab_chrome: Rc::default(),
            closing_tabs: Vec::new(),
            revealed_tab: None,
            tabs,
            labels: Vec::new(),
            drop_mark: None,
            active,
            show_bar: saved.show_bar,
            chats_filter: saved.chats_filter,
            hidden,
            mark_ready,
            session,
            state,
            active_connected_folder: Rc::new(RefCell::new(saved.active_connected_folder)),
        };
        view.activate_with_selection(active, selected, window, cx);
        view
    }
    fn tabs_changed(&mut self, cx: &App) {
        let paths: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| {
                let special = tab
                    .view
                    .as_ref()
                    .map_or_else(|| tab.saved.special(), |view| view.read(cx).special);
                special.is_none().then(|| tab.path(cx))
            })
            .collect();
        let names: Vec<_> = self
            .tabs
            .iter()
            .zip(&paths)
            .map(|(tab, path)| {
                tab.view.as_ref().map_or_else(
                    || {
                        tab.saved.special().map_or_else(
                            || {
                                path.as_ref()
                                    .map_or_else(String::new, |path| places::folder_name(path))
                            },
                            |place| place.name().into(),
                        )
                    },
                    |view| view.read(cx).place_name(),
                )
            })
            .collect();
        self.labels = names
            .iter()
            .zip(&paths)
            .enumerate()
            .map(|(index, (_, path))| TabLabel {
                name: labels::tab_label(index, &names, &paths).into(),
                tooltip: path.as_ref().map(|path| path.display().to_string().into()),
            })
            .collect();
        self.save(cx);
    }

    pub fn save(&self, cx: &App) {
        if let Some(tab) = self.tabs.get(self.active).and_then(|tab| tab.view.as_ref()) {
            tab.read(cx).flush_chat_draft(cx);
        }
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
    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_with_selection(index, None, window, cx);
    }

    fn activate_with_selection(
        &mut self,
        index: usize,
        selected: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index >= self.tabs.len() {
            return;
        }
        self.tab_menu = Default::default();
        let first = self.mark_ready && self.tabs.iter().all(|tab| tab.view.is_none());

        for (i, tab) in self.tabs.iter().enumerate() {
            if let Some(manager) = &tab.view {
                manager.update(cx, |m, cx| {
                    if m.front_tab != (i == index) {
                        m.front_tab = i == index;
                        m.chat_window_activation(window);
                        if !m.front_tab {
                            m.finish_rectangle(cx);
                            m.search.cancel_worker_search();
                            m.cancel_size_walk();
                            m.background_menu = Default::default();
                            m.item_menu = Default::default();
                            m.extras.suggestion_read = None;
                        } else if m.panel && m.chat.tab == chat::PanelTab::Info {
                            m.refresh_item_info(cx);
                        }
                        m.watch_folder(true, window, cx);
                        if m.front_tab {
                            m.set_sidebar_chats_filter(self.chats_filter, cx);
                            if m.hidden != self.hidden {
                                m.hidden = self.hidden;
                                m.load(window, cx);
                            } else if m.is_trash() {
                                m.read_trash(window, cx);
                            }
                        }
                    }
                });
            }
        }
        self.active = index;
        let tab = &mut self.tabs[index];
        if tab.view.is_none() {
            let saved = &tab.saved;
            let paths = |saved: &[SavedPlace]| saved.iter().filter_map(SavedPlace::read).collect();
            let view = cx.new(|cx| {
                let mut manager = FileManager::new(saved.path(), self.state.clone(), window, cx);
                manager.active_connected_folder = self.active_connected_folder.clone();
                manager.hidden = self.hidden;
                manager.extras.sidebar_chats.filter = self.chats_filter;
                manager.edits.jobs = Some(self.jobs.clone());
                if first {
                    manager.boot_loading = saved.special().is_none();
                    manager.ready_marker =
                        env::var_os("AMPLEFILE_BENCHMARK_READY_FILE").map(PathBuf::from);
                }
                if let Some(place) = saved.special() {
                    manager.show_location(Location::Special(place), window, cx);
                    if let Some(trash) = &saved.trash {
                        manager.trash.saved = trash.clone();
                    }
                } else {
                    manager.reveal_on_load = selected;
                    manager.load(window, cx);
                }
                manager.restoring = Some(saved.view.clone());
                manager.direction = paths(&saved.back);
                manager.forward = paths(&saved.forward);
                manager
            });
            tab._events = Some(
                cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
                    TabEvent::DriveEjected {
                        mounts,
                        fallback,
                        name,
                    } => {
                        this.drive_ejected(mounts, fallback, name, window, cx);
                    }
                    TabEvent::Navigated => {
                        this.tabs_changed(cx);
                        cx.notify()
                    }
                    TabEvent::MeasuredSizeChanged => {
                        view.update(cx, |manager, cx| manager.load(window, cx));
                    }
                    TabEvent::HiddenFiles(hidden) => {
                        this.hidden = *hidden;
                        if let Err(error) =
                            preferences::write(&hidden_files_path(&this.state), hidden)
                        {
                            eprintln!("Could not save Show Hidden Files: {error}");
                        }
                        cx.notify();
                    }
                    TabEvent::ChatsFilter(filter) => {
                        this.chats_filter = *filter;
                        this.save(cx);
                    }
                    TabEvent::Open(path) => this.open(path.clone(), window, cx),
                    TabEvent::OpenSpecial(place) => this.open_special(*place, window, cx),
                    TabEvent::OpenLocation(location, behind) => {
                        this.open_location(location.clone(), *behind, window, cx)
                    }
                }),
            );
            tab.view = Some(view);
        }
        let Some(view) = &tab.view else {
            eprintln!("Could not activate folder tab {index}");
            return;
        };
        let view = view.read(cx);
        view.remember_connected_folder();
        #[cfg(target_os = "linux")]
        if view.special.is_none()
            && let Some(folder) = &view.folder
        {
            crate::application_menu::record_recent(folder, cx);
        }
        window.set_window_title(view.window_title());
        view.focus.focus(window);
        self.tabs_changed(cx);
        cx.notify();
    }
    pub fn folder_removed(
        &mut self,
        removed: &ConnectedFolder,
        remaining: &[ConnectedFolder],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fallback = remaining
            .first()
            .map(|f| f.root.clone())
            .or_else(|| env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| "/".into());
        // A surviving nested registration owns its own tabs and history.
        let belongs = |path: &Path| {
            path.starts_with(&removed.root)
                && !remaining
                    .iter()
                    .any(|f| f.root.starts_with(&removed.root) && path.starts_with(&f.root))
        };
        let keep = |place: &Location| !matches!(place, Location::Folder(p) if belongs(p));
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if i != self.active
                && let Some(view) = tab.view.as_ref().map(|view| view.read(cx))
                && view.special.is_none()
                && belongs(&view.path)
            {
                let saved = SavedTab::from_view(view, cx);
                *tab = Tab::from(saved);
            }
            if let Some(manager) = &tab.view {
                manager.update(cx, |m, cx| {
                    m.direction.retain(&keep);
                    m.forward.retain(&keep);
                    m.replace_folders(remaining.to_vec(), cx);
                    m.chat_for_folder.remove(&removed.id);
                    m.drafts.retain(|(id, _), _| id != &removed.id);
                    m.read_sidebar_chats(true, cx);
                    if m.special.is_none() && belongs(&m.path) {
                        m.restoring = None;
                        m.show_location(Location::Folder(fallback.clone()), window, cx);
                    } else if m.loading {
                        m.load(window, cx);
                    }
                    cx.notify();
                });
            } else {
                let saved = &mut tab.saved;
                saved.back.retain(|p| p.read().is_some_and(|p| keep(&p)));
                saved.forward.retain(|p| p.read().is_some_and(|p| keep(&p)));
                if saved.special().is_none() && belongs(&saved.path()) {
                    saved.location = fallback.as_os_str().as_bytes().to_vec();
                    saved.view = SavedView {
                        panel: saved.view.panel,
                        ..Default::default()
                    };
                }
            }
        }
        self.tabs_changed(cx);
        cx.notify();
    }

    pub fn registrations_changed(
        &mut self,
        folders: &[ConnectedFolder],
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        for manager in self.tabs.iter().filter_map(|tab| tab.view.as_ref()) {
            manager.update(cx, |view, cx| {
                let active = folders
                    .iter()
                    .filter(|f| view.path.starts_with(&f.root))
                    .max_by_key(|f| f.root.components().count());
                view.replace_folders(folders.to_vec(), cx);
                if view.special.is_none()
                    && active.map(|f| &f.id) != view.folder.as_ref().map(|f| &f.id)
                {
                    view.load(w, cx);
                } else {
                    view.read_sidebar_chats(true, cx);
                }
                cx.notify();
            });
        }
    }

    pub(super) fn sidebar_folder_removed(
        &mut self,
        removed: &Path,
        folders: &[ConnectedFolder],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let belongs = |path: &Path| {
            path.starts_with(removed)
                && !folders.iter().any(|folder| {
                    folder.root.starts_with(removed) && path.starts_with(&folder.root)
                })
        };
        let fallback = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| !belongs(path))
            .unwrap_or_else(|| PathBuf::from("/"));
        let keep =
            |location: &Location| !matches!(location, Location::Folder(path) if belongs(path));
        for tab in &mut self.tabs {
            if let Some(manager) = &tab.view {
                manager.update(cx, |view, cx| {
                    view.direction.retain(&keep);
                    view.forward.retain(&keep);
                    if !keep(&view.location()) {
                        view.restoring = None;
                        view.show_location(Location::Folder(fallback.clone()), window, cx);
                    }
                });
            } else {
                let saved = &mut tab.saved;
                saved
                    .back
                    .retain(|place| place.read().is_some_and(|p| keep(&p)));
                saved
                    .forward
                    .retain(|place| place.read().is_some_and(|p| keep(&p)));
                if saved.special().is_none() && belongs(&saved.path()) {
                    saved.location = fallback.as_os_str().as_bytes().to_vec();
                    saved.view.selected.clear();
                    saved.view.offset = [0., 0.];
                    saved.view.query = None;
                }
            }
        }
        self.tabs_changed(cx);
        cx.notify();
    }

    pub fn refresh_panel(&mut self, cx: &mut Context<Self>) {
        if let Some(manager) = &self.tabs[self.active].view {
            manager.update(cx, |manager, cx| {
                manager.read_sidebar_chats(true, cx);
                manager.read_saved_model(true, cx);
            });
        }
    }
    pub fn replay_tour(&self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = self.tabs[self.active].view.as_ref() {
            v.update(cx, |v, cx| v.begin_tour(w, cx));
        }
    }
    pub(super) fn front_view(&self) -> Option<Entity<FileManager>> {
        self.tabs.get(self.active)?.view.clone()
    }

    pub(super) fn front_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.tabs[self.active]
            .view
            .as_ref()
            .map(|view| view.focus_handle(cx))
    }
    pub fn front_folder(&self, cx: &App) -> Option<ConnectedFolder> {
        self.tabs[self.active]
            .view
            .as_ref()
            .and_then(|v| v.read(cx).folder.clone())
    }
    pub fn handed_target(
        &mut self,
        folder: PathBuf,
        selected: Option<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = &self.tabs[self.active].view {
            view.update(cx, |v, cx| {
                v.reveal_on_load = selected;
                if v.path == folder && v.special.is_none() {
                    v.load(w, cx)
                } else {
                    v.go(folder, w, cx)
                }
            });
        }
    }
    fn open_special(&mut self, place: SpecialPlace, window: &mut Window, cx: &mut Context<Self>) {
        self.open_location(Location::Special(place), false, window, cx);
    }
    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_location(Location::Folder(path), false, window, cx);
    }
    fn open_location(
        &mut self,
        location: Location,
        behind: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.len() >= TAB_LIMIT {
            if let Some(view) = self.front_view() {
                view.update(cx, |view, cx| {
                    view.show_operation_notice(OperationNotice::Notice(
                        "This window has as many tabs as it can hold. Close one to open another.".into(),
                    ), None, cx);
                });
            }
            return;
        }
        let saved = match location {
            Location::Folder(path) => SavedTab::at(&path),
            Location::Special(place) => {
                let mut saved = SavedTab::at(&self.tabs[self.active].path(cx));
                match place {
                    SpecialPlace::Recents => saved.recents = true,
                    SpecialPlace::Trash => saved.trash = Some(Default::default()),
                }
                saved
            }
        };
        let index = self.active + 1;
        self.tabs.insert(index, Tab::from(saved));
        if behind {
            self.tabs_changed(cx);
            cx.notify();
        } else {
            self.activate(index, w, cx);
        }
    }
    fn close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() == 1 {
            self.save(cx);
            window.remove_window();
            return;
        }
        if let Some(tab) = self.tabs.get(index).and_then(|tab| tab.view.as_ref()) {
            tab.read(cx).flush_chat_draft(cx);
        }
        let removed = self.tabs.remove(index);
        if (self.show_bar || self.tabs.len() > 1) && !crate::appearance::reduce_motion() {
            let before = self.tabs.get(index).map(|tab| tab.id);
            let position = self
                .closing_tabs
                .iter()
                .position(|exit| exit.before == before);
            for exit in &mut self.closing_tabs {
                if exit.before == Some(removed.id) {
                    exit.before = before;
                }
            }
            if let Some(paint) = removed.paint.snapshot(window) {
                let exit = ClosingTab::new(before, paint);
                if let Some(position) = position {
                    self.closing_tabs.insert(position, exit);
                } else {
                    self.closing_tabs.push(exit);
                }
            }
        }
        let next = if index < self.active {
            self.active - 1
        } else {
            self.active.min(self.tabs.len() - 1)
        };
        self.activate(next, window, cx)
    }

    fn drive_ejected(
        &mut self,
        mounts: &[PathBuf],
        fallback: &Path,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gone = |path: &Path| mounts.iter().any(|mount| path.starts_with(mount));
        let keep = |location: &Location| !matches!(location, Location::Folder(path) if gone(path));
        for tab in &mut self.tabs {
            if let Some(manager) = &tab.view {
                manager.update(cx, |view, cx| {
                    if view.special.is_none() && gone(&view.path) {
                        view.direction.clear();
                        view.forward.clear();
                        view.show_location(Location::Folder(fallback.to_owned()), w, cx);
                    } else {
                        view.direction.retain(keep);
                        view.forward.retain(keep);
                    }
                });
            } else if tab.saved.special().is_none() && gone(&tab.saved.path()) {
                tab.saved = SavedTab::at(fallback);
            } else {
                let keep_saved = |saved: &SavedPlace| saved.read().as_ref().is_some_and(keep);
                tab.saved.back.retain(keep_saved);
                tab.saved.forward.retain(keep_saved);
            }
        }
        if let Some(view) = self.front_view() {
            view.update(cx, |view, cx| {
                view.show_operation_notice(
                    OperationNotice::Success(format!(
                        "“{name}” was ejected. You can disconnect it now."
                    )),
                    None,
                    cx,
                )
            });
        }
        self.tabs_changed(cx);
        cx.notify();
    }

    fn move_tab(&mut self, dragged: u64, target: u64, side: DropSide, cx: &mut Context<Self>) {
        let (Some(from), Some(over)) = (self.index_of(dragged), self.index_of(target)) else {
            return;
        };
        let Some(to) = drop_index(from, over, side) else {
            return;
        };
        if from == to {
            return;
        }
        let active = self.tabs[self.active].id;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.revealed_tab = None;
        if let Some(index) = self.index_of(active) {
            self.active = index;
        }
        self.tabs_changed(cx);
        cx.notify();
    }

    fn strip_keys(&mut self, event: &gpui::KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let Some(next) = tab_key_target(&event.keystroke.key, self.active, self.tabs.len()) else {
            return;
        };
        if next != self.active {
            self.activate(next, w, cx);
            self.strip_focus.focus(w);
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn transfer_to_tab(
        &self,
        tab_id: u64,
        paths: Vec<PathBuf>,
        cut: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.index_of(tab_id).and_then(|index| self.tabs.get(index)) else {
            return;
        };
        let special = tab
            .view
            .as_ref()
            .map_or_else(|| tab.saved.special(), |view| view.read(cx).special);
        if special.is_none()
            && let Some(view) = self.front_view()
        {
            let destination = tab.path(cx);
            view.update(cx, |view, cx| {
                view.review_transfer(paths, destination, cut, w, cx)
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DropSide {
    Before,
    After,
}

fn drop_index(from: usize, over: usize, side: DropSide) -> Option<usize> {
    if from == over {
        return None;
    }
    Some(over - usize::from(from < over) + usize::from(side == DropSide::After))
}

fn tab_key_target(key: &str, active: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match key {
        "left" => Some(active.saturating_sub(1)),
        "right" => Some((active + 1).min(last)),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    }
}

#[derive(Clone)]
struct DraggedTab {
    id: u64,
    strip: gpui::EntityId,
    title: gpui::SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .px_2()
            .py_1()
            .bg(rgb(Color::Button))
            .text_color(rgb(Color::Text))
            .text_size(px(12.))
            .child(self.title.clone())
    }
}

fn hidden_files_path(state: &Path) -> PathBuf {
    state.join("native-window/show-hidden-files.json")
}
impl Render for FileTabs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &crate::agent::ToggleAgent, w, cx| {
                crate::agent::toggle_from(this.state.clone(), w, cx);
            }))
            .on_action(cx.listener(|this, _: &NewTab, w, cx| {
                if this.dialogs.read(cx).is_active() {
                    return;
                }
                if let Some(place) = this.tabs[this.active]
                    .view
                    .as_ref()
                    .and_then(|v| v.read(cx).special)
                {
                    this.open_special(place, w, cx)
                } else {
                    this.open(this.tabs[this.active].path(cx), w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &CloseTab, w, cx| {
                if !this.dialogs.read(cx).is_active() {
                    this.close(this.active, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextTab, w, cx| {
                if !this.dialogs.read(cx).is_active() {
                    this.activate((this.active + 1) % this.tabs.len(), w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PriorTab, w, cx| {
                if !this.dialogs.read(cx).is_active() {
                    this.activate((this.active + this.tabs.len() - 1) % this.tabs.len(), w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleTabBar, _, cx| {
                if !this.dialogs.read(cx).is_active() {
                    this.show_bar = !this.show_bar;
                    this.save(cx);
                    cx.notify();
                }
            }));
        #[cfg(target_os = "linux")]
        {
            use gpui::Styled;
            let badge = div()
                .w(px(20.))
                .h(px(14.))
                .ml(px(4.))
                .mr(px(6.))
                .rounded(px(3.))
                .bg(rgb(Color::BrandManila))
                .flex()
                .justify_end()
                .items_end()
                .pr(px(2.))
                .pb(px(2.))
                .child(
                    div()
                        .size(px(5.))
                        .rounded_full()
                        .bg(rgb(Color::BrandSignal)),
                );
            body = crate::application_menu::window_actions(body);
            if let Some(view) = self.front_view() {
                let menus = crate::application_menu::bar(&view, self.show_bar, cx);
                body = body.child(crate::window_titlebar::titlebar(
                    window,
                    cx,
                    badge,
                    menus.into_any_element(),
                ));
            }
        }
        let dragging = cx.has_active_drag();
        if !dragging {
            self.drop_mark = None;
        }
        if self.show_bar || self.tabs.len() > 1 {
            let now = std::time::Instant::now();
            let reduced = crate::appearance::reduce_motion();
            let (tab_hover, control_hover) = tab_hover_colors();
            self.closing_tabs
                .retain(|exit| !reduced && exit.active(now));
            if !self.closing_tabs.is_empty() {
                window.request_animation_frame();
            }
            let mut strip = div()
                .id("folder-tab-strip")
                .flex()
                .items_center()
                .gap(px(TAB_GAP))
                .min_w_0()
                .overflow_x_scroll()
                .track_scroll(&self.strip_scroll)
                .track_focus(&self.strip_focus)
                .on_key_down(cx.listener(Self::strip_keys))
                .px(px(3.))
                .h(px(38.))
                .text_size(px(12.))
                .text_color(rgb(Color::Text));
            use crate::semantics::Description;
            use accesskit::Role;
            let owner = cx.entity_id();
            let mut item_index = 0;
            let mut active_item = 0;
            let mut tab_slots = Vec::with_capacity(self.tabs.len());
            // An auto-sized scrolling flexbox can shrink the remaining tabs
            // during collapse and overshoot the Add tool's final position.
            let mut preferred_width = 6. - TAB_GAP
                + self
                    .closing_tabs
                    .iter()
                    .map(|exit| exit.width_with_gap(now))
                    .sum::<f32>();
            for (i, (tab, label)) in self.tabs.iter_mut().zip(&self.labels).enumerate() {
                let tab_id = tab.id;
                let entry = &mut tab.entry;
                for exit in self
                    .closing_tabs
                    .iter()
                    .filter(|exit| exit.before == Some(tab_id))
                {
                    strip = strip.child(exit.element(now, true));
                    item_index += 1;
                }
                let name = label.name.clone();
                let tooltip = label.tooltip.clone();
                let selected = i == self.active;
                if selected {
                    active_item = item_index;
                }
                tab_slots.push((tab_id, item_index));
                item_index += 1;
                let minimum = if selected { 132. } else { 38. };
                let compact = self.tab_chrome.borrow().compact(tab_id);
                let hover_group = gpui::SharedString::from(format!("folder-tab-{tab_id}"));
                let drag_source = cx.weak_entity();
                let marker = self
                    .drop_mark
                    .filter(|(id, _)| *id == tab_id)
                    .map(|(_, side)| side);
                let close = (!compact).then(|| {
                    Description::new(("close-tab-control", tab_id), Role::Button, "Close Tab")
                        .press(
                            div()
                                .id(("close-tab", tab_id))
                                .flex()
                                .justify_center()
                                .items_center()
                                .size(px(18.))
                                .mr(px(5.))
                                .flex_none()
                                .rounded_full()
                                .opacity(if selected { 1. } else { 0. })
                                .group_hover(hover_group.clone(), |s| s.opacity(1.))
                                .in_focus(|s| s.opacity(1.))
                                .child(
                                    div()
                                        .id(("close-tab-ink", tab_id))
                                        .size_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .text_color(rgb(Color::TextMuted))
                                        .hover(|s| s.bg(control_hover).text_color(rgb(Color::Text)))
                                        .transition_feedback(110, None)
                                        .child(control_glyph("close", 10., 0.)),
                                ),
                            cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                if let Some(index) = this.index_of(tab_id) {
                                    this.close(index, w, cx);
                                }
                            }),
                        )
                });
                let tab = div()
                    .id(("folder-tab", tab_id))
                    .group(hover_group)
                    .relative()
                    .flex()
                    .items_center()
                    .flex_initial()
                    .flex_basis(px(TAB_WIDTH))
                    .w(px(TAB_WIDTH))
                    .min_w(px(minimum))
                    .max_w(px(TAB_WIDTH))
                    .h(px(TAB_HEIGHT))
                    .rounded(px(7.))
                    .when(!reduced, |tab_view| {
                        tab_view.capture_paint(tab.paint.clone())
                    })
                    .when_some(tooltip.clone(), |tab, text| {
                        tab.tooltip(move |w, cx| Tooltip::new(text.clone()).build(w, cx))
                    })
                    .on_drag(
                        DraggedTab {
                            id: tab_id,
                            strip: owner,
                            title: name.clone(),
                        },
                        move |tab, _, _, cx| {
                            let _ = drag_source.update(cx, |tabs, _| tabs.drop_mark = None);
                            cx.new(|_| tab.clone())
                        },
                    )
                    .when(dragging, |tab| {
                        tab.on_drag_move::<DraggedTab>(cx.listener(
                            move |tabs, event: &gpui::DragMoveEvent<DraggedTab>, _, cx| {
                                let drag = event.drag(cx);
                                let at = event.event.position;
                                let next = if drag.strip == owner
                                    && event.bounds.contains(&at)
                                    && tabs.strip_scroll.bounds().contains(&at)
                                {
                                    (drag.id != tab_id).then_some((
                                        tab_id,
                                        if at.x < event.bounds.center().x {
                                            DropSide::Before
                                        } else {
                                            DropSide::After
                                        },
                                    ))
                                } else if tabs.drop_mark.is_some_and(|(id, _)| id == tab_id) {
                                    None
                                } else {
                                    return;
                                };
                                if tabs.drop_mark != next {
                                    tabs.drop_mark = next;
                                    cx.notify();
                                }
                            },
                        ))
                    })
                    .on_drop(cx.listener(move |tabs, drag: &DraggedTab, _, cx| {
                        if drag.strip == owner {
                            let side = tabs
                                .drop_mark
                                .take()
                                .filter(|(id, _)| *id == tab_id)
                                .map_or(DropSide::Before, |(_, side)| side);
                            tabs.move_tab(drag.id, tab_id, side, cx);
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }))
                    .when(!selected, |tab| tab.hover(|s| s.bg(tab_hover)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pl(px(9.))
                            .pr(px(if compact { 9. } else { 4. }))
                            .truncate()
                            .child(name.clone()),
                    )
                    .children(close)
                    .when_some(marker, |tab, side| {
                        let line = div()
                            .absolute()
                            .top(px(3.))
                            .bottom(px(3.))
                            .w(px(2.))
                            .rounded_full()
                            .bg(rgb(Color::ActiveSelection));
                        tab.child(match side {
                            DropSide::Before => line.left_0(),
                            DropSide::After => line.right_0(),
                        })
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Middle,
                        cx.listener(move |tabs, _, w, cx| {
                            cx.stop_propagation();
                            if let Some(index) = tabs.index_of(tab_id) {
                                tabs.close(index, w, cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |tabs, event: &gpui::MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            tabs.open_tab_menu(tab_id, event.position, w, cx);
                        }),
                    );
                let tab = tab
                    .on_drop(
                        cx.listener(move |tabs, drag: &crate::transfers::Dragged, w, cx| {
                            cx.stop_propagation();
                            tabs.transfer_to_tab(tab_id, drag.paths(), true, w, cx);
                        }),
                    )
                    .on_drop(
                        cx.listener(move |tabs, paths: &gpui::ExternalPaths, w, cx| {
                            cx.stop_propagation();
                            tabs.transfer_to_tab(tab_id, paths.paths().to_vec(), false, w, cx);
                        }),
                    );
                let tab = Description::new(("folder-tab-control", tab_id), Role::Tab, name)
                    .properties(|node| {
                        node.set_selected(selected);
                        if let Some(path) = tooltip {
                            node.set_description(path.to_string());
                        }
                    })
                    .press(
                        tab,
                        cx.listener(move |this, _, w, cx| {
                            if let Some(index) = this.index_of(tab_id) {
                                this.activate(index, w, cx);
                            }
                        }),
                    );
                let (tab, width) = entry.apply(tab, minimum, window);
                preferred_width += width + TAB_GAP;
                strip = strip.child(tab);
            }
            for exit in self
                .closing_tabs
                .iter()
                .filter(|exit| exit.before.is_none())
            {
                strip = strip.child(exit.element(now, false));
            }
            strip = strip.w(px(preferred_width));
            let add = Description::new("add-tab-control", Role::Button, "New Tab").press(
                div()
                    .id("add-tab")
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .flex_none()
                    .text_color(rgb(Color::TextMuted))
                    .hover(|s| s.bg(control_hover).text_color(rgb(Color::Text)))
                    .map(|mut tool| {
                        let mut transition = crate::controls::transition(110, Some(0.94));
                        if let Some(press) = transition.press.as_mut() {
                            // The themed button selector in styles.css
                            // overrides the scale transition, but not :active.
                            press.down = std::time::Duration::ZERO;
                            press.up = std::time::Duration::ZERO;
                        }
                        tool.interactivity().set_style_transition(transition);
                        tool
                    })
                    .child(control_glyph("plus", 16., 0.)),
                cx.listener(|this, _, w, cx| {
                    if let Some(place) = this.tabs[this.active]
                        .view
                        .as_ref()
                        .and_then(|v| v.read(cx).special)
                    {
                        this.open_special(place, w, cx);
                    } else {
                        this.open(this.tabs[this.active].path(cx), w, cx);
                    }
                }),
            );
            let chrome = self.tab_chrome.clone();
            let scroll = self.strip_scroll.clone();
            let selected = self.tabs[self.active].id;
            if self.revealed_tab != Some(selected) {
                self.strip_scroll.scroll_to_item(active_item);
                self.revealed_tab = Some(selected);
            }
            let frame = gpui::canvas(
                |_, _, _| (),
                move |viewport, (), window, _| {
                    let mut chrome = chrome.borrow_mut();
                    let compact = tab_slots.iter().filter_map(|&(id, slot)| {
                        let bounds = scroll.bounds_for_item(slot)?;
                        (bounds.size.width <= px(72.)).then_some(id)
                    });
                    if chrome.sync_compact(compact) {
                        window.request_animation_frame();
                    }
                    let Some(bounds) = scroll.bounds_for_item(active_item) else {
                        return;
                    };
                    let mut frame = chrome.sample(selected, bounds, window);
                    frame.origin += scroll.offset();
                    let frame = frame.intersect(&viewport.intersect(&scroll.bounds()));
                    if !frame.is_empty() {
                        window.paint_quad(gpui::quad(
                            frame,
                            px(7.),
                            rgb(Color::Button),
                            px(0.),
                            gpui::transparent_black(),
                            gpui::BorderStyle::Solid,
                        ));
                    }
                },
            )
            .absolute()
            .inset_0();
            body = body.child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(px(4.))
                    .pl(px(5.))
                    .pr(px(10.))
                    .bg(rgb(Color::Stripe))
                    .child(frame)
                    .child(
                        Description::new("folder-tabs", Role::TabList, "Folder Tabs")
                            .focused_with(self.strip_focus.clone())
                            .wrap(strip),
                    )
                    .child(add),
            );
        } else {
            *self.tab_chrome.borrow_mut() = Default::default();
            self.closing_tabs.clear();
            self.revealed_tab = None;
            for tab in &mut self.tabs {
                tab.entry = TabEntry::default();
            }
        }
        let body = body.child(div().flex_1().min_h_0().children(self.front_view()));
        crate::accessibility::file_window(
            div()
                .relative()
                .size_full()
                .child(body)
                .children(self.tab_menu.render())
                .child(self.dialogs.clone()),
        )
    }
}

impl FileManager {
    pub fn restore_tab(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(saved) = self.restoring.take() else {
            return;
        };
        self.selected = saved
            .selected
            .into_iter()
            .map(|b| PathBuf::from(std::ffi::OsString::from_vec(b)))
            .collect();
        self.reconcile_listing_selection();
        self.refresh_item_info(cx);
        if let Some(panel) = saved.panel {
            self.panel = panel;
        }
        self.chat.return_to_history = saved.history;
        if saved.offset.iter().all(|n| n.is_finite()) && saved.offset != [0., 0.] {
            self.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(gpui::point(px(saved.offset[0]), px(saved.offset[1])));
        }
        let saved_chat = saved.chat.filter(|(id, chat)| {
            self.chat_for_folder.insert(id.clone(), chat.clone());
            self.folder.as_ref().is_some_and(|f| f.id == *id)
        });
        if let Some((_, chat)) = saved_chat {
            if saved.history {
                self.chat.tab = chat::PanelTab::History;
            }
            self.restore_chat(chat, w, cx);
        } else if saved.history && self.folder.is_some() {
            self.show_history(cx);
        }
        self.search.scope = saved.search_scope;
        if let Some(q) = saved.query
            && self.special != Some(SpecialPlace::Recents)
        {
            self.search.open = true;
            self.search.input.update(cx, |s, cx| s.set_value(q, w, cx));
            self.search_files(false, cx);
        }
    }
}

#[cfg(test)]
mod strip_tests {
    use super::*;

    #[test]
    fn drop_halves_preserve_the_order_of_tabs_that_are_not_dragged() {
        use DropSide::*;
        for (from, over, side, expected) in [
            (0, 2, Before, ['B', 'A', 'C', 'D']),
            (0, 2, After, ['B', 'C', 'A', 'D']),
            (3, 1, Before, ['A', 'D', 'B', 'C']),
            (3, 1, After, ['A', 'B', 'D', 'C']),
            (1, 2, Before, ['A', 'B', 'C', 'D']),
            (2, 1, After, ['A', 'B', 'C', 'D']),
        ] {
            let mut tabs = vec!['A', 'B', 'C', 'D'];
            let tab = tabs.remove(from);
            tabs.insert(drop_index(from, over, side).unwrap(), tab);
            assert_eq!(tabs, expected);
        }
        assert_eq!(drop_index(1, 1, Before), None);
        assert_eq!(drop_index(1, 1, After), None);
    }

    #[test]
    fn keyboard_focus_moves_one_tab_or_to_the_requested_endpoint() {
        for (key, active, count, expected) in [
            ("left", 0, 4, Some(0)),
            ("left", 2, 4, Some(1)),
            ("right", 1, 4, Some(2)),
            ("right", 3, 4, Some(3)),
            ("home", 2, 4, Some(0)),
            ("end", 1, 4, Some(3)),
            ("right", 0, 1, Some(0)),
            ("right", 0, 0, None),
            ("tab", 0, 4, None),
        ] {
            assert_eq!(tab_key_target(key, active, count), expected);
        }
    }
}
