//! A portal request owns its own GPUI window and selection. Closing the window
//! settles that request. All file access remains with the application that
//! receives the selected URIs.
#[path = "picker_parent.rs"]
mod picker_parent;
use crate::appearance::theme::Color;
use crate::controls::Button;
use crate::controls::ControlFeedback;
use amplefile_platform::linux_file_manager::picker::{self, Event, Mode, Request, Selection};
use gpui::{
    Application, Bounds, Context, Entity, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    size, uniform_list,
};
use gpui_component::{
    Root,
    input::{Input, InputEvent, InputState},
};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::PathBuf,
};

struct Dialog {
    _parent: Option<picker_parent::WaylandParent>,
    focus: gpui::FocusHandle,
    request: Request,
    folder: PathBuf,
    entries: Vec<(String, bool)>,
    selected: BTreeSet<String>,
    filter: usize,
    choices: Vec<String>,
    hidden: bool,
    name: Entity<InputState>,
    location: Entity<InputState>,
    error: String,
    replace: Option<PathBuf>,
    generation: u64,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        self.request.cancel();
    }
}
impl Dialog {
    fn new(r: Request, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("Filename")
                .default_value(r.name.clone())
        });
        let location = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("Folder")
                .default_value(r.folder.display().to_string())
        });
        cx.subscribe_in(&location, w, |this, _, event, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let folder = PathBuf::from(this.location.read(cx).value().to_string());
                this.navigate(folder, w, cx);
            }
        })
        .detach();
        cx.subscribe_in(&name, w, |this, _, event, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.accept(w, cx);
            } else {
                this.replace = None;
            }
        })
        .detach();
        let choices = r
            .choices
            .iter()
            .map(|(_, _, opts, default)| {
                if opts.is_empty() {
                    if default == "true" {
                        "true".into()
                    } else {
                        "false".into()
                    }
                } else {
                    opts.iter()
                        .find(|(v, _)| v == default)
                        .or(opts.first())
                        .map(|v| v.0.clone())
                        .unwrap_or_default()
                }
            })
            .collect();
        let focus = cx.focus_handle();
        focus.focus(w);
        let parent = match cx.compositor_name() {
            "Wayland" => picker_parent::WaylandParent::attach(w, &r.parent_window),
            "X11" => {
                picker_parent::x11(w, &r.parent_window);
                None
            }
            _ => None,
        };
        let mut dialog = Self {
            _parent: parent,
            focus,
            folder: r.folder.clone(),
            filter: r.filter,
            choices,
            request: r,
            entries: vec![],
            selected: BTreeSet::new(),
            hidden: false,
            name,
            location,
            error: String::new(),
            replace: None,
            generation: 0,
        };
        dialog.list(cx);
        dialog
    }
    fn navigate(&mut self, p: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        let next = p.canonicalize().ok().filter(|p| p.is_dir());
        let Some(folder) = next else {
            self.error = "Choose an existing folder.".into();
            cx.notify();
            return;
        };
        self.folder = folder;
        self.location.update(cx, |i, cx| {
            i.set_value(self.folder.display().to_string(), w, cx)
        });
        self.list(cx);
    }
    fn list(&mut self, cx: &mut Context<Self>) {
        self.selected.clear();
        self.replace = None;
        self.error.clear();
        self.entries.clear();
        self.generation += 1;
        let generation = self.generation;
        let folder = self.folder.clone();
        let r = self.request.clone();
        let hidden = self.hidden;
        let filter = self.filter;
        cx.spawn(async move |view, cx| {
            let entries = cx
                .background_executor()
                .spawn(async move {
                    let mut out = vec![];
                    for entry in fs::read_dir(folder)? {
                        let Ok(entry) = entry else {
                            continue;
                        };
                        let Ok(name) = entry.file_name().into_string() else {
                            continue;
                        };
                        if matches!(name.as_str(), ".amplefile" | ".pi")
                            || (!hidden && name.starts_with('.'))
                        {
                            continue;
                        }
                        let Ok(info) = fs::metadata(entry.path()) else {
                            continue;
                        };
                        if info.is_dir()
                            || (info.is_file() && !r.directory && r.matches(&name, filter))
                        {
                            out.push((name, info.is_dir()));
                        }
                    }
                    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                    std::io::Result::Ok(out)
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.generation == generation {
                    match entries {
                        Ok(v) => this.entries = v,
                        Err(e) => this.error = e.to_string(),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn accept(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        if matches!(self.request.mode, Mode::Save) {
            let target = self.folder.join(&name);
            if target.is_file() && self.replace.as_ref() != Some(&target) {
                self.replace = Some(target);
                self.error = format!("“{name}” already exists. Replace it?");
                cx.notify();
                return;
            }
        }
        let s = Selection {
            folder: self.folder.clone(),
            names: self.selected.iter().cloned().collect(),
            save_name: name,
            filter: self.filter,
            choices: self
                .request
                .choices
                .iter()
                .zip(&self.choices)
                .map(|((id, _, _, _), v)| (id.clone(), v.clone()))
                .collect(),
        };
        match self.request.accept(s) {
            Ok(()) => w.remove_window(),
            Err(e) => {
                self.error = e.to_string();
                cx.notify();
            }
        }
    }
}
impl Render for Dialog {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let list = uniform_list(
            "picker-files",
            self.entries.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let (name, dir) = this.entries[i].clone();
                        let chosen = this.selected.contains(&name);
                        div()
                            .id(("file", i))
                            .h(px(30.))
                            .px_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded_sm()
                            .map(|d| if chosen { d.filled_feedback(crate::appearance::rgb(Color::SelectedOutline)) } else { d.control_feedback() })
                            .child(if dir { "▸" } else { " " })
                            .child(name.clone())
                            .on_click(cx.listener(move |this, e: &gpui::ClickEvent, w, cx| {
                                if dir && e.click_count() > 1 {
                                    this.navigate(this.folder.join(&name), w, cx);
                                    return;
                                }
                                if matches!(this.request.mode, Mode::Save) && !dir {
                                    this.name
                                        .update(cx, |v, cx| v.set_value(name.clone(), w, cx));
                                }
                                if !this.request.multiple
                                    || !e.modifiers().control && !e.modifiers().platform
                                {
                                    this.selected.clear();
                                }
                                if !this.selected.insert(name.clone()) {
                                    this.selected.remove(&name);
                                }
                                this.replace = None;
                                this.error.clear();
                                if !dir && e.click_count() > 1 {
                                    this.accept(w, cx);
                                } else {
                                    cx.notify();
                                }
                            }))
                    })
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0();
        let mut body = div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    w.remove_window();
                    cx.stop_propagation();
                    return;
                }
                if !this.focus.is_focused(w) {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "enter" => {
                        if !this.request.directory
                            && let Some(path) =
                                this.selected.iter().next().map(|s| this.folder.join(s))
                            && path.is_dir()
                        {
                            this.navigate(path, w, cx);
                        } else {
                            this.accept(w, cx);
                        }
                    }
                    "up" | "down" if !this.entries.is_empty() => {
                        let index = this
                            .selected
                            .iter()
                            .next()
                            .and_then(|s| this.entries.iter().position(|v| &v.0 == s));
                        let i = if e.keystroke.key == "up" {
                            index.unwrap_or(0).saturating_sub(1)
                        } else {
                            index.map_or(0, |i| (i + 1).min(this.entries.len() - 1))
                        };
                        this.selected.clear();
                        this.selected.insert(this.entries[i].0.clone());
                        cx.notify();
                    }
                    "backspace" => {
                        if let Some(p) = this.folder.parent() {
                            this.navigate(p.to_owned(), w, cx);
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(crate::appearance::rgb(Color::Window))
            .text_color(crate::appearance::rgb(Color::Text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Button::new("parent").label("Up").on_click(cx.listener(
                        |this, _, w, cx| {
                            if let Some(p) = this.folder.parent() {
                                this.navigate(p.into(), w, cx);
                            }
                        },
                    )))
                    .child(Input::new(&self.location).flex_1())
                    .child(
                        Button::new("hidden")
                            .label(if self.hidden {
                                "Hide Hidden Files"
                            } else {
                                "Show Hidden Files"
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hidden = !this.hidden;
                                this.list(cx);
                            })),
                    ),
            )
            .child(list);
        if matches!(self.request.mode, Mode::Save) {
            body = body.child(Input::new(&self.name));
        }
        if !self.request.filters.is_empty() {
            let label = self.request.filters[self.filter].0.clone();
            body = body.child(Button::new("filter").label(label).on_click(cx.listener(
                |this, _, _, cx| {
                    this.filter = (this.filter + 1) % this.request.filters.len();
                    this.list(cx);
                },
            )));
        }
        for (i, (_, label, items, _)) in self.request.choices.iter().enumerate() {
            let value = items
                .iter()
                .find(|v| v.0 == self.choices[i])
                .map(|v| v.1.as_str())
                .unwrap_or(&self.choices[i]);
            body = body.child(
                Button::new(("choice", i))
                    .label(format!("{label}  {value}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let opts = &this.request.choices[i].2;
                        this.choices[i] = if opts.is_empty() {
                            (this.choices[i] != "true").to_string()
                        } else {
                            let index = opts
                                .iter()
                                .position(|v| v.0 == this.choices[i])
                                .unwrap_or(0);
                            opts[(index + 1) % opts.len()].0.clone()
                        };
                        cx.notify();
                    })),
            );
        }
        body.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(self.error.clone()))
                .child(
                    Button::new("cancel")
                        .label("Cancel")
                        .on_click(|_, w, _| w.remove_window()),
                )
                .child(
                    Button::new("accept")
                        .primary()
                        .label(if self.replace.is_some() {
                            "Replace".into()
                        } else {
                            self.request.accept_label.clone()
                        })
                        .on_click(move |_, w, cx| view.update(cx, |v, cx| v.accept(w, cx))),
                ),
        )
    }
}
pub fn run() {
    let (connection, events) = match picker::start() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("File picker: {e}");
            return;
        }
    };
    Application::new()
        .with_assets(crate::assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            cx.spawn(async move |cx| {
                let _connection = connection;
                let mut windows = HashMap::new();
                while let Ok(event) = events.recv().await {
                    let _ = cx.update(|cx| match event {
                        Event::Open(r) => {
                            let id = r.id.clone();
                            let title = r.title.clone();
                            let opts = WindowOptions {
                                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                    None,
                                    size(px(760.), px(520.)),
                                    cx,
                                ))),
                                ..Default::default()
                            };
                            let cancel = r.clone();
                            match cx.open_window(opts, move |w, cx| {
                                w.set_window_title(&title);
                                let view = cx.new(|cx| Dialog::new((*r).clone(), w, cx));
                                cx.new(|cx| Root::new(view, w, cx))
                            }) {
                                Ok(handle) => {
                                    windows.insert(id, handle);
                                    cx.activate(true);
                                }
                                Err(_) => cancel.cancel(),
                            }
                        }
                        Event::Close(id) => {
                            if let Some(win) = windows.remove(&id) {
                                let _ = win.update(cx, |_, w, _| w.remove_window());
                            }
                        }
                    });
                }
            })
            .detach();
        });
}
