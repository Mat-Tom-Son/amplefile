//! Each XDG FileChooser request owns a window, a listing and a selection.
//! The application that receives the selected URIs performs the file writes.
#[path = "linux_picker/listing.rs"]
mod listing;
#[path = "picker_parent.rs"]
mod picker_parent;
pub(crate) use picker_parent::{X11Window, active_x11_identifier};
#[path = "linux_picker/view.rs"]
mod view;

use crate::{
    appearance,
    folder_panel::FolderStyle,
    places::{self, Sort, ViewMode},
    preview::Thumbnails,
    semantics,
    sidebar::layout::{SidebarLayout, SidebarLayoutData, SidebarSection},
};
use amplefile_core::{ConnectedFolder, EntryKind, FileEntry};
use amplefile_desktop::ui::{
    FileTile,
    tokens::{FILE_PICKER_HEIGHT, FILE_PICKER_SIDEBAR_WIDTH, FILE_PICKER_WIDTH},
};
use amplefile_platform::linux_file_manager::picker::{self, Event, Mode, Request, Selection};
use gpui::{
    Application, Bounds, Context, Entity, FocusHandle, Focusable, KeyDownEvent, ScrollHandle,
    ScrollStrategy, UniformListScrollHandle, Window, WindowBounds, WindowOptions, prelude::*, size,
};
use gpui_component::{
    Root,
    input::{InputEvent, InputState, SelectAll},
};
use std::{
    collections::{BTreeSet, HashMap},
    future::{Future, poll_fn},
    path::{Path, PathBuf},
    rc::Rc,
    task::Poll,
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum PickerLocation {
    Folder(PathBuf),
    Recents,
}

#[derive(Clone)]
pub(super) enum PlaceIcon {
    Standard(&'static str),
    Drive { ejectable: bool },
    Connected(String),
}

#[derive(Clone)]
pub(super) struct Place {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) path: PathBuf,
    pub(super) icon: PlaceIcon,
}

pub(super) struct PickerSidebar {
    pub(super) sections: Vec<SidebarSection>,
    pub(super) folded: BTreeSet<SidebarSection>,
    pub(super) drives: Vec<Place>,
    pub(super) standard: Vec<Place>,
    pub(super) connected: Vec<Place>,
    pub(super) styles: HashMap<String, FolderStyle>,
    pub(super) standard_roots: Vec<PathBuf>,
    pub(super) connected_folders: Vec<ConnectedFolder>,
    pub(super) drives_order: Vec<String>,
}

impl PickerSidebar {
    fn load(state: Option<&Path>) -> Self {
        let layout: SidebarLayoutData = state
            .map(|root| SidebarLayout::load(root).0)
            .unwrap_or_default();
        let sections: Vec<SidebarSection> = layout
            .sections
            .iter()
            .copied()
            .filter(|section| *section != SidebarSection::Chats)
            .collect();
        let connected_folders = state
            .and_then(|root| amplefile_core::Registry::load(root).ok())
            .map(|registry| registry.folders().to_vec())
            .unwrap_or_default();
        let styles: HashMap<String, FolderStyle> = state
            .and_then(|root| amplefile_core::read_appearances(root).ok())
            .map(|records| {
                connected_folders
                    .iter()
                    .map(|folder| {
                        let style = FolderStyle::from_record(
                            &folder.id,
                            records.get(&folder.id).unwrap_or(&serde_json::Value::Null),
                        );
                        (folder.id.clone(), style)
                    })
                    .collect()
            })
            .unwrap_or_default();

        let connected_roots: BTreeSet<PathBuf> = connected_folders
            .iter()
            .map(|folder| folder.root.clone())
            .collect();
        let mut connected_list = connected_folders.clone();
        if !layout.connected_order.is_empty() {
            let rank: HashMap<&str, usize> = layout
                .connected_order
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i))
                .collect();
            connected_list.sort_by(|a, b| {
                let ra = rank.get(a.id.as_str()).copied().unwrap_or(usize::MAX);
                let rb = rank.get(b.id.as_str()).copied().unwrap_or(usize::MAX);
                (ra, a.name.to_lowercase(), &a.root).cmp(&(rb, b.name.to_lowercase(), &b.root))
            });
        } else {
            connected_list.sort_by(|a, b| {
                (a.name.to_lowercase(), &a.root).cmp(&(b.name.to_lowercase(), &b.root))
            });
        }
        let connected = connected_list
            .into_iter()
            .map(|folder| Place {
                id: format!("connected:{}", folder.id),
                label: folder.name,
                path: folder.root,
                icon: PlaceIcon::Connected(folder.id),
            })
            .collect();

        let raw_standard = crate::sidebar::standard_folders();
        let standard_roots = raw_standard
            .iter()
            .filter(|(_, _, kind)| matches!(*kind, "desktop" | "documents" | "downloads"))
            .map(|(path, _, _)| path.clone())
            .collect();
        let mut standard_items: Vec<Place> = raw_standard
            .into_iter()
            .filter(|(path, _, _)| !connected_roots.contains(path))
            .map(|(path, label, icon)| Place {
                id: format!("standard:{}", path.display()),
                label,
                path,
                icon: PlaceIcon::Standard(icon),
            })
            .collect();
        if let Some(root) = state {
            for path in crate::sidebar::AddedFolders::load_paths(root) {
                if path.is_dir()
                    && !connected_roots.contains(&path)
                    && !standard_items.iter().any(|item| item.path == path)
                {
                    standard_items.push(Place {
                        id: format!("added:{}", path.display()),
                        label: places::folder_name(&path),
                        path,
                        icon: PlaceIcon::Standard("folder"),
                    });
                }
            }
        }
        if !layout.standard_order.is_empty() {
            let rank: HashMap<&Path, usize> = layout
                .standard_order
                .iter()
                .enumerate()
                .map(|(i, path)| (path.as_path(), i))
                .collect();
            standard_items.sort_by_key(|place| {
                rank.get(place.path.as_path())
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }

        let drives = vec![Place {
            id: "drive:filesystem".into(),
            label: "Computer".into(),
            path: PathBuf::from("/"),
            icon: PlaceIcon::Drive { ejectable: false },
        }];

        Self {
            sections,
            folded: layout.folded,
            drives,
            standard: standard_items,
            connected,
            styles,
            standard_roots,
            connected_folders,
            drives_order: layout.drives_order,
        }
    }

    fn set_drives(&mut self, mut rows: Vec<amplefile_platform::Drive>) {
        rows.retain(|drive| drive.mount_point.is_some());
        if rows.is_empty() {
            return;
        }
        let collator = places::collator();
        rows.sort_by(|a, b| {
            (a.id != "filesystem")
                .cmp(&(b.id != "filesystem"))
                .then_with(|| collator.compare(&a.name, &b.name))
                .then_with(|| a.mount_point.cmp(&b.mount_point))
        });
        if !self.drives_order.is_empty() {
            let rank: HashMap<&str, usize> = self
                .drives_order
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i))
                .collect();
            rows.sort_by_key(|drive| rank.get(drive.id.as_str()).copied().unwrap_or(usize::MAX));
        }
        self.drives = rows
            .into_iter()
            .filter_map(|drive| {
                let path = drive.mount_point?;
                Some(Place {
                    id: format!("drive:{}", drive.id),
                    label: drive.name,
                    path,
                    icon: PlaceIcon::Drive {
                        ejectable: drive.ejectable,
                    },
                })
            })
            .collect();
    }

    pub(super) fn recent_location(&self, file: &Path) -> String {
        let Some(parent) = file.parent() else {
            return String::new();
        };
        let connected = self
            .connected_folders
            .iter()
            .filter(|folder| parent.starts_with(&folder.root))
            .max_by_key(|folder| folder.root.components().count())
            .map(|folder| folder.name.as_str());
        let place = connected.or_else(|| {
            self.standard
                .iter()
                .filter(|item| parent.starts_with(&item.path))
                .max_by_key(|item| item.path.components().count())
                .map(|item| item.label.as_str())
        });
        place.map_or_else(|| parent.display().to_string(), str::to_owned)
    }
}

