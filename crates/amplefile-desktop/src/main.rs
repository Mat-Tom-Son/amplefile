mod accessibility;
mod agent;
mod appearance;
#[cfg(target_os = "linux")]
mod application_menu;
mod assets;
mod attachments;
mod background_menu;
mod chat;
mod chat_delivery;
mod chat_drafts;
mod chat_file_links;
mod chat_interruptions;
mod chat_lifecycle;
mod chat_mentions;
mod chat_pictures;
mod chat_prose;
mod chat_steps;
mod chat_updates;
mod chat_views;
mod chat_work;
mod child_chats;
mod commands;
mod connected_folder_icons;
mod controls;
mod customize;
mod desktop_preferences;
mod dialog;
mod drives;
mod file_actions;
mod file_clipboard;
mod file_delete_dialog;
mod file_icons;
mod file_jobs;
mod file_list;
mod file_menu;
mod file_menu_popup;
mod file_undo;
mod folder_actions;
mod folder_panel;
mod folder_prompt;
mod folder_setup;
mod folder_suggestions;
mod folder_watch;
mod history_comparison;
mod history_panel;
#[cfg(target_os = "linux")]
mod installed_updates;
mod instance;
mod interactions;
mod item_info;
mod item_menu;
#[cfg(target_os = "linux")]
mod linux_integration;
#[cfg(target_os = "linux")]
mod linux_picker;
mod menus;
mod models;
mod motion;
mod navigation;
#[cfg(target_os = "linux")]
mod open_with;
mod panel_search;
mod panes;
mod path_bar;
mod path_entry;
mod path_sheet;
mod person_questions;
mod places;
mod preferences;
mod preview;
mod recents;
#[cfg(target_os = "linux")]
mod released_cli;
mod search;
mod semantics;
mod settings;
mod shortcuts;
mod sidebar;
mod sidebar_chats;
mod smart_search;
#[cfg(target_os = "macos")]
mod status_item;
#[cfg(target_os = "linux")]
mod still_running_notice;
mod tabs;
mod toolbar;
mod tour;
mod transcript;
mod transfers;
mod trash;
mod version_history;
mod views;
mod window_book;
mod window_notices;
#[cfg(target_os = "linux")]
mod window_titlebar;

use amplefile_core::{ConnectedFolder, FileEntry, state_root};
use gpui::{
    App, Application, Bounds, Context, Entity, FocusHandle, Focusable, KeyBinding, ScrollStrategy,
    TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions, actions,
    prelude::*, size,
};
#[cfg(not(target_os = "linux"))]
use gpui::{Menu, MenuItem};
use gpui_component::Root;
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    env,
    path::{Path, PathBuf},
    rc::Rc,
};
use uuid::Uuid;

use chat::ChatPanel;
use places::{FolderSnapshot, Sort, ViewMode};
use recents::{Location, SpecialPlace};
use window_notices::OperationNotice;

actions!(
    file_manager,
    [
        NewWindow,
        OpenFolder,
        ConnectExistingFolder,
        GoToFolder,
        NewConnectedFolder,
        NewWorkerChat,
        StopWorker,
        GetInfo,
        ClearSelection,
        Refresh,
        Back,
        Forward,
        Up,
        Quit,
        NextRow,
        PreviousRow,
        ExtendDown,
        ExtendUp,
        FirstRow,
        LastRow,
        OpenSelection,
        SelectAll,
        ShowHidden,
        TogglePanel,
        ConnectFolder,
        FocusChat
    ]
);

