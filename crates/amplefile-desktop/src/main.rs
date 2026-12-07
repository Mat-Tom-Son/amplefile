mod agent;
mod assets;
mod attachments;
mod chat;
mod commands;
mod customize;
mod drives;
mod file_actions;
mod folder_panel;
mod instance;
mod interactions;
mod item_info;
mod models;
mod places;
mod preferences;
mod preview;
mod recents;
mod search;
mod settings;
mod smart_search;
mod tabs;
mod trash;
mod views;
mod window_book;

use amplefile_core::{ConnectedFolder, FileEntry, state_root};
use gpui::{
    App, Application, Bounds, Context, Entity, FocusHandle, Focusable, KeyBinding, Menu, MenuItem,
    PathPromptOptions, ScrollStrategy, TitlebarOptions, UniformListScrollHandle, Window,
    WindowBounds, WindowOptions, actions, prelude::*, px, size,
};
use gpui_component::Root;
use std::{
    collections::{BTreeSet, HashMap},
    env,
    path::{Path, PathBuf},
};
use uuid::Uuid;

use chat::ChatPanel;
use places::{FolderSnapshot, Sort, ViewMode};
use recents::Location;

actions!(
    file_manager,
    [
        NewWindow,
        OpenFolder,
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
    agent: bool,
    ready_marker: Option<PathBuf>,
    standard: Vec<(PathBuf, String, &'static str)>,
    state: PathBuf,
    path: PathBuf,
    folder: Option<ConnectedFolder>,
    extras: folder_panel::FolderPanel,
    folders: Vec<ConnectedFolder>,
    entries: Vec<FileEntry>,
    selected: BTreeSet<PathBuf>,
    cursor: Option<usize>,
    anchor: Option<usize>,
    direction: Vec<Location>,
    forward: Vec<Location>,
    recents: bool,
    restoring: Option<tabs::SavedView>,
    preview: Option<preview::Preview>,
    thumbs: preview::Thumbnails,
    drives: drives::Drives,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    revision: u64,
    loading: bool,
    error: Option<String>,
    operation_notice: Option<String>,
    measured: Option<(PathBuf, String)>,
    item_info: item_info::SelectedInfo,
    hidden: bool,
    mode: ViewMode,
    sort: Sort,
    descending: bool,
    panel: bool,
    chat: ChatPanel,
    search: search::FileSearch,
    smart: smart_search::SmartSearch,
    edits: file_actions::NameEditor,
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
        let mut view = Self {
            agent,
            ready_marker: None,
            standard: standard_folders(),
            state,
            path,
            folder: None,
            extras: Default::default(),
            folders: Vec::new(),
            entries: Vec::new(),
            selected: BTreeSet::new(),
            cursor: None,
            anchor: None,
            direction: Vec::new(),
            recents: false,
            restoring: None,
            preview: None,
            thumbs: Default::default(),
            drives: Default::default(),
            forward: Vec::new(),
            scroll: Default::default(),
            focus,
            revision: 0,
            loading: true,
            error: None,
            operation_notice: None,
            measured: None,
            item_info: Default::default(),
            hidden: false,
            mode: ViewMode::List,
            sort: Sort::Name,
            descending: false,
            panel: true,
            chat: ChatPanel::new(window, cx),
            search: search::FileSearch::new(window, cx),
            smart: Default::default(),
            edits: file_actions::NameEditor::new(window, cx),
            drafts: HashMap::new(),
            chat_for_folder: HashMap::new(),
        };
        let host_state = view.state.clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(e) = amplefile_host::HostClient::launch(&host_state) {
                    eprintln!("Could not start the AmpleFile Engine: {e}");
                }
            })
            .detach();
        if agent {
            view.load_agent(window, cx)
        } else {
            view.load(window, cx);
        }
        view
    }

    fn load(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.refresh_drives(false, cx);
        if self.recents {
            self.read_recent(window, cx);
            return;
        }
        self.revision += 1;
        let ticket = self.revision;
        let (path, state, hidden) = (self.path.clone(), self.state.clone(), self.hidden);
        self.loading = true;
        self.error = None;
        self.measured = None;
        let read = cx.background_executor().spawn(async move {
            let mut snapshot = FolderSnapshot::read(&path, &state, hidden)?;
            snapshot
                .view
                .sort
                .apply(&mut snapshot.entries, snapshot.view.descending);
            Ok::<_, std::io::Error>(snapshot)
        });
        cx.spawn_in(window, async move |this, window| {
            let result = read.await;
            let _ = this.update_in(window, |this, window, cx| {
                if this.revision != ticket {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(snapshot) => {
                        let previous = this.folder.as_ref().map(|f| &f.id);
                        if previous != snapshot.folder.as_ref().map(|f| &f.id) {
                            this.stash_draft(cx);
                            this.chat.reset(window, cx);
                        }
                        this.folder = snapshot.folder;
                        this.read_smart_search(cx);
                        this.folders = snapshot.folders;
                        this.read_sidebar_chats(false, cx);
                        this.read_templates(false, cx);
                        let hint = format!("Work in {}", places::folder_name(&this.path));
                        this.chat
                            .input
                            .update(cx, |s, cx| s.set_placeholder(hint, window, cx));
                        this.entries = snapshot.entries;
                        this.mode = snapshot.view.mode;
                        this.sort = snapshot.view.sort;
                        this.descending = snapshot.view.descending;
                        this.chat.chats = snapshot.chats;
                        this.error = snapshot.warning;
                        this.refresh_item_info(cx);
                        if !this.selected.is_empty() {
                            this.selected = this
                                .entries
                                .iter()
                                .filter(|e| this.selected.contains(&e.path))
                                .map(|e| e.path.clone())
                                .collect();
                        }
                        this.cursor = this
                            .entries
                            .iter()
                            .position(|entry| this.selected.contains(&entry.path));
                        this.anchor = this.cursor;
                        this.restore_tab(window, cx);
                        if let Some((f, id)) = this.extras.pending.take()
                            && this.folder.as_ref().is_some_and(|folder| folder.id == f)
                        {
                            this.open_chat(id, window, cx);
                        }
                        if let Some(folder) = &this.folder
                            && this.chat.id.is_empty()
                        {
                            if let Some(saved) = this.chat_for_folder.get(&folder.id).cloned() {
                                this.open_chat(saved, window, cx);
                                this.focus.focus(window);
                            } else {
                                this.chat.id = format!("conversation-{}", Uuid::new_v4());
                            }
                        }
                    }
                    Err(error) => {
                        this.entries.clear();
                        this.stash_draft(cx);
                        this.folder = None;
                        this.chat.reset(window, cx);
                        this.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn go(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.path == path && !self.recents {
            return;
        }
        self.direction.push(self.location());
        self.forward.clear();
        self.show_location(Location::Folder(path), window, cx);
    }
    fn show_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.preview = None;
        self.search.close(window, cx);
        self.stash_draft(cx);
        window.set_window_title(&format!(
            "{} — AmpleFile",
            if self.recents {
                "Recents".into()
            } else {
                places::folder_name(&path)
            }
        ));
        self.operation_notice = None;
        self.path = path;
        self.edits.action = None;
        cx.emit(tabs::TabEvent::Navigated);
        self.folder = None;
        self.entries.clear();
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.scroll = Default::default();
        self.chat.reset(window, cx);
        self.focus.focus(window);
        self.load(window, cx);
    }
    fn pick(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Folder".into()),
        });
        cx.spawn_in(window, async move |this, window| match prompt.await {
            Ok(Ok(Some(paths))) if !paths.is_empty() => {
                let _ = this.update_in(window, |this, w, cx| this.go(paths[0].clone(), w, cx));
            }
            Ok(Err(err)) => {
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
        if self.recents || self.folder.is_some() || self.loading {
            return;
        }
        let (path, state, revision) = (self.path.clone(), self.state.clone(), self.revision);
        self.loading = true;
        let read = cx.background_executor().spawn(async move {
            amplefile_host::HostClient::launch(&state)?.register(
                Uuid::new_v4(),
                &path,
                amplefile_host::Surface::MainWindow,
            )
        });
        cx.spawn_in(window, async move |this, window| {
            let result = read.await;
            let _ = this.update_in(window, |this, window, cx| {
                if this.revision != revision {
                    return;
                }
                match result {
                    Ok(_) => this.load(window, cx),
                    Err(err) => {
                        this.loading = false;
                        this.error = Some(err.to_string());
                        cx.notify()
                    }
                }
            });
        })
        .detach();
        cx.notify()
    }
    fn select(
        &mut self,
        index: usize,
        extend: bool,
        toggle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.entries.get(index) else {
            return;
        };
        self.focus.focus(window);
        if extend {
            let anchor = self.anchor.unwrap_or(index).min(self.entries.len() - 1);
            if !toggle {
                self.selected.clear();
            }
            for e in &self.entries[index.min(anchor)..=index.max(anchor)] {
                self.selected.insert(e.path.clone());
            }
        } else if toggle {
            if !self.selected.remove(&entry.path) {
                self.selected.insert(entry.path.clone());
            }
            self.anchor = Some(index);
        } else {
            self.selected.clear();
            self.selected.insert(entry.path.clone());
            self.anchor = Some(index);
        }
        self.refresh_item_info(cx);
        let old = self.cursor;
        self.cursor = Some(index);
        let columns = self.columns(window);
        self.scroll.scroll_to_item(
            index / columns,
            if old.is_some_and(|v| index < v) {
                ScrollStrategy::Top
            } else {
                ScrollStrategy::Bottom
            },
        );
        cx.notify();
    }
    fn step(&mut self, delta: isize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.entries.is_empty() {
            return;
        }
        let step = delta * self.columns(window) as isize;
        let next = self
            .cursor
            .map_or(0, |i| i.saturating_add_signed(step))
            .min(self.entries.len() - 1);
        self.select(next, extend, false, window, cx)
    }
    fn open_entry(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.entries.get(index) else {
            return;
        };
        if matches!(e.kind, amplefile_core::EntryKind::Folder) {
            self.go(e.path.clone(), window, cx)
        } else {
            cx.open_with_system(&e.path)
        }
    }
    fn sort_by(&mut self, sort: Sort, window: &Window, cx: &mut Context<Self>) {
        self.descending = sort.next_descending(self.sort, self.descending);
        self.sort = sort;
        self.save_view(cx);
        self.load(window, cx);
        self.cursor = self
            .entries
            .iter()
            .position(|entry| self.selected.contains(&entry.path));
        self.anchor = self.cursor;
        cx.notify()
    }
    fn history_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.direction.pop() {
            self.forward.push(self.location());
            self.show_location(path, window, cx)
        }
    }
    fn history_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.forward.pop() {
            self.direction.push(self.location());
            self.show_location(path, window, cx)
        }
    }
}

fn standard_folders() -> Vec<(PathBuf, String, &'static str)> {
    let Some(home) = env::var_os("HOME").map(PathBuf::from) else {
        return vec![];
    };
    let mut places = Vec::new();
    for (label, icon) in [
        ("Desktop", "desktop"),
        ("Documents", "documents"),
        ("Pictures", "pictures"),
        ("Downloads", "downloads"),
    ] {
        let path = home.join(label);
        if path.is_dir() {
            places.push((path, label.into(), icon));
        }
    }
    places.push((home.clone(), places::folder_name(&home), "home"));
    places
}
fn initial_paths() -> Result<Vec<PathBuf>, String> {
    env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .map(|p| {
            let path = std::fs::canonicalize(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            if path.is_dir() {
                Ok(path)
            } else {
                Err(format!("{} is not a folder.", p.display()))
            }
        })
        .collect()
}
fn main() {
    let paths = initial_paths().unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
    let state = state_root().unwrap_or_else(|e| {
        eprintln!("AmpleFile could not locate its profile: {e}");
        std::process::exit(1)
    });
    let Some((server, requests)) = instance::enter(&state, &paths).unwrap_or_else(|e| {
        eprintln!("Could not reach the AmpleFile window: {e}");
        std::process::exit(1)
    }) else {
        return;
    };
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| "/".into());
    Application::new()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            tabs::bind(cx);
            preview::bind(cx);
            file_actions::bind(cx);
            gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
            let cmd = if cfg!(target_os = "macos") {
                "cmd"
            } else {
                "ctrl"
            };
            cx.bind_keys([
                KeyBinding::new(&format!("{cmd}-n"), NewWindow, None),
                KeyBinding::new(&format!("{cmd}-shift-a"), agent::OpenAgent, None),
                KeyBinding::new(&format!("{cmd}-o"), OpenFolder, None),
                KeyBinding::new(&format!("{cmd}-r"), Refresh, None),
                KeyBinding::new(&format!("{cmd}-f"), search::FindFiles, None),
                KeyBinding::new("escape", search::CloseSearch, Some("SearchFiles")),
                KeyBinding::new(&format!("{cmd}-q"), Quit, None),
                KeyBinding::new("alt-left", Back, None),
                KeyBinding::new("alt-right", Forward, None),
                KeyBinding::new("alt-up", Up, None),
                KeyBinding::new("down", NextRow, Some("Files")),
                KeyBinding::new("up", PreviousRow, Some("Files")),
                KeyBinding::new("shift-down", ExtendDown, Some("Files")),
                KeyBinding::new("shift-up", ExtendUp, Some("Files")),
                KeyBinding::new("home", FirstRow, Some("Files")),
                KeyBinding::new("end", LastRow, Some("Files")),
                KeyBinding::new("enter", OpenSelection, Some("Files")),
                KeyBinding::new(&format!("{cmd}-a"), SelectAll, Some("Files")),
                KeyBinding::new(&format!("{cmd}-shift-."), ShowHidden, None),
                KeyBinding::new(&format!("{cmd}-l"), FocusChat, None),
                KeyBinding::new(&format!("{cmd}-,"), settings::OpenSettings, None),
            ]);
            cx.set_menus(vec![
                Menu {
                    name: "AmpleFile".into(),
                    items: vec![
                        MenuItem::action("Settings…", settings::OpenSettings),
                        MenuItem::action("AmpleFile Agent", agent::OpenAgent),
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
                        MenuItem::action("New Folder…", file_actions::NewFolder),
                        MenuItem::action("New File…", file_actions::NewFile),
                        MenuItem::action("Open in New Tab", commands::OpenInNewTab),
                        MenuItem::action("Open in New Window", commands::OpenInNewWindow),
                        MenuItem::action("Open Terminal Here", commands::Terminal),
                        MenuItem::action(
                            if cfg!(target_os = "macos") {
                                "Show in Finder"
                            } else {
                                "Show in System File Manager"
                            },
                            commands::Reveal,
                        ),
                        MenuItem::action("Connect This Folder", ConnectFolder),
                    ],
                },
                Menu {
                    name: "Edit".into(),
                    items: vec![
                        MenuItem::action("Copy Files", file_actions::CopyFiles),
                        MenuItem::action("Cut Files", file_actions::CutFiles),
                        MenuItem::action("Paste Files", file_actions::PasteFiles),
                        MenuItem::action("Rename…", file_actions::RenameFile),
                        MenuItem::action("Move to Trash", file_actions::TrashFiles),
                    ],
                },
                Menu {
                    name: "View".into(),
                    items: vec![
                        MenuItem::action("Refresh", Refresh),
                        MenuItem::action("Show Hidden Files", ShowHidden),
                        MenuItem::action("Show Tab Bar", tabs::ToggleTabBar),
                        MenuItem::action("Search", search::FindFiles),
                        MenuItem::action("Show or Hide Panel", TogglePanel),
                    ],
                },
                Menu {
                    name: "Help".into(),
                    items: vec![
                        MenuItem::action("Keyboard Shortcuts", settings::ShowShortcuts),
                        MenuItem::action("About AmpleFile", settings::AboutAmpleFile),
                    ],
                },
            ]);
            let settings_state = state.clone();
            cx.on_action(move |_: &settings::OpenSettings, cx| {
                settings::open(
                    settings_state.clone(),
                    window_book::front_folder(cx),
                    settings::Page::Models,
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
            let trash_state = state.clone();
            cx.on_action(move |_: &file_actions::OpenTrash, cx| {
                trash::open(trash_state.clone(), cx)
            });
            let agent_state = state.clone();
            cx.on_action(move |_: &agent::OpenAgent, cx| agent::open(agent_state.clone(), cx));
            let new_path = home.clone();
            cx.on_action(move |_: &NewWindow, cx| window_book::new(new_path.clone(), cx));
            let quit_state = state.clone();
            cx.on_action(move |_: &Quit, cx| {
                window_book::before_quit(cx);
                let root = quit_state.clone();
                cx.spawn(async move |cx| {
                    let task = cx.background_executor().spawn(async move {
                        if let Ok(client) = amplefile_host::HostClient::connect(&root) {
                            let _ = client.shutdown();
                        }
                    });
                    task.await;
                    let _ = cx.update(|cx| cx.quit());
                })
                .detach()
            });
            cx.on_window_closed(window_book::closed).detach();
            window_book::start(state, paths, home, cx);
            cx.spawn(async move |cx| {
                let _server = server;
                while let Ok(paths) = requests.recv().await {
                    if cx.update(|cx| window_book::receive(paths, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            cx.activate(true);
        })
}