struct Dialog {
    accessibility: Rc<semantics::Surface>,
    _parent: Option<picker_parent::WaylandParent>,
    state_root: Option<PathBuf>,
    home: Option<PathBuf>,
    sidebar: PickerSidebar,
    dropdowns: crate::menus::Dropdowns,
    focus: FocusHandle,
    cancel_replace: FocusHandle,
    confirm_replace: FocusHandle,
    request: Request,
    location_kind: PickerLocation,
    folder: PathBuf,
    back: Vec<PickerLocation>,
    forward: Vec<PickerLocation>,
    editing_location: bool,
    creating_folder: bool,
    view_mode: ViewMode,
    all_entries: Vec<FileEntry>,
    entries: Vec<FileEntry>,
    selected: listing::Selection,
    sort: Sort,
    descending: bool,
    scroll: UniformListScrollHandle,
    sections: view::Sections,
    sidebar_scroll: ScrollHandle,
    thumbnails: Thumbnails,
    filter: usize,
    choices: Vec<String>,
    hidden: bool,
    name: Entity<InputState>,
    location: Entity<InputState>,
    search: Entity<InputState>,
    new_folder: Entity<InputState>,
    error: Option<String>,
    replace: Option<PathBuf>,
    loaded: bool,
    generation: u64,
}