struct FileManager {
    tour: tour::Guide,
    accessibility: accessibility::Accessibility,
    agent: bool,
    ready_marker: Option<PathBuf>,
    standard: Vec<(PathBuf, String, &'static str)>,
    sidebar_tree: sidebar::FolderTree,
    sidebar_activity: sidebar::FolderActivity,
    sidebar_motion: motion::FolderSidebarMotion,
    sidebar_updates: sidebar::UpdateCards,
    sidebar_chat_exit: motion::CollapsingPaint,
    sidebar_focus: HashMap<String, FocusHandle>,
    sidebar_location: Option<PathBuf>,
    state: PathBuf,
    window: gpui::AnyWindowHandle,
    path: PathBuf,
    active_connected_folder: Rc<RefCell<Option<String>>>,
    folder: Option<ConnectedFolder>,
    folder_title: String,
    extras: folder_panel::FolderPanel,
    folders: Vec<ConnectedFolder>,
    worker_registry: chat_mentions::WorkerRegistry,
    entries: file_list::Listing,
    entry_icons: file_icons::EntryIcons,
    selected: BTreeSet<PathBuf>,
    selection_rectangle: Option<file_list::SelectionRectangle>,
    background_menu: file_menu_popup::FileMenuPopup,
    item_menu: file_menu_popup::FileMenuPopup,
    reveal_on_load: Option<PathBuf>,
    cursor: Option<usize>,
    anchor: Option<usize>,
    last_entry_click: Option<PathBuf>,
    direction: Vec<Location>,
    forward: Vec<Location>,
    special: Option<SpecialPlace>,
    trash: trash::TrashState,
    restoring: Option<tabs::SavedView>,
    preview: Option<preview::Preview>,
    thumbs: preview::Thumbnails,
    pending_drives: BTreeSet<String>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    revision: u64,
    loading: bool,
    boot_loading: bool,
    boot_brand_started: Option<std::time::Instant>,
    folder_slide: Option<(motion::FolderSlide, Option<std::time::Instant>)>,
    file_drop_ended: Option<std::time::Instant>,
    file_dragging: bool,
    folder_unavailable: bool,
    error: Option<String>,
    operation_notice: Option<OperationNotice>,
    notices: window_notices::Notices,
    front_tab: bool,
    folder_tabs: Option<Entity<tabs::FolderTabStrip>>,
    file_watch: Option<folder_watch::FileWatch>,
    item_info: item_info::SelectedInfo,
    inspector_focus: [FocusHandle; 2],
    hidden: bool,
    type_select: file_list::TypeSelect,
    mode: ViewMode,
    sort: Sort,
    descending: bool,
    panes: panes::Panes,
    panel: bool,
    panel_motion: motion::PanelMotion,
    chat: ChatPanel,
    agent_state: agent::State,
    agent_history: Option<agent::History>,
    search: search::FileSearch,
    smart: smart_search::SmartSearch,
    edits: file_actions::NameEditor,
    folder_draft_ids: HashMap<PathBuf, String>,
    drafts: HashMap<(String, String), attachments::Draft>,
    chat_for_folder: HashMap<String, String>,
}

impl Focusable for FileManager {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FileManager {
    fn new(path: PathBuf, state: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::surface(path, state, false, window, cx)
    }
    fn surface(
        path: PathBuf,
        state: PathBuf,
        agent: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        cx.on_focus(&focus, window, |_, _, cx| cx.notify()).detach();
        cx.on_blur(&focus, window, |_, _, cx| cx.notify()).detach();
        let agent_history = agent.then(|| agent::History::new(window, cx));
        let mut view = Self {
            tour: tour::Guide::new(window, cx),
            accessibility: accessibility::Accessibility::new(window, cx),
            agent,
            ready_marker: None,
            standard: standard_folders(),
            sidebar_tree: Default::default(),
            sidebar_activity: Default::default(),
            sidebar_motion: Default::default(),
            sidebar_updates: Default::default(),
            sidebar_chat_exit: Default::default(),
            sidebar_focus: HashMap::new(),
            sidebar_location: None,
            panes: panes::Panes::new(&state, cx),
            extras: folder_panel::FolderPanel::new(&state),
            state,
            window: window.window_handle(),
            active_connected_folder: Default::default(),
            path,
            folder: None,
            folder_title: "AmpleFile".into(),
            folders: Vec::new(),
            worker_registry: Default::default(),
            entries: Default::default(),
            entry_icons: Default::default(),
            selected: BTreeSet::new(),
            selection_rectangle: None,
            background_menu: Default::default(),
            item_menu: Default::default(),
            reveal_on_load: None,
            cursor: None,
            anchor: None,
            last_entry_click: None,
            direction: Vec::new(),
            special: None,
            trash: Default::default(),
            restoring: None,
            preview: None,
            thumbs: Default::default(),
            pending_drives: Default::default(),
            forward: Vec::new(),
            scroll: Default::default(),
            focus,
            revision: 0,
            loading: true,
            folder_slide: None,
            file_drop_ended: None,
            file_dragging: false,
            boot_loading: false,
            boot_brand_started: None,
            folder_unavailable: false,
            error: None,
            operation_notice: None,
            notices: Default::default(),
            front_tab: !agent,
            folder_tabs: None,
            file_watch: None,
            item_info: Default::default(),
            inspector_focus: std::array::from_fn(|_| cx.focus_handle()),
            hidden: false,
            type_select: Default::default(),
            mode: ViewMode::List,
            sort: Sort::Name,
            descending: false,
            panel: true,
            panel_motion: Default::default(),
            chat: ChatPanel::new(window, cx),
            agent_state: Default::default(),
            agent_history,
            search: search::FileSearch::new(window, cx),
            smart: Default::default(),
            edits: file_actions::NameEditor::new(window, cx),
            folder_draft_ids: HashMap::new(),
            drafts: HashMap::new(),
            chat_for_folder: HashMap::new(),
        };
        folder_setup::observe(cx);
        customize::observe(window, cx);
        view.read_worker_setup(cx);
        trash::observe(window, cx);
        smart_search::observe(cx);
        if !agent {
            view.observe_sidebar(cx);
            drives::DriveInventory::observe(cx);
            let host_state = view.state.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Err(e) = amplefile_host::HostClient::launch(&host_state) {
                        eprintln!("Could not start the AmpleFile Engine: {e}");
                    }
                })
                .detach();
            view.observe_chat_sidebar(window, cx);
            cx.observe_window_activation(window, |view, w, cx| {
                view.chat_window_activation(w);
                if !w.is_window_active() {
                    view.finish_rectangle(cx);
                }
                if w.is_window_active() {
                    if view.front_tab && view.is_trash() {
                        view.read_trash(w, cx);
                    }
                    view.advance_tour_for_location(w, cx);
                    if view.tour.step == Some(tour::Step::Model) {
                        view.read_tour_apps(cx);
                    }
                    cx.notify();
                }
            })
            .detach();
        }
        if agent {
            view.accessibility.set_front_view("AmpleFile Agent", cx);
            cx.observe_window_activation(window, |view, w, cx| {
                if w.is_window_active() {
                    view.refresh_agent_history_day(cx);
                }
            })
            .detach();
            view.observe_agent_history_day(cx);
            view.load_agent(window, cx);
        }
        view
    }

