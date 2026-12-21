//! Folder tab lifecycle and activation. The strip and session each own their presentation and records.
mod chat_menu;
mod folder_drafts;
mod labels;
#[cfg(target_os = "macos")]
mod mounts;
mod session;
mod strip;
pub(crate) use session::SavedView;
use session::{SavedPlace, SavedTab, SavedTabs, hidden_files_path};
use strip::DropSide;
pub(crate) use strip::FolderTabStrip;
pub(super) mod release;
use super::*;
use crate::motion::{ClosingTab, TabEntry};
use amplefile_desktop::ui::tokens;
use amplefile_platform::OpenTarget;
use gpui::{EventEmitter, ScrollHandle, Subscription, div};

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

pub enum TabEvent {
    Navigated,
    FolderDraftChanged,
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
            .map_or_else(|| self.saved.path(), |v| v.read(cx).nav.path.clone())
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
    strip: Entity<FolderTabStrip>,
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
                crate::preferences::read_session::<SavedTabs>(p)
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
            // Finder can reopen a closed window at a different location.
            // Keep the tab's other folder drafts bound to their original paths.
            let mut target = SavedTab::at(&path);
            target.folder_drafts = std::mem::take(&mut tabs[active].saved.folder_drafts);
            tabs[active] = Tab::from(target);
        } else if explicit {
            // A folder or file handed to this window should be visible even
            // if the tab was last closed on unrelated search results.
            tabs[active].saved.view.query = None;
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
        let owner = cx.weak_entity();
        let mut view = Self {
            dialogs: cx.new(|_| crate::dialog::DialogLayer::default()),
            jobs: cx.new(|_| crate::file_jobs::FileJobs::new(state.clone())),
            tab_menu: Default::default(),
            strip: cx.new(|_| FolderTabStrip(owner)),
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
        #[cfg(target_os = "macos")]
        view.observe_mounts(window, cx);
        view.sync_view_menu(window, cx);
        view
    }
    fn sync_view_menu(&self, _window: &Window, _cx: &App) {
        #[cfg(target_os = "macos")]
        if _window.is_window_active() {
            crate::mac_menu::view_checks(self.hidden, self.show_bar, _cx);
        }
    }

    fn tabs_changed(&mut self, cx: &App) {
        let paths: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| {
                let special = tab
                    .view
                    .as_ref()
                    .map_or_else(|| tab.saved.special(), |view| view.read(cx).nav.special);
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
                    |view| view.read(cx).nav.place_name(),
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
                    m.set_front_tab(i == index, self.hidden, self.chats_filter, window, cx);
                });
            }
        }
        self.active = index;
        let tab = &mut self.tabs[index];
        if tab.view.is_none() {
            let folder_drafts = std::mem::take(&mut tab.saved.folder_drafts);
            let saved = &tab.saved;
            let paths = |saved: &[SavedPlace]| saved.iter().filter_map(SavedPlace::read).collect();
            let view = cx.new(|cx| {
                let mut manager = FileManager::new(saved.path(), self.state.clone(), window, cx);
                manager.chat.drafts.restore_folders(folder_drafts);
                #[cfg(target_os = "macos")]
                {
                    manager.nav.volume = saved.volume.clone();
                    manager.nav.restoring_volumes =
                        saved.pending_volumes(drives::mounts::Inventory::current(cx).is_some());
                }
                manager.nav.active_connected_folder = self.active_connected_folder.clone();
                manager.browser.hidden = self.hidden;
                manager.nav.tab_strip = Some(self.strip.clone());
                manager.sidebar.chats_list.filter = self.chats_filter;
                manager.browser.name_editor.jobs = Some(self.jobs.clone());
                if first {
                    if saved.special().is_none() {
                        manager.show_startup_placeholder(window, cx);
                    }
                    manager.chrome.ready_marker =
                        env::var_os("AMPLEFILE_BENCHMARK_READY_FILE").map(PathBuf::from);
                }
                if let Some(place) = saved.special() {
                    manager.show_location(Location::Special(place), window, cx);
                    if let Some(trash) = &saved.trash {
                        manager.browser.trash.saved = trash.clone();
                    }
                } else {
                    manager.nav.reveal_on_load = selected;
                    manager.load(window, cx);
                }
                manager.nav.restoring = Some(saved.view.clone());
                manager.nav.back = paths(&saved.back);
                manager.nav.forward = paths(&saved.forward);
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
                    TabEvent::FolderDraftChanged => this.save_session(cx),
                    TabEvent::MeasuredSizeChanged => {
                        view.update(cx, |manager, cx| manager.load(window, cx));
                    }
                    TabEvent::HiddenFiles(hidden) => {
                        this.hidden = *hidden;
                        this.sync_view_menu(window, cx);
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
        view.update(cx, |view, cx| {
            view.publish_window_title(window, cx);
            view.focus.focus(window);
            view.advance_tour_for_location(window, cx);
            view.refresh_folder_suggestions(cx);
        });
        let view = view.read(cx);
        view.remember_connected_folder();
        if view.nav.special.is_none()
            && let Some(folder) = &view.nav.folder
        {
            crate::recent_folders::record(folder, cx);
        }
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
                && view.nav.special.is_none()
                && belongs(&view.nav.path)
            {
                let saved = SavedTab::from_view(view, cx);
                *tab = Tab::from(saved);
            }
            if let Some(manager) = &tab.view {
                manager.update(cx, |m, cx| {
                    m.nav.back.retain(&keep);
                    m.nav.forward.retain(&keep);
                    m.replace_folders(remaining.to_vec(), cx);
                    m.read_sidebar_chats(true, cx);
                    if m.nav.special.is_none() && belongs(&m.nav.path) {
                        m.nav.restoring = None;
                        m.show_location(Location::Folder(fallback.clone()), window, cx);
                    } else if m.nav.loading {
                        m.load(window, cx);
                    }
                    // A navigation above may stash the previous composer.
                    m.chat.drafts.last_chat.remove(&removed.id);
                    m.chat.drafts.by_chat.retain(|(id, _), _| id != &removed.id);
                    m.chat
                        .drafts
                        .folder_ids
                        .retain(|(id, _), _| id != &removed.id);
                    cx.notify();
                });
            } else {
                let saved = &mut tab.saved;
                saved
                    .folder_drafts
                    .retain(|draft| !draft.belongs_to(&removed.id));
                saved.back.retain(|p| p.read().is_some_and(|p| keep(&p)));
                saved.forward.retain(|p| p.read().is_some_and(|p| keep(&p)));
                if saved.special().is_none() && belongs(&saved.path()) {
                    saved.redirect(&fallback, cx);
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
                    .filter(|f| view.nav.path.starts_with(&f.root))
                    .max_by_key(|f| f.root.components().count());
                let changed = view.replace_folders(folders.to_vec(), cx);
                if view.nav.special.is_none()
                    && active.map(|f| &f.id) != view.nav.folder.as_ref().map(|f| &f.id)
                {
                    view.load(w, cx);
                } else if changed {
                    view.refresh_worker_registry(w, cx);
                    view.read_sidebar_chats(true, cx);
                } else {
                    return;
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
                    view.nav.back.retain(&keep);
                    view.nav.forward.retain(&keep);
                    if !keep(&view.nav.location()) {
                        view.nav.restoring = None;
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
                    saved.redirect(&fallback, cx);
                }
            }
        }
        self.tabs_changed(cx);
        cx.notify();
    }

    pub fn refresh_panel(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        crate::mac_menu::view_checks(self.hidden, self.show_bar, cx);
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
            .and_then(|v| v.read(cx).nav.folder.clone())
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
                v.nav.reveal_on_load = selected;
                if v.nav.path == folder && v.nav.special.is_none() {
                    v.inspector.preview = None;
                    if let Some(restoring) = &mut v.nav.restoring {
                        restoring.query = None;
                    }
                    v.end_search(w, cx);
                    // A newly created file may not be in the previous listing.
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
        #[cfg(target_os = "macos")]
        let saved = saved.with_current_volume(cx);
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
                    view.nav.back.retain(keep);
                    view.nav.forward.retain(keep);
                    if view.nav.special.is_none() && gone(&view.nav.path) {
                        view.nav.restoring = None;
                        view.nav.reveal_on_load = None;
                        view.show_location(Location::Folder(fallback.to_owned()), w, cx);
                    }
                });
            } else {
                if gone(&tab.saved.path()) {
                    tab.saved.redirect(fallback, cx);
                }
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
}

impl Render for FileTabs {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                this.open_special(SpecialPlace::Recents, w, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, w, cx| {
                if !this.dialogs.read(cx).is_active() {
                    this.close(this.active, w, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &window_commands::CloseWindow, w, cx| {
                    if !this.dialogs.read(cx).is_active() {
                        this.save(cx);
                        w.remove_window();
                    }
                }),
            )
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
            .on_action(cx.listener(|this, _: &ToggleTabBar, window, cx| {
                if !this.dialogs.read(cx).is_active() {
                    this.show_bar = !this.show_bar;
                    this.sync_view_menu(window, cx);
                    this.save(cx);
                    cx.notify();
                }
            }));
        body = crate::window_commands::window_actions(body);
        #[cfg(target_os = "macos")]
        {
            body = crate::mac_menu::window_actions(body, self, cx);
        }
        #[cfg(target_os = "linux")]
        {
            if let Some(view) = self.front_view() {
                let menus = crate::application_menu::bar(&view, self.show_bar, cx);
                body = body.child(crate::window_titlebar::titlebar(
                    _window,
                    cx,
                    menus.into_any_element(),
                ));
            }
        }
        let body = body.child(div().flex_1().min_h_0().children(self.front_view()));
        let root = div()
            .relative()
            .size_full()
            .child(body)
            .children(self.tab_menu.render())
            .child(self.dialogs.clone());
        #[cfg(target_os = "linux")]
        let root = match crate::window_titlebar::resize_handles(_window) {
            Some(handles) => root.children(handles),
            None => root,
        };
        crate::accessibility::file_window(root)
    }
}