impl Drop for Dialog {
    fn drop(&mut self) {
        self.request.cancel();
    }
}

impl Dialog {
    fn new(
        request: Request,
        x11_parent: Option<picker_parent::X11Parent>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state_root = amplefile_core::state_root().ok();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let name = cx.new(|cx| InputState::new(w, cx).default_value(request.name.clone()));
        let location =
            cx.new(|cx| InputState::new(w, cx).default_value(request.folder.display().to_string()));
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("Filter folder…"));
        let new_folder = cx.new(|cx| InputState::new(w, cx).placeholder("New folder name"));
        let sections = view::Sections::new(cx);
        cx.observe_self(|this, cx| {
            this.accessibility.invalidate();
            this.sections.invalidate(cx);
        })
        .detach();
        cx.observe_global::<gpui_component::Theme>(|_, cx| cx.notify())
            .detach();
        cx.subscribe_in(&location, w, |this, _, event, w, cx| match event {
            InputEvent::PressEnter { .. } => {
                let raw = this.location.read(cx).value().to_string();
                this.editing_location = false;
                this.navigate_path(PathBuf::from(raw), true, w, cx);
                this.focus.focus(w);
            }
            InputEvent::Blur => {
                if this.editing_location {
                    this.editing_location = false;
                    cx.notify();
                }
            }
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        cx.subscribe_in(&search, w, |this, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.apply_filter_and_sort_cx(cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&new_folder, w, |this, _, event, w, cx| match event {
            InputEvent::PressEnter { .. } => this.confirm_new_folder(w, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        cx.subscribe_in(&name, w, |this, _, event, w, cx| match event {
            InputEvent::PressEnter { .. } => this.accept(false, w, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        let choices = request
            .choices
            .iter()
            .map(|(_, _, options, selected)| {
                if options.is_empty() {
                    (selected == "true").to_string()
                } else {
                    options
                        .iter()
                        .find(|(value, _)| value == selected)
                        .or(options.first())
                        .map(|(value, _)| value.clone())
                        .unwrap_or_default()
                }
            })
            .collect();
        let focus = cx.focus_handle();
        if request.mode == Mode::Save {
            let name = name.clone();
            w.on_next_frame(move |w, cx| {
                name.update(cx, |input, cx| input.focus(w, cx));
                name.read(cx)
                    .focus_handle(cx)
                    .dispatch_action(&SelectAll, w, cx);
            });
        } else {
            focus.focus(w);
        }
        let parent = (cx.compositor_name() == "Wayland")
            .then(|| picker_parent::WaylandParent::attach(w, &request.parent_window))
            .flatten();
        if parent.is_some() && request.modal {
            w.set_modal(true);
        }
        if let Some(parent) = x11_parent {
            parent.attach(w, cx);
        }
        let initial_folder = request.folder.clone();
        let mut dialog = Self {
            dropdowns: Default::default(),
            accessibility: semantics::Surface::new(request.title.clone(), w, cx),
            sidebar: PickerSidebar::load(state_root.as_deref()),
            state_root,
            home,
            _parent: parent,
            location_kind: PickerLocation::Folder(initial_folder.clone()),
            folder: initial_folder,
            back: Vec::new(),
            forward: Vec::new(),
            editing_location: false,
            creating_folder: false,
            view_mode: ViewMode::List,
            filter: request.filter,
            choices,
            request,
            focus,
            cancel_replace: cx.focus_handle(),
            confirm_replace: cx.focus_handle(),
            all_entries: vec![],
            entries: vec![],
            selected: Default::default(),
            sort: Sort::Name,
            descending: false,
            scroll: Default::default(),
            sections,
            sidebar_scroll: ScrollHandle::new(),
            thumbnails: Default::default(),
            hidden: false,
            name,
            location,
            search,
            new_folder,
            error: None,
            replace: None,
            loaded: false,
            generation: 0,
        };
        cx.spawn_in(w, async move |view, cx| {
            let drives = cx
                .background_executor()
                .spawn(async { amplefile_platform::drives() })
                .await;
            if let Ok(rows) = drives {
                let _ = view.update_in(cx, |this, _, cx| {
                    this.sidebar.set_drives(rows);
                    cx.notify();
                });
            }
        })
        .detach();
        dialog.list(None, w, cx);
        dialog
    }

    fn is_recents(&self) -> bool {
        self.location_kind == PickerLocation::Recents
    }

    fn shows_recents(&self) -> bool {
        self.request.mode == Mode::Open && !self.request.directory && self.state_root.is_some()
    }

    fn columns(&self, window: &Window) -> usize {
        if self.view_mode == ViewMode::List || self.is_recents() {
            return 1;
        }
        let content_width =
            (window.viewport_size().width - FILE_PICKER_SIDEBAR_WIDTH).max(gpui::Pixels::ZERO);
        FileTile::columns(content_width)
    }

    fn toggle_section(&mut self, section: SidebarSection, cx: &mut Context<Self>) {
        if !self.sidebar.folded.remove(&section) {
            self.sidebar.folded.insert(section);
        }
        cx.notify();
    }

    fn clear_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.search.read(cx).value().is_empty() {
            self.search
                .update(cx, |input, cx| input.set_value("", w, cx));
            self.apply_filter_and_sort_cx(cx);
            cx.notify();
        }
    }

    fn apply_filter_and_sort_cx(&mut self, cx: &gpui::App) {
        let query = self.search.read(cx).value().to_string();
        let mut visible = listing::filter_entries(&self.all_entries, &query);
        self.sort.apply(&mut visible, self.descending);
        self.entries = visible;
        self.selected.retain_visible(&self.entries);
    }

    fn navigate_path(
        &mut self,
        path: PathBuf,
        push_history: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match listing::resolve(path, self.request.directory) {
            Ok((folder, target_file)) => {
                let next = PickerLocation::Folder(folder.clone());
                if push_history && self.location_kind != next {
                    self.back.push(self.location_kind.clone());
                    self.forward.clear();
                }
                self.location_kind = next;
                self.folder = folder;
                self.creating_folder = false;
                self.editing_location = false;
                self.location.update(cx, |input, cx| {
                    input.set_value(self.folder.display().to_string(), w, cx);
                });
                self.search
                    .update(cx, |input, cx| input.set_value("", w, cx));
                self.list(target_file, w, cx);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn open_recents(&mut self, push_history: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.shows_recents() {
            return;
        }
        if push_history && self.location_kind != PickerLocation::Recents {
            self.back.push(self.location_kind.clone());
            self.forward.clear();
        }
        self.location_kind = PickerLocation::Recents;
        self.creating_folder = false;
        self.editing_location = false;
        self.sort = Sort::Modified;
        self.descending = true;
        self.search
            .update(cx, |input, cx| input.set_value("", w, cx));
        self.list(None, w, cx);
    }

    fn navigate_location(
        &mut self,
        target: PickerLocation,
        push_history: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            PickerLocation::Folder(path) => self.navigate_path(path, push_history, w, cx),
            PickerLocation::Recents => self.open_recents(push_history, w, cx),
        }
    }

    fn go_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.back.pop() {
            self.forward.push(self.location_kind.clone());
            self.navigate_location(previous, false, w, cx);
        }
    }

    fn go_forward(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(next) = self.forward.pop() {
            self.back.push(self.location_kind.clone());
            self.navigate_location(next, false, w, cx);
        }
    }

    fn begin_edit_location(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editing_location = true;
        self.creating_folder = false;
        self.location.update(cx, |input, cx| {
            input.set_value(self.folder.display().to_string(), w, cx);
            input.focus(w, cx);
        });
        self.location
            .read(cx)
            .focus_handle(cx)
            .dispatch_action(&SelectAll, w, cx);
        cx.notify();
    }

    fn begin_new_folder(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.is_recents() {
            return;
        }
        self.creating_folder = true;
        self.editing_location = false;
        self.error = None;
        self.new_folder.update(cx, |input, cx| {
            input.set_value("", w, cx);
            input.focus(w, cx);
        });
        cx.notify();
    }

    fn cancel_new_folder(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.creating_folder = false;
        self.error = None;
        self.focus.focus(w);
        cx.notify();
    }

    fn confirm_new_folder(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_folder.read(cx).value().to_string();
        match listing::create_folder(&self.folder, &name) {
            Ok(created) => {
                self.creating_folder = false;
                self.error = None;
                self.navigate_path(created, true, w, cx);
                self.focus.focus(w);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn list(&mut self, selection: Option<PathBuf>, w: &Window, cx: &mut Context<Self>) {
        self.selected = Default::default();
        self.replace = None;
        self.error = None;
        self.all_entries.clear();
        self.entries.clear();
        self.loaded = false;
        self.generation += 1;
        let generation = self.generation;
        let location = self.location_kind.clone();
        let state = self.state_root.clone();
        let standard_roots = self.sidebar.standard_roots.clone();
        let (request, hidden, filter) = (self.request.clone(), self.hidden, self.filter);
        cx.spawn_in(w, async move |view, cx| {
            let entries = cx
                .background_executor()
                .spawn(async move {
                    match location {
                        PickerLocation::Folder(folder) => {
                            listing::read(&folder, &request, filter, hidden)
                        }
                        PickerLocation::Recents => {
                            let Some(state) = state else {
                                return Ok(Vec::new());
                            };
                            listing::read_recents(&state, &standard_roots, &request, filter, hidden)
                        }
                    }
                })
                .await;
            let _ = view.update_in(cx, |this, w, cx| {
                if this.generation != generation {
                    return;
                }
                match entries {
                    Ok(entries) => {
                        this.all_entries = entries;
                        this.apply_filter_and_sort_cx(cx);
                        this.loaded = true;
                        if let Some(i) = selection
                            .and_then(|path| this.entries.iter().position(|e| e.path == path))
                        {
                            this.choose(i, false, false, w, cx);
                        } else if !this.entries.is_empty() {
                            this.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
                        }
                    }
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn choose(
        &mut self,
        i: usize,
        extend: bool,
        toggle: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<&FileEntry> {
        let entry =
            self.selected
                .choose(&self.entries, i, self.request.multiple, extend, toggle)?;
        if self.request.mode == Mode::Save && entry.kind == EntryKind::File {
            self.name
                .update(cx, |input, cx| input.set_value(entry.name.clone(), w, cx));
        }
        self.error = None;
        cx.notify();
        Some(entry)
    }

    fn can_accept(&self, cx: &gpui::App) -> bool {
        self.loaded
            && match self.request.mode {
                Mode::Save => !self.is_recents() && !self.name.read(cx).value().is_empty(),
                _ if self.request.directory => !self.is_recents(),
                _ => {
                    !self.selected.paths.is_empty()
                        && !self.entries.iter().any(|e| {
                            e.kind == EntryKind::Folder && self.selected.paths.contains(&e.path)
                        })
                }
            }
    }

    fn accept(&mut self, replace: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_accept(cx) {
            return;
        }
        let name = self.name.read(cx).value().to_string();
        if self.request.mode == Mode::Save {
            let target = match self.request.save_target(&self.folder, &name) {
                Ok(target) => target,
                Err(error) => {
                    self.error = Some(error.to_string());
                    cx.notify();
                    return;
                }
            };
            if target.is_file() && (!replace || self.replace.as_ref() != Some(&target)) {
                self.replace = Some(target);
                self.cancel_replace.focus(w);
                cx.notify();
                return;
            }
        }
        let chosen_entries: Vec<&FileEntry> = self
            .entries
            .iter()
            .filter(|entry| self.selected.paths.contains(&entry.path))
            .collect();
        let selection = Selection {
            folder: self.folder.clone(),
            names: if self.is_recents() {
                Vec::new()
            } else {
                chosen_entries
                    .iter()
                    .map(|entry| entry.name.clone())
                    .collect()
            },
            paths: if self.is_recents() {
                chosen_entries
                    .iter()
                    .map(|entry| entry.path.clone())
                    .collect()
            } else {
                Vec::new()
            },
            save_name: name,
            filter: self.filter,
            choices: self
                .request
                .choices
                .iter()
                .zip(&self.choices)
                .map(|((id, _, _, _), value)| (id.clone(), value.clone()))
                .collect(),
        };
        match self.request.accept(selection) {
            Ok(()) => w.remove_window(),
            Err(error) => {
                self.error = Some(error.to_string());
                self.replace = None;
                cx.notify();
            }
        }
    }

    fn dismiss_replace(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.replace = None;
        self.name.update(cx, |input, cx| input.focus(w, cx));
        cx.notify();
    }

    fn escape(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            if self.creating_folder {
                self.cancel_new_folder(w, cx);
            } else if self.editing_location {
                self.editing_location = false;
                self.focus.focus(w);
                cx.notify();
            } else if !self.search.read(cx).value().is_empty() {
                self.search
                    .update(cx, |input, cx| input.set_value("", w, cx));
                self.apply_filter_and_sort_cx(cx);
                self.focus.focus(w);
                cx.notify();
            } else if !self.dropdowns.dismiss(cx) {
                w.remove_window();
            }
            w.prevent_default();
            cx.stop_propagation();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let stroke = &event.keystroke;
        if self.replace.is_some() {
            match stroke.key.as_str() {
                "escape" => self.dismiss_replace(w, cx),
                "tab" => {
                    if self.cancel_replace.is_focused(w) {
                        self.confirm_replace.focus(w);
                    } else {
                        self.cancel_replace.focus(w);
                    }
                }
                _ => return,
            }
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        match stroke.key.as_str() {
            "l" if stroke.modifiers.control => {
                self.begin_edit_location(w, cx);
            }
            "f" if stroke.modifiers.control => {
                self.search.update(cx, |input, cx| input.focus(w, cx));
                self.search
                    .read(cx)
                    .focus_handle(cx)
                    .dispatch_action(&SelectAll, w, cx);
            }
            "n" if stroke.modifiers.control && stroke.modifiers.shift => {
                self.begin_new_folder(w, cx);
            }
            "h" if stroke.modifiers.control => {
                self.hidden = !self.hidden;
                self.list(None, w, cx);
            }
            "left" if stroke.modifiers.alt => {
                self.go_back(w, cx);
            }
            "right" if stroke.modifiers.alt => {
                self.go_forward(w, cx);
            }
            "up" if stroke.modifiers.alt => {
                if !self.is_recents()
                    && let Some(parent) = self.folder.parent()
                {
                    self.navigate_path(parent.to_owned(), true, w, cx);
                }
            }
            _ if self.focus.is_focused(w) => {
                if !self.list_key(event, w, cx) {
                    return;
                }
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    fn list_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let stroke = &event.keystroke;
        let current = self.selected.cursor_index(&self.entries);
        let last = self.entries.len().saturating_sub(1);
        let cols = self.columns(w);
        let target = match stroke.key.as_str() {
            "up" => Some(current.unwrap_or(0).saturating_sub(cols)),
            "down" => Some(current.map_or(0, |i| (i + cols).min(last))),
            "left" if cols > 1 => Some(current.unwrap_or(0).saturating_sub(1)),
            "right" if cols > 1 => Some(current.map_or(0, |i| (i + 1).min(last))),
            "home" => Some(0),
            "end" => Some(last),
            "space" => {
                if let Some(i) = current {
                    self.choose(i, false, self.request.multiple, w, cx);
                }
                None
            }
            "enter" => {
                let folder = current
                    .and_then(|i| self.entries.get(i))
                    .filter(|entry| entry.kind == EntryKind::Folder);
                if let Some(folder) =
                    folder.filter(|_| !self.request.directory || !stroke.modifiers.control)
                {
                    self.navigate_path(folder.path.clone(), true, w, cx);
                } else {
                    self.accept(false, w, cx);
                }
                None
            }
            "backspace" => {
                if !self.is_recents()
                    && let Some(parent) = self.folder.parent()
                {
                    self.navigate_path(parent.to_owned(), true, w, cx);
                }
                None
            }
            "a" if stroke.modifiers.control && self.request.multiple => {
                self.selected.paths = self
                    .entries
                    .iter()
                    .filter(|entry| self.request.directory || entry.kind == EntryKind::File)
                    .map(|entry| entry.path.clone())
                    .collect();
                cx.notify();
                None
            }
            _ if !stroke.modifiers.control
                && !stroke.modifiers.alt
                && !stroke.modifiers.platform =>
            {
                let Some(text) = stroke
                    .key_char
                    .as_deref()
                    .filter(|text| text.chars().count() == 1)
                else {
                    return false;
                };
                self.selected
                    .match_prefix(&self.entries, text, Instant::now())
            }
            _ => return false,
        };
        if let Some(index) = target.filter(|&i| i < self.entries.len()) {
            self.choose(index, stroke.modifiers.shift, false, w, cx);
            self.scroll.scroll_to_item(
                index / cols,
                if current.is_some_and(|old| index < old) {
                    ScrollStrategy::Top
                } else {
                    ScrollStrategy::Bottom
                },
            );
        }
        true
    }
}

pub fn run() {
    let (connection, events) = match picker::start() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("File picker: {error}");
            return;
        }
    };
    Application::new()
        .with_assets(crate::assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            crate::menus::bind_keys(cx);
            if let Ok(state) = amplefile_core::state_root() {
                appearance::load(&state, cx);
            } else {
                appearance::load_system(cx);
            }
            cx.spawn(async move |cx| {
                let _connection = connection;
                let mut windows = HashMap::new();
                loop {
                    let event = if windows.is_empty() {
                        let wait = cx.background_executor().timer(Duration::from_secs(2));
                        let mut wait = std::pin::pin!(wait);
                        let mut request = std::pin::pin!(events.recv());
                        poll_fn(|cx| match request.as_mut().poll(cx) {
                            Poll::Ready(event) => Poll::Ready(event.ok()),
                            Poll::Pending => wait.as_mut().poll(cx).map(|_| None),
                        })
                        .await
                    } else {
                        events.recv().await.ok()
                    };
                    let Some(event) = event else {
                        let _ = cx.update(|cx| cx.quit());
                        break;
                    };
                    let _ = cx.update(|cx| match event {
                        Event::Open(request) => {
                            let id = request.id.clone();
                            let failure = request.clone();
                            let x11_parent = (cx.compositor_name() == "X11")
                                .then(|| {
                                    picker_parent::X11Parent::watch(
                                        &request.parent_window,
                                        request.modal,
                                    )
                                })
                                .flatten();
                            let options = WindowOptions {
                                app_id: Some(picker_parent::APP_ID.into()),
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(FILE_PICKER_WIDTH, FILE_PICKER_HEIGHT),
                                    cx,
                                ))),
                                ..Default::default()
                            };
                            match cx.open_window(options, move |w, cx| {
                                w.set_window_title(&request.title);
                                let view =
                                    cx.new(|cx| Dialog::new((*request).clone(), x11_parent, w, cx));
                                cx.new(|cx| Root::new(view, w, cx))
                            }) {
                                Ok(handle) => {
                                    windows.insert(id, handle);
                                    cx.activate(true);
                                }
                                Err(_) => failure.fail(),
                            }
                        }
                        Event::Close(id) => {
                            if let Some(window) = windows.remove(&id) {
                                let _ = window.update(cx, |_, w, _| w.remove_window());
                            }
                        }
                    });
                }
            })
            .detach();
        });
}