    fn show_startup_placeholder(&mut self, window: &Window, cx: &Context<Self>) {
        self.boot_loading = true;
        if crate::appearance::reduce_motion() {
            return;
        }
        let view = cx.weak_entity();
        window.on_next_frame(move |_, cx| {
            let _ = view.update(cx, |view, cx| {
                if view.boot_loading {
                    view.boot_brand_started = Some(std::time::Instant::now());
                    cx.notify();
                }
            });
        });
    }

    fn replace_folders(&mut self, folders: Vec<ConnectedFolder>, cx: &mut Context<Self>) {
        let same_tree = self.folders.len() == folders.len()
            && self.folders.iter().zip(&folders).all(|(before, after)| {
                before.id == after.id && before.root == after.root && before.name == after.name
            });
        if !same_tree {
            self.entry_icons.set_membership(&folders);
            self.sidebar_tree = sidebar::FolderTree::new(&folders);
            self.sidebar_focus = self
                .sidebar_tree
                .parent_indices()
                .map(|index| {
                    let id = &folders[index].id;
                    let focus = self
                        .sidebar_focus
                        .remove(id)
                        .unwrap_or_else(|| cx.focus_handle());
                    (id.clone(), focus)
                })
                .collect();
        }
        self.folders = folders;
    }

    fn window_title(&self) -> &str {
        if self.special.is_some() {
            "AmpleFile"
        } else {
            &self.folder_title
        }
    }

    fn publish_window_title(&self, window: &mut Window, cx: &Context<Self>) {
        let title = self.window_title();
        window.set_window_title(title);
        self.accessibility.set_front_view(title, cx);
    }

    fn resolve_folder_title(&mut self, window: &mut Window, cx: &Context<Self>) {
        let title = self
            .folder
            .as_ref()
            .map_or("AmpleFile", |folder| folder.name.as_str());
        if self.folder_title != title {
            self.folder_title = title.to_owned();
            if self.front_tab && !self.agent {
                self.publish_window_title(window, cx);
            }
        }
    }

