//! Each XDG FileChooser request owns a window, a listing and a selection.
//! The application that receives the selected URIs performs the file writes.
#[path = "linux_picker/listing.rs"]
mod listing;
#[path = "picker_parent.rs"]
mod picker_parent;
pub(crate) use picker_parent::{X11Window, active_x11_identifier};
#[path = "linux_picker/view.rs"]
mod view;

use crate::{appearance, places::Sort, semantics};
use amplefile_core::{EntryKind, FileEntry};
use amplefile_desktop::ui::tokens::{FILE_PICKER_HEIGHT, FILE_PICKER_WIDTH};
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
    collections::HashMap,
    future::{Future, poll_fn},
    path::PathBuf,
    rc::Rc,
    task::Poll,
    time::{Duration, Instant},
};

struct Place {
    label: String,
    path: PathBuf,
}

fn places() -> [(&'static str, Vec<Place>); 2] {
    let mut standard = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let mut configured = amplefile_platform::linux_user_directories(&home);
        standard.push(Place {
            label: "Home".into(),
            path: home.clone(),
        });
        for (label, key) in [
            ("Desktop", "desktop"),
            ("Documents", "documents"),
            ("Downloads", "downloads"),
            ("Pictures", "pictures"),
            ("Music", "music"),
            ("Videos", "videos"),
        ] {
            let path = configured.remove(key).unwrap_or_else(|| home.join(label));
            if path != home && path.is_dir() {
                standard.push(Place {
                    label: label.into(),
                    path,
                });
            }
        }
    }
    standard.push(Place {
        label: "Computer".into(),
        path: "/".into(),
    });
    let connected = amplefile_core::state_root()
        .and_then(|state| amplefile_core::Registry::load(&state))
        .map(|registry| {
            registry
                .folders()
                .iter()
                .map(|folder| Place {
                    label: folder.name.clone(),
                    path: folder.root.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    [("Places", standard), ("Connected Folders", connected)]
}

struct Dialog {
    accessibility: Rc<semantics::Surface>,
    _parent: Option<picker_parent::WaylandParent>,
    places: [(&'static str, Vec<Place>); 2],
    dropdowns: crate::menus::Dropdowns,
    focus: FocusHandle,
    cancel_replace: FocusHandle,
    confirm_replace: FocusHandle,
    request: Request,
    folder: PathBuf,
    entries: Vec<FileEntry>,
    selected: listing::Selection,
    sort: Sort,
    descending: bool,
    scroll: UniformListScrollHandle,
    sections: view::Sections,
    sidebar_scroll: ScrollHandle,
    filter: usize,
    choices: Vec<String>,
    hidden: bool,
    name: Entity<InputState>,
    location: Entity<InputState>,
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
        let name = cx.new(|cx| InputState::new(w, cx).default_value(request.name.clone()));
        let location =
            cx.new(|cx| InputState::new(w, cx).default_value(request.folder.display().to_string()));
        let sections = view::Sections::new(cx);
        cx.observe_self(|this, cx| {
            this.accessibility.invalidate();
            this.sections.invalidate(cx);
        })
        .detach();
        // The chooser's cached sections also depend on the shared appearance.
        cx.observe_global::<gpui_component::Theme>(|_, cx| cx.notify())
            .detach();
        cx.subscribe_in(&location, w, |this, _, event, w, cx| match event {
            InputEvent::PressEnter { .. } => this.navigate(
                PathBuf::from(this.location.read(cx).value().as_str()),
                w,
                cx,
            ),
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
        let mut dialog = Self {
            dropdowns: Default::default(),
            accessibility: semantics::Surface::new(request.title.clone(), w, cx),
            places: places(),
            _parent: parent,
            folder: request.folder.clone(),
            filter: request.filter,
            choices,
            request,
            focus,
            cancel_replace: cx.focus_handle(),
            confirm_replace: cx.focus_handle(),
            entries: vec![],
            selected: Default::default(),
            sort: Sort::Name,
            descending: false,
            scroll: Default::default(),
            sections,
            sidebar_scroll: ScrollHandle::new(),
            hidden: false,
            name,
            location,
            error: None,
            replace: None,
            loaded: false,
            generation: 0,
        };
        dialog.list(None, w, cx);
        dialog
    }

    fn navigate(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        match listing::resolve(path, self.request.directory) {
            Ok((folder, name)) => {
                self.folder = folder;
                self.location.update(cx, |input, cx| {
                    input.set_value(self.folder.display().to_string(), w, cx);
                });
                self.list(name, w, cx);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn list(&mut self, selection: Option<String>, w: &Window, cx: &mut Context<Self>) {
        self.selected = Default::default();
        self.replace = None;
        self.error = None;
        self.entries.clear();
        self.loaded = false;
        self.generation += 1;
        let generation = self.generation;
        let (folder, request, hidden, filter) = (
            self.folder.clone(),
            self.request.clone(),
            self.hidden,
            self.filter,
        );
        cx.spawn_in(w, async move |view, cx| {
            let entries = cx
                .background_executor()
                .spawn(async move { listing::read(&folder, &request, filter, hidden) })
                .await;
            let _ = view.update_in(cx, |this, w, cx| {
                if this.generation != generation {
                    return;
                }
                match entries {
                    Ok(entries) => {
                        this.entries = entries;
                        this.sort.apply(&mut this.entries, this.descending);
                        this.loaded = true;
                        if let Some(i) = selection
                            .and_then(|name| this.entries.iter().position(|e| e.name == name))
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
                Mode::Save => !self.name.read(cx).value().is_empty(),
                _ if self.request.directory => true,
                _ => {
                    !self.selected.names.is_empty()
                        && !self.entries.iter().any(|e| {
                            e.kind == EntryKind::Folder && self.selected.names.contains(&e.name)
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
        let selection = Selection {
            folder: self.folder.clone(),
            names: self
                .entries
                .iter()
                .filter(|entry| self.selected.names.contains(&entry.name))
                .map(|entry| entry.name.clone())
                .collect(),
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
            if !self.dropdowns.dismiss(cx) {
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
                self.location.update(cx, |input, cx| input.focus(w, cx));
                self.location
                    .read(cx)
                    .focus_handle(cx)
                    .dispatch_action(&SelectAll, w, cx);
            }
            "h" if stroke.modifiers.control => {
                self.hidden = !self.hidden;
                self.list(None, w, cx);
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
        let target = match stroke.key.as_str() {
            "up" => Some(current.unwrap_or(0).saturating_sub(1)),
            "down" => Some(current.map_or(0, |i| (i + 1).min(last))),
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
                    self.navigate(folder.path.clone(), w, cx);
                } else {
                    self.accept(false, w, cx);
                }
                None
            }
            "backspace" => {
                if let Some(parent) = self.folder.parent() {
                    self.navigate(parent.to_owned(), w, cx);
                }
                None
            }
            "a" if stroke.modifiers.control && self.request.multiple => {
                self.selected.names = self
                    .entries
                    .iter()
                    .filter(|entry| self.request.directory || entry.kind == EntryKind::File)
                    .map(|entry| entry.name.clone())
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
                index,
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
            appearance::load_system(cx);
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