    fn load(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.background_menu = Default::default();
        self.item_menu = Default::default();
        self.watch_folder(false, window, cx);
        #[cfg(not(target_os = "linux"))]
        drives::DriveInventory::refresh(cx);
        if self.is_trash() {
            self.read_trash(window, cx);
            return;
        }
        if self.special.is_some() {
            self.read_recent(window, cx);
            return;
        }
        self.revision += 1;
        let ticket = self.revision;
        let (path, state, hidden) = (self.path.clone(), self.state.clone(), self.hidden);
        self.loading = true;
        self.error = None;
        let watching = self.file_watch.as_ref().map(|watch| watch.ready.clone());
        let measured_sizes = self.measured_folder_sizes();
        let read = cx.background_executor().spawn(async move {
            if let Some(watching) = watching {
                let _ = watching.recv().await;
            }
            let mut snapshot = FolderSnapshot::read(&path, &state, hidden)?;
            snapshot.view.sort.apply_with_sizes(
                &mut snapshot.entries,
                snapshot.view.descending,
                &measured_sizes,
            );
            let entries = file_list::Listing::folder(std::mem::take(&mut snapshot.entries));
            Ok::<_, std::io::Error>((snapshot, entries))
        });
        cx.spawn_in(window, async move |this, window| {
            let result = read.await;
            let _ = this.update_in(window, |this, window, cx| {
                if this.revision != ticket {
                    return;
                }
                this.loading = false;
                this.boot_loading = false;
                this.folder_unavailable = result.is_err();
                match result {
                    Ok((snapshot, entries)) => {
                        let previous = this.folder.as_ref().map(|f| &f.id);
                        if previous != snapshot.folder.as_ref().map(|f| &f.id) {
                            #[cfg(target_os = "linux")]
                            if this.front_tab
                                && let Some(folder) = &snapshot.folder
                            {
                                application_menu::record_recent(folder, cx);
                            }
                            this.stash_draft(cx);
                            this.chat.reset(window, cx);
                        }
                        this.extras.setup_offer = snapshot.setup_offer;
                        let old_label = this.place_name();
                        this.folder = snapshot.folder;
                        if this.place_name() != old_label {
                            cx.emit(tabs::TabEvent::Navigated);
                        }
                        this.remember_connected_folder();
                        this.resolve_folder_title(window, cx);
                        this.read_smart_search(cx);
                        this.replace_folders(snapshot.folders, cx);
                        this.reveal_sidebar_parents(cx);
                        this.refresh_worker_registry(window, cx);
                        this.read_sidebar_chats(false, cx);
                        this.read_templates(false, cx);
                        this.refresh_worker_receipt(false, cx);
                        let hint = this.composer_hint();
                        this.chat
                            .input
                            .update(cx, |s, cx| s.set_placeholder(hint, window, cx));
                        this.entry_icons.clear();
                        this.entries = entries;
                        this.mode = snapshot.view.mode;
                        this.sort = snapshot.view.sort;
                        this.descending = snapshot.view.descending;
                        this.chat.chats = snapshot.chats;
                        this.report_folder_warning(snapshot.warning, cx);
                        if this.restoring.is_some() {
                            this.restore_tab(window, cx);
                        } else {
                            this.reconcile_listing_selection();
                            this.refresh_item_info(cx);
                        }
                        if this.chat.return_to_history
                            && this.chat.tab == chat::PanelTab::Info
                            && this.folder.is_some()
                        {
                            this.show_history(cx);
                        }
                        if let Some(item) = this.reveal_on_load.take()
                            && let Some(index) = this.entries.index(&item)
                        {
                            this.select(index, false, false, window, cx);
                            this.tour.focus_after_reveal(window);
                            cx.emit(tabs::TabEvent::Navigated);
                        }
                        if let Some((f, id)) = this.extras.pending.take()
                            && this.folder.as_ref().is_some_and(|folder| folder.id == f)
                        {
                            this.open_chat(id, window, cx);
                        }
                        if let Some(folder) = &this.folder
                            && this.chat.id.is_empty()
                        {
                            if let Some(saved) = this.chat_for_folder.get(&folder.id).cloned() {
                                this.restore_chat(saved, window, cx);
                                if this.front_tab {
                                    this.focus.focus(window);
                                }
                            } else {
                                this.restore_folder_composer(window, cx);
                            }
                        }
                        this.finish_worker_search(ticket, window, cx);
                    }
                    Err(error) => {
                        this.search.cancel_worker_search();
                        this.clear_folder_warning();
                        this.entries.clear();
                        this.stash_draft(cx);
                        this.folder = None;
                        this.resolve_folder_title(window, cx);
                        this.chat.reset(window, cx);
                        this.error = Some(error.to_string());
                    }
                }
                this.advance_tour_for_location(window, cx);
                this.refresh_folder_suggestions(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn go(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.path == path && self.special.is_none() {
            return;
        }
        self.direction.push(self.location());
        self.forward.clear();
        self.show_location(Location::Folder(path), window, cx);
    }
    fn show_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.preview = None;
        self.trash.leave();
        self.search.close(window, cx);
        self.sidebar_location = None;
        self.stash_draft(cx);
        if self.front_tab {
            if self.special.is_some() {
                self.publish_window_title(window, cx);
            }
            self.clear_name(window, cx);
            self.focus.focus(window);
        }
        self.operation_notice = None;
        self.clear_folder_warning();
        if self.special.is_some() {
            self.folder_title = "AmpleFile".into();
        }
        self.path = path;
        cx.emit(tabs::TabEvent::Navigated);
        self.folder = None;
        self.entries.clear();
        self.entry_icons.clear();
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.type_select = Default::default();
        self.scroll = Default::default();
        self.selection_rectangle = None;
        self.chat.reset(window, cx);
        self.refresh_folder_suggestions(cx);
        self.load(window, cx);
    }
    fn pick(&mut self, connect: bool, window: &mut Window, cx: &mut Context<Self>) {
        let title = if connect {
            "Connect Folder"
        } else {
            "Open Folder"
        };
        let label = if connect { "Connect" } else { "Open" };
        let prompt = folder_prompt::choose(&self.state, title, label, window, cx);
        cx.spawn_in(window, async move |this, window| match prompt.await {
            Ok(Some(path)) => {
                let _ = this.update_in(window, |this, w, cx| {
                    if connect {
                        this.connect_at(path, w, cx);
                    } else {
                        this.go(path, w, cx);
                    }
                });
            }
            Err(err) => {
                let _ = this.update(window, |this, cx| {
                    this.error = Some(err.to_string());
                    cx.notify()
                });
            }
            _ => {}
        })
        .detach();
    }
    fn connect(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.special.is_some() || self.folder.is_some() || self.loading {
            return;
        }
        self.connect_at(self.path.clone(), window, cx);
    }
    fn connect_at(&mut self, path: PathBuf, window: &Window, cx: &mut Context<Self>) {
        self.connect_at_in(path, None, window, cx);
    }

    fn connect_at_in(
        &mut self,
        path: PathBuf,
        container: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (state, revision) = (self.state.clone(), self.revision);
        self.loading = true;
        let read = cx.background_executor().spawn(async move {
            let client = amplefile_host::HostClient::launch(&state)?;
            let id = Uuid::new_v4();
            if let Some(container) = container {
                client.register_nested(id, container, &path)?;
            } else {
                client.register(id, &path, amplefile_host::Surface::MainWindow)?;
            }
            Ok::<_, std::io::Error>(path)
        });
        cx.spawn_in(window, async move |this, window| {
            let result = read.await;
            let _ = this.update_in(window, |this, window, cx| {
                if this.revision != revision {
                    return;
                }
                match result {
                    Ok(path) if this.path != path => this.go(path, window, cx),
                    Ok(_) => this.load(window, cx),
                    Err(err) => {
                        this.loading = false;
                        this.error = Some(err.to_string());
                        this.advance_tour_for_location(window, cx);
                        cx.notify()
                    }
                }
            });
        })
        .detach();
        cx.notify()
    }
    fn open_entry(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.entries.get(index) else {
            return;
        };
        match e.kind {
            amplefile_core::EntryKind::Folder => self.go(e.path.clone(), window, cx),
            amplefile_core::EntryKind::Symlink => self.open_link(e.path.clone(), false, window, cx),
            _ => cx.open_with_system(&e.path),
        }
    }
    fn sort_by(&mut self, sort: Sort, window: &Window, cx: &mut Context<Self>) {
        self.descending = sort.next_descending(self.sort, self.descending);
        self.sort = sort;
        self.save_view(cx);
        self.load(window, cx);
        self.cursor = self.first_selected_row();
        self.anchor = self.cursor;
        cx.notify()
    }
    fn history_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.direction.pop() {
            self.forward.push(self.location());
            self.navigate_location(path, recents::Navigation::Back, window, cx);
        }
    }
    fn history_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.forward.pop() {
            self.direction.push(self.location());
            self.navigate_location(path, recents::Navigation::Forward, window, cx);
        }
    }
}

fn standard_folders() -> Vec<(PathBuf, String, &'static str)> {
    let Some(home) = env::var_os("HOME").map(PathBuf::from) else {
        return vec![];
    };
    let mut places = Vec::new();
    #[cfg(target_os = "linux")]
    let mut configured = amplefile_platform::linux_user_directories(&home);
    for (label, icon) in [
        ("Desktop", "desktop"),
        ("Documents", "documents"),
        ("Downloads", "downloads"),
        ("Pictures", "pictures"),
    ] {
        #[cfg(target_os = "linux")]
        let path = configured.remove(icon).unwrap_or_else(|| home.join(label));
        #[cfg(not(target_os = "linux"))]
        let path = home.join(label);
        if path != home && std::fs::symlink_metadata(&path).is_ok_and(|entry| entry.is_dir()) {
            let name = places::folder_name(&path);
            places.push((path, name, icon));
        }
    }
    places.push((home.clone(), places::folder_name(&home), "home"));
    places
}
fn launch_paths(args: impl IntoIterator<Item = std::ffi::OsString>, cwd: &Path) -> Vec<PathBuf> {
    let mut positional_only = false;
    args.into_iter()
        .filter_map(|arg| {
            if !positional_only && arg == "--" {
                positional_only = true;
                return None;
            }
            if !positional_only && arg.as_encoded_bytes().starts_with(b"-") {
                return None;
            }
            if arg.is_empty() {
                return None;
            }
            if let Some(uri) = arg.to_str().filter(|arg| {
                arg.get(..5)
                    .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
            }) {
                let uri = url::Url::parse(uri).ok()?;
                if uri.query().is_some() || uri.fragment().is_some() {
                    return None;
                }
                return uri.to_file_path().ok();
            }
            Some(cwd.join(arg))
        })
        .take(64)
        .collect()
}
enum QuitRequest {
    Quit(Option<Box<dyn FnOnce() + Send>>),
    #[cfg(target_os = "linux")]
    Restart,
}

fn main() {
    let state = state_root().unwrap_or_else(|error| {
        eprintln!("AmpleFile could not locate its profile: {error}");
        std::process::exit(1)
    });
    #[cfg(target_os = "linux")]
    if amplefile_platform::appimage::invoked_as_cli()
        && amplefile_platform::appimage::image_for_current_binary().is_some()
    {
        use std::os::unix::process::CommandExt;
        let err = match env::current_exe() {
            Ok(path) => std::process::Command::new(path.with_file_name("amplefile"))
                .args(env::args_os().skip(1))
                .exec(),
            Err(error) => error,
        };
        eprintln!("AmpleFile CLI: {err}");
        std::process::exit(1);
    }

    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--file-picker-portal")) {
        return linux_picker::run();
    }

    let args: Vec<_> = env::args_os().skip(1).collect();
    #[cfg(target_os = "linux")]
    if let Some(request) = released_cli::request(&args) {
        if let Err(error) = request.and_then(|id| released_cli::refuse(&state, id)) {
            eprintln!("AmpleFile CLI: {error}");
            std::process::exit(1);
        }
        return;
    }

    let mut argv = args.into_iter();
    let first = argv.next();
    if first.as_deref() == Some(std::ffi::OsStr::new(preview::RENDER_ARGUMENT)) {
        return preview::run_render_worker();
    }
    let intent = match first.as_deref().and_then(|s| s.to_str()) {
        Some("--agent") => {
            let coords = argv
                .map(|s| s.to_str().and_then(|s| s.parse::<i32>().ok()))
                .collect::<Vec<_>>();
            instance::Intent::Agent(match coords.as_slice() {
                [Some(x), Some(y)] => Some((*x, *y)),
                _ => None,
            })
        }
        Some("--new-window") => instance::Intent::NewWindow,
        Some("--quit") => instance::Intent::Quit,
        _ => instance::Intent::folders(&launch_paths(
            first.into_iter().chain(argv),
            &env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
        )),
    };
    let Some((server, requests)) = instance::enter(&state, &intent).unwrap_or_else(|e| {
        eprintln!("Could not reach the AmpleFile window: {e}");
        std::process::exit(1)
    }) else {
        return;
    };
    if matches!(intent, instance::Intent::Quit) {
        let _ = amplefile_host::HostClient::shutdown_desktop(&state);
        return;
    }
    let (quit, quitting) = async_channel::unbounded::<QuitRequest>();
    #[cfg(target_os = "linux")]
    let logout_watch = {
        let termination = quit.clone();
        if let Err(error) = amplefile_host::watch_termination(move || {
            let _ = termination.try_send(QuitRequest::Quit(None));
        }) {
            eprintln!("Could not observe AmpleFile termination: {error}");
        }
        let shutdown = quit.clone();
        let _ = amplefile_platform::linux_power::watch_shutdown(move || {
            let _ = shutdown.try_send(QuitRequest::Quit(None));
        });
        let logout = quit.clone();
        amplefile_platform::linux_power::watch_logout(move |finished| {
            if let Err(async_channel::TrySendError::Closed(QuitRequest::Quit(Some(acknowledge)))) =
                logout.try_send(QuitRequest::Quit(Some(finished)))
            {
                acknowledge();
            }
        })
        .ok()
    };
    amplefile_host::own_desktop_session(&state).unwrap_or_else(|error| {
        eprintln!("Could not own the AmpleFile desktop session: {error}");
        std::process::exit(1)
    });
    #[cfg(target_os = "linux")]
    let engine_needs_restart = amplefile_core::identity::RELEASED_LINUX
        && amplefile_host::HostClient::launch(&state)
            .unwrap_or_else(|error| {
                eprintln!("AmpleFile could not open this profile: {error}");
                std::process::exit(1)
            })
            .engine_needs_restart();
    #[cfg(target_os = "linux")]
    let _ = amplefile_host::HostClient::desktop_backgrounded(&state, false);
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/".into());
    let application = Application::new().with_assets(assets::Assets);
    #[cfg(target_os = "macos")]
    {
        let events = server.launch_events.clone();
        application.on_open_urls(move |urls| {
            let paths: Vec<_> = urls
                .iter()
                .filter_map(|s| url::Url::parse(s).ok()?.to_file_path().ok())
                .collect();
            if !paths.is_empty() {
                let _ = events.try_send(instance::Intent::folders(&paths));
            }
        });
        let events = server.launch_events.clone();
        application.on_reopen(move |_| {
            let _ = events.try_send(instance::Intent::folders(&[]));
        });
    }
    #[cfg(target_os = "linux")]
    let restart = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    #[cfg(target_os = "linux")]
    let relaunch = restart.clone();
    application.run(move |cx| {
        #[cfg(target_os = "linux")]
        {
            let restart = quit.clone();
            installed_updates::InstalledUpdate::watch(cx, state.clone(), engine_needs_restart, move || {
                let _ = restart.try_send(QuitRequest::Restart);
            });
        }

        gpui_component::init(cx);
        crate::menus::bind_keys(cx);
        dialog::bind_keys(cx);
        transfers::bind(cx);
        path_sheet::bind_keys(cx);
        tabs::bind(cx);
        transcript::bind(cx);
        chat_delivery::bind(cx);
        preview::bind(cx);
        file_actions::bind(cx);
        agent::bind(cx);
        appearance::load(&state, cx);
        let cmd = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.bind_keys([
            KeyBinding::new(&format!("{cmd}-n"), NewWindow, None),
            KeyBinding::new(&format!("{cmd}-shift-a"), agent::OpenAgent, None),
            KeyBinding::new(&format!("{cmd}-j"), agent::ToggleAgent, None),
            KeyBinding::new(&format!("{cmd}-o"), ConnectExistingFolder, None),
            KeyBinding::new(&format!("{cmd}-r"), Refresh, None),
            KeyBinding::new(&format!("{cmd}-f"), search::FindFiles, None),
            KeyBinding::new("escape", search::CloseSearch, Some("SearchFiles")),
            KeyBinding::new("down", search::NextMatch, Some("SearchFiles > Input")),
            KeyBinding::new("up", search::PreviousMatch, Some("SearchFiles > Input")),
            KeyBinding::new("enter", search::OpenMatch, Some("SearchFiles > Input")),
            KeyBinding::new("down", search::NextMatch, Some("SearchFiles")),
            KeyBinding::new("up", search::PreviousMatch, Some("SearchFiles")),
            KeyBinding::new("enter", search::OpenMatch, Some("SearchFiles")),
            KeyBinding::new(&format!("{cmd}-q"), Quit, None),
            KeyBinding::new("down", NextRow, Some("Files")),
            KeyBinding::new("up", PreviousRow, Some("Files")),
            KeyBinding::new("shift-down", ExtendDown, Some("Files")),
            KeyBinding::new("shift-up", ExtendUp, Some("Files")),
            KeyBinding::new("home", FirstRow, Some("Files")),
            KeyBinding::new("end", LastRow, Some("Files")),
            KeyBinding::new(&format!("{cmd}-down"), OpenSelection, Some("Files")),
            KeyBinding::new("enter", file_actions::RenameFile, Some("Files")),
            KeyBinding::new(&format!("{cmd}-up"), Up, Some("Files")),
            KeyBinding::new(&format!("{cmd}-["), Back, None),
            KeyBinding::new(&format!("{cmd}-]"), Forward, None),
            KeyBinding::new(&format!("{cmd}-shift-g"), GoToFolder, None),
            KeyBinding::new(&format!("{cmd}-alt-n"), NewConnectedFolder, None),
            KeyBinding::new(&format!("{cmd}-shift-n"), NewWorkerChat, None),
            KeyBinding::new(&format!("{cmd}-."), StopWorker, None),
            KeyBinding::new(&format!("{cmd}-i"), GetInfo, None),
            KeyBinding::new(&format!("{cmd}-/"), settings::ShowShortcuts, None),
            KeyBinding::new("escape", ClearSelection, Some("Files")),
            KeyBinding::new(&format!("{cmd}-a"), SelectAll, Some("Files")),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-shift-."
                } else {
                    "ctrl-h"
                },
                ShowHidden,
                Some("Files"),
            ),
            #[cfg(not(target_os = "linux"))]
            KeyBinding::new(&format!("{cmd}-l"), FocusChat, None),
            KeyBinding::new(&format!("{cmd}-,"), settings::OpenSettings, None),
        ]);
        #[cfg(target_os = "linux")]
        application_menu::bind(&state, cx);
        #[cfg(not(target_os = "linux"))]
        cx.set_menus(vec![
            Menu {
                name: "AmpleFile".into(),
                items: vec![
                    MenuItem::action("Settings…", settings::OpenSettings),
                    #[cfg(not(target_os = "linux"))]
                    MenuItem::action("Quit AmpleFile", Quit),
                ],
            },
            Menu {
                name: "File".into(),
                items: vec![
                    MenuItem::action("New Window", NewWindow),
                    MenuItem::action("New Tab", tabs::NewTab),
                    MenuItem::action("Close Tab", tabs::CloseTab),
                    MenuItem::action("Open Folder…", OpenFolder),
                    MenuItem::action("Connect Folder…", ConnectExistingFolder),
                    MenuItem::action("New Connected Folder…", NewConnectedFolder),
                    MenuItem::action("Go to Folder…", GoToFolder),
                    MenuItem::action("New Chat", NewWorkerChat),
                    MenuItem::action("New Folder…", file_actions::NewFolder),
                    MenuItem::action("Open in New Tab", commands::OpenInNewTab),
                    MenuItem::action("Open in New Window", commands::OpenInNewWindow),
                    MenuItem::action("Open Terminal Here", commands::Terminal),
                    MenuItem::action("Get Info", GetInfo),
                    MenuItem::action(
                        if cfg!(target_os = "macos") {
                            "Show in Finder"
                        } else {
                            "Show in System File Manager"
                        },
                        commands::Reveal,
                    ),
                    MenuItem::action("Connect This Folder", ConnectFolder),
                    MenuItem::action("Save Checkpoint", file_actions::SaveCheckpoint),
                    #[cfg(target_os = "linux")]
                    MenuItem::separator(),
                    #[cfg(target_os = "linux")]
                    MenuItem::action("Quit", Quit),
                ],
            },
            Menu {
                name: "Edit".into(),
                items: vec![
                    MenuItem::action("Undo File Change", file_actions::UndoFile),
                    MenuItem::action("Redo File Change", file_actions::RedoFile),
                    MenuItem::separator(),
                    MenuItem::action("Copy Files", file_actions::CopyFiles),
                    MenuItem::action("Cut Files", file_actions::CutFiles),
                    MenuItem::action("Paste Files", file_actions::PasteFiles),
                    MenuItem::action("Select All", SelectAll),
                    MenuItem::action("Rename…", file_actions::RenameFile),
                    MenuItem::action("Move to Trash", file_actions::TrashFiles),
                ],
            },
            Menu {
                name: "View".into(),
                items: vec![
                    MenuItem::action("Toggle AmpleFile Agent", agent::ToggleAgent),
                    MenuItem::separator(),
                    MenuItem::action("Refresh", Refresh),
                    MenuItem::action("Show Hidden Files", ShowHidden),
                    MenuItem::action("Show Tab Bar", tabs::ToggleTabBar),
                    MenuItem::action("Search", search::FindFiles),
                    MenuItem::action("Show or Hide Panel", TogglePanel),
                ],
            },
            #[cfg(target_os = "linux")]
            Menu {
                name: "Go".into(),
                items: vec![
                    MenuItem::action("Back", Back),
                    MenuItem::action("Forward", Forward),
                    MenuItem::action("Parent Folder", Up),
                    MenuItem::separator(),
                    MenuItem::action("Go to Folder…", GoToFolder),
                    MenuItem::action("Trash", file_actions::OpenTrash),
                ],
            },
            Menu {
                name: "Help".into(),
                items: vec![
                    MenuItem::action("Shortcut Keys", settings::ShowShortcuts),
                    MenuItem::action("About AmpleFile", settings::AboutAmpleFile),
                ],
            },
        ]);
        let settings_state = state.clone();
        cx.on_action(move |_: &settings::OpenSettings, cx| {
            settings::open(
                settings_state.clone(),
                window_book::front_folder(cx),
                settings::Page::Appearance,
                cx,
            )
        });
        let shortcuts_state = state.clone();
        cx.on_action(move |_: &settings::ShowShortcuts, cx| {
            settings::open(
                shortcuts_state.clone(),
                window_book::front_folder(cx),
                settings::Page::Shortcuts,
                cx,
            )
        });
        let about_state = state.clone();
        cx.on_action(move |_: &settings::AboutAmpleFile, cx| {
            settings::open(
                about_state.clone(),
                window_book::front_folder(cx),
                settings::Page::About,
                cx,
            )
        });
        let agent_state = state.clone();
        cx.on_action(move |_: &agent::OpenAgent, cx| agent::open_at(agent_state.clone(), None, cx));
        let agent_state = state.clone();
        cx.on_action(move |_: &agent::ToggleAgent, cx| {
            // Resolve the invoking window after this action has released its borrow.
            let state = agent_state.clone();
            cx.defer(move |cx| agent::toggle(state, None, cx));
        });
        let new_path = home.clone();
        cx.on_action(move |_: &NewWindow, cx| {
            let path = window_book::front_folder_path(cx).unwrap_or_else(|| new_path.clone());
            window_book::new(path, cx);
        });
        cx.on_action(move |_: &Quit, _| {
            let _ = quit.try_send(QuitRequest::Quit(None));
        });
        let quit_state = state.clone();
        cx.spawn(async move |cx| {
            if let Ok(finished) = quitting.recv().await {
                if cx.update(|cx| {
                    #[cfg(target_os = "linux")]
                    if matches!(&finished, QuitRequest::Restart) {
                        restart.store(true, std::sync::atomic::Ordering::Release);
                        installed_updates::InstalledUpdate::restarting(cx);
                    }
                    window_book::before_quit(cx);
                }).is_err() {
                    return;
                }
                let task = cx.background_executor().spawn(async move {
                    let result = match finished {
                        QuitRequest::Quit(acknowledge) => {
                            let result = amplefile_host::HostClient::shutdown_desktop(&quit_state);
                            if let Some(acknowledge) = acknowledge {
                                acknowledge();
                            }
                            result
                        }
                        #[cfg(target_os = "linux")]
                        QuitRequest::Restart => {
                            if let Err(error) = amplefile_host::HostClient::shutdown_desktop_for_restart(&quit_state) {
                                eprintln!("AmpleFile could not shut down cleanly before restarting into the installed update: {error}");
                            }
                            Ok(())
                        }
                    };
                    quitting.close();
                    while let Ok(request) = quitting.recv().await {
                        if let QuitRequest::Quit(Some(acknowledge)) = request {
                            acknowledge();
                        }
                    }
                    if let Err(error) = result {
                        eprintln!("Could not finish quitting AmpleFile: {error}");
                    }
                    #[cfg(target_os = "linux")]
                    if let Some(watch) = logout_watch {
                        watch.unregister();
                    }
                });
                task.await;
                let _ = cx.update(|cx| cx.quit());
            }
        })
        .detach();
        #[cfg(target_os = "linux")]
        linux_integration::start(state.clone(), cx);
        #[cfg(target_os = "macos")]
        status_item::start(state.clone(), cx);
        cx.on_window_closed(window_book::closed).detach();
        let opening_agent = matches!(&intent, instance::Intent::Agent(_));
        window_book::start(state.clone(), intent.targets(), home, !opening_agent, cx);
        if let instance::Intent::Agent(at) = intent {
            agent::open_at(state, at, cx);
        }
        cx.spawn(async move |cx| {
            while let Ok(intent) = requests.recv().await {
                if cx.update(|cx| intent.deliver(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.activate(true);
    });
    drop(server);
    #[cfg(target_os = "linux")]
    if relaunch.load(std::sync::atomic::Ordering::Acquire) {
        use std::os::unix::process::CommandExt;
        let error = std::process::Command::new(amplefile_core::identity::INSTALLED_DESKTOP).exec();
        eprintln!("Could not restart AmpleFile: {error}");
    }
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[test]
    fn launch_resolves_a_relative_filename_with_a_colon() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().canonicalize()?.join("Notes:draft.txt");
        std::fs::write(&path, "draft")?;
        let paths = launch_paths(["Notes:draft.txt".into()], folder.path());
        let targets = instance::Intent::folders(&paths).targets();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].selected.as_ref(), Some(&path));
        Ok(())
    }

    #[test]
    fn launcher_filters_and_caps_resolved_targets() -> std::io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path().canonicalize()?;
        std::fs::create_dir(root.join(".amplefile"))?;
        std::fs::write(root.join("-selected file.txt"), "fixture")?;
        let second = root.join("second");
        std::fs::create_dir(&second)?;
        let target = second.join("-selected file.txt");
        std::fs::rename(root.join("-selected file.txt"), &target)?;
        std::fs::write(root.join("another file.txt"), "fixture")?;
        let other = root.join("uri file.txt");
        std::fs::write(&other, "fixture")?;
        let mut args = vec![
            "--ignored".into(),
            "missing".into(),
            ".amplefile".into(),
            "file://remote.invalid/unavailable".into(),
            url::Url::from_file_path(&other).unwrap().as_str().into(),
            "uri file.txt".into(),
            "another file.txt".into(),
            "--".into(),
            target.clone().into_os_string(),
            second.into_os_string(),
        ];
        for index in 0..10 {
            let folder = format!("folder-{index}");
            std::fs::create_dir(root.join(&folder))?;
            args.push(folder.into());
        }
        let intent = instance::Intent::folders(&launch_paths(args, &root));
        let targets = intent.targets();
        assert_eq!(targets.len(), 8);
        assert_eq!(targets[0].selected.as_ref(), Some(&other));
        assert_eq!(targets[1].selected.as_ref(), Some(&target));
        assert_eq!(targets[2].folder, root.join("folder-0"));
        assert_eq!(targets[7].folder, root.join("folder-5"));
        Ok(())
    }
}
