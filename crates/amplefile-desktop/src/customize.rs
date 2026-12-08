use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use amplefile_core::{
    RoleFields, SmartSearchMode, SmartSearchStatus, read_appearance, smart_search_status,
};
use amplefile_host::{AppearanceAct, FolderAct, HostClient, Surface, WindowAction};
use gpui::{FontWeight, div};
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::Value;

#[path = "customize_accessibility.rs"]
mod accessibility;
#[path = "customize_appearance.rs"]
mod appearance_controls;
#[path = "customize_icons.rs"]
mod icons;
#[path = "customize_search.rs"]
mod search;
#[path = "customize_worker.rs"]
mod worker;
use gpui_component::color_picker::ColorPickerState;
const INPUT_LABELS: [&str; 5] = [
    "Role Purpose",
    "Ask For",
    "Produces",
    "Accepts",
    "Worker Instructions",
];

struct Customize {
    access: accessibility::Tree,
    focus: FocusHandle,
    window: gpui::WindowId,
    folder: ConnectedFolder,
    state: PathBuf,
    inputs: [Entity<InputState>; 5],
    busy: bool,
    loaded: bool,
    notice: Option<String>,
    search_first: bool,
    scroll: gpui::ScrollHandle,
    search_details: bool,
    search_technical: bool,
    search: Option<SmartSearchStatus>,
    search_error: Option<String>,
    search_revision: u64,
    search_saving: bool,
    appearance: Value,
    icon_picker: icons::Picker,
    name: Entity<InputState>,
    name_error: Option<String>,
    name_save: FieldSave,
    color: Entity<ColorPickerState>,
    can_undo: bool,
    role_error: Option<String>,
    original_role: RoleFields,
    instructions: String,
    instructions_save: FieldSave,
    instructions_error: Option<String>,
    close_after_save: bool,
    models: worker::Models,
}

#[derive(Default, PartialEq, Eq)]
enum FieldSave {
    #[default]
    Pristine,
    Saving,
    Saved,
}

struct FolderChanged {
    state: PathBuf,
    id: String,
    name: Option<String>,
    style: Option<crate::folder_panel::FolderStyle>,
}
impl gpui::Global for FolderChanged {}

pub(super) fn observe(w: &Window, cx: &mut Context<FileManager>) {
    cx.observe_global_in::<FolderChanged>(w, |manager, w, cx| {
        let change = cx.global::<FolderChanged>();
        if manager.state != change.state {
            return;
        }
        if let Some(style) = &change.style {
            manager
                .extras
                .styles
                .insert(change.id.clone(), style.clone());
        }
        if let Some(name) = &change.name {
            let id = &change.id;
            for folder in manager
                .folders
                .iter_mut()
                .chain(manager.folder.iter_mut())
                .chain(manager.extras.chats.iter_mut().map(|row| &mut row.folder))
            {
                if &folder.id == id {
                    folder.name.clone_from(name);
                }
            }
            if manager.front_tab && !manager.agent {
                w.set_window_title(&format!("{} — AmpleFile", manager.place_name()));
            }
        }
        if cx.global::<FolderChanged>().name.is_some() {
            manager.refresh_item_info(cx);
        }
        manager.read_sidebar_chats(true, cx);
        cx.notify();
    })
    .detach();
}

impl Customize {
    fn escape(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.name.read(cx).focus_handle(cx).is_focused(w) && self.name_save != FieldSave::Saving
        {
            self.name_error = None;
            self.name.update(cx, |input, cx| {
                input.set_value(self.folder.name.clone(), w, cx)
            });
            self.focus.focus(w);
        } else if self.inputs[4].read(cx).focus_handle(cx).is_focused(w)
            && self.instructions_save != FieldSave::Saving
        {
            self.instructions_error = None;
            self.inputs[4].update(cx, |input, cx| {
                input.set_value(self.instructions.clone(), w, cx)
            });
            self.focus.focus(w);
        } else {
            self.close(w, cx);
        }
    }

    fn close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.owns(w) && self.request_close(w, cx) {
            w.remove_window();
        }
    }

    fn owns(&self, w: &Window) -> bool {
        w.window_handle().window_id() == self.window
    }

    fn request_close(&mut self, w: &Window, cx: &mut Context<Self>) -> bool {
        self.save_name(w, cx);
        self.save_instructions(w, cx);
        if self.busy || self.search_saving || self.models.saving {
            return false;
        }
        if self.name_save == FieldSave::Saving || self.instructions_save == FieldSave::Saving {
            self.close_after_save = true;
            return false;
        }
        self.name_error.is_none() && self.instructions_error.is_none()
    }

    fn close_if_saved(&mut self, w: &mut Window) {
        if self.owns(w)
            && self.close_after_save
            && self.name_save != FieldSave::Saving
            && self.instructions_save != FieldSave::Saving
        {
            self.close_after_save = false;
            if self.name_error.is_none() && self.instructions_error.is_none() {
                w.remove_window();
            }
        }
    }

    fn save_name(&mut self, w: &Window, cx: &mut Context<Self>) {
        if self.name_save == FieldSave::Saving {
            return;
        }
        let input = self.name.read(cx).value();
        let name = input.split_whitespace().collect::<Vec<_>>().join(" ");
        self.name_error = None;
        if name == self.folder.name {
            cx.notify();
            return;
        }
        if name.is_empty() {
            self.name_error = Some("Enter a Connected Folder name.".into());
            cx.notify();
            return;
        }
        let state = self.state.clone();
        let id = self.folder.id.clone();
        self.name_save = FieldSave::Saving;
        let work = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.act(
                Uuid::new_v4(),
                &id,
                FolderAct::RenameFolder(name.clone()),
                Surface::MainWindow,
            )?;
            Ok::<_, std::io::Error>(name)
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, w, cx| {
                view.name_save = FieldSave::Pristine;
                match result {
                    Ok(name) => {
                        view.folder.name = name.clone();
                        view.name
                            .update(cx, |input, cx| input.set_value(name.clone(), w, cx));
                        view.name_save = FieldSave::Saved;
                        cx.set_global(FolderChanged {
                            state: view.state.clone(),
                            id: view.folder.id.clone(),
                            name: Some(name),
                            style: None,
                        });
                    }
                    Err(error) => view.name_error = Some(error.to_string()),
                }
                view.close_if_saved(w);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn change_appearance(&mut self, act: AppearanceAct, w: &Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let id = self.folder.id.clone();
        let state = self.state.clone();
        let save = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.act(
                Uuid::new_v4(),
                &id,
                FolderAct::Appearance(act),
                Surface::MainWindow,
            )?;
            read_appearance(&state, &id)
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = save.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy = false;
                match result {
                    Ok(appearance) => {
                        let previous_icon = this.selected_icon();
                        this.appearance = appearance;
                        let icon = this.selected_icon();
                        if icon != previous_icon {
                            this.icon_picker.reveal_changed_icon(icon, cx);
                        }
                        this.notice = None;
                        this.can_undo = true;
                        let color = this.folder_style().color;
                        this.color
                            .update(cx, |picker, cx| picker.set_value(gpui::rgb(color), w, cx));
                        cx.set_global(FolderChanged {
                            state: this.state.clone(),
                            id: this.folder.id.clone(),
                            name: None,
                            style: Some(this.folder_style()),
                        });
                    }
                    Err(e) => this.notice = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn import(&mut self, w: &Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import Appearance".into()),
        });
        cx.spawn_in(w, async move |this, w| match paths.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update_in(w, |view, w, cx| {
                        view.change_appearance(AppearanceAct::Import(path), w, cx);
                    });
                }
            }
            Ok(Err(error)) => {
                let _ = this.update_in(w, |view, _, cx| {
                    view.notice = Some(format!("Couldn’t import appearance. {error}"));
                    cx.notify();
                });
            }
            _ => {}
        })
        .detach();
    }

    fn set_color(&mut self, color: u32, w: &Window, cx: &mut Context<Self>) {
        if self.folder_style().color == color {
            return;
        }
        self.change_appearance(
            AppearanceAct::Apply {
                proposal: None,
                color: Some(format!("#{color:06x}")),
                icon: None,
                banner_image: None,
            },
            w,
            cx,
        );
    }
    fn read(&mut self, w: &Window, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        let state = self.state.clone();
        let read = cx.background_executor().spawn(async move {
            let role = read_role_fields(&folder.root);
            let worker = amplefile_core::worker_instructions(&state, &folder.id)?;
            let appearance = read_appearance(&state, &folder.id)?;
            Ok::<_, std::io::Error>((role, worker, appearance))
        });
        cx.spawn_in(w, async move |this, w| {
            let result = read.await;
            let _ = this.update_in(w, |this, w, cx| {
                match result {
                    Ok((role, worker, appearance)) => {
                        this.appearance = appearance;
                        let icon = this.selected_icon();
                        this.icon_picker.reveal(icon, w, cx);
                        let color = this.folder_style().color;
                        this.color
                            .update(cx, |picker, cx| picker.set_value(gpui::rgb(color), w, cx));
                        this.instructions.clone_from(&worker);
                        this.inputs[4].update(cx, |input, cx| input.set_value(worker, w, cx));
                        this.show_role(role, w, cx);
                        this.loaded = true;
                    }
                    Err(e) => this.notice = Some(e.to_string()),
                }
                this.busy = false;
                cx.notify()
            });
        })
        .detach()
    }
    fn show_role(
        &mut self,
        result: std::io::Result<RoleFields>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.role_error = result.as_ref().err().map(ToString::to_string);
        if let Ok(role) = result {
            self.original_role = role.clone();
            let values = [
                role.purpose.unwrap_or_default(),
                role.ask_for.unwrap_or_default().join("\n"),
                role.produces.unwrap_or_default().join("\n"),
                role.accepts.unwrap_or_default().join("\n"),
            ];
            for (input, value) in self.inputs.iter().zip(values) {
                input.update(cx, |s, cx| s.set_value(value, w, cx));
            }
        }
    }

    fn retry_role(&mut self, w: &Window, cx: &mut Context<Self>) {
        let root = self.folder.root.clone();
        let work = cx
            .background_executor()
            .spawn(async move { read_role_fields(&root) });
        cx.spawn_in(w, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, w, cx| {
                view.show_role(result, w, cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn save_role(&mut self, w: &Window, cx: &mut Context<Self>) {
        if self.busy || !self.loaded || self.role_error.is_some() {
            return;
        }
        let text = |i: usize| self.inputs[i].read(cx).value().trim().to_string();
        let lines = |i: usize| {
            let v: Vec<_> = text(i)
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            (!v.is_empty()).then_some(v)
        };
        let purpose = text(0);
        let fields = RoleFields {
            purpose: Some(purpose),
            ask_for: Some(lines(1).unwrap_or_default()),
            produces: Some(lines(2).unwrap_or_default()),
            accepts: Some(lines(3).unwrap_or_default()),
        };
        let act = FolderAct::RoleEdit {
            original: self.original_role.clone(),
            fields,
        };
        self.busy = true;
        self.notice = None;
        let id = self.folder.id.clone();
        let state = self.state.clone();
        let save = cx.background_executor().spawn(async move {
            let mut result =
                HostClient::connect(&state)?.act(Uuid::new_v4(), &id, act, Surface::MainWindow)?;
            let role: Option<amplefile_core::Role> = serde_json::from_value(result["role"].take())?;
            Ok::<_, std::io::Error>(role.map(|role| role.fields).unwrap_or_default())
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = save.await;
            let _ = this.update_in(cx, |this, w, cx| {
                this.busy = false;
                match result {
                    Ok(fields) => this.show_role(Ok(fields), w, cx),
                    Err(error) => this.notice = Some(error.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
impl Render for Customize {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::semantics::{self, Description};
        use accesskit::Role;
        use gpui_component::Disableable as _;
        let frame = div()
            .id("customize")
            .key_context("FileDialog")
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &crate::tabs::CloseTab, w, cx| view.close(w, cx)))
            .on_action(cx.listener(|view, _: &crate::dialog::Dismiss, w, cx| view.escape(w, cx)))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(7.))
            .p(px(18.))
            .bg(rgb(Color::Window))
            .text_color(rgb(Color::Text))
            .text_size(px(13.))
            .child(
                div()
                    .relative()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(17.))
                    .child("Customize Connected Folder")
                    .child(
                        Button::new("close-customize")
                            .absolute()
                            .right_0()
                            .top_0()
                            .size(px(22.))
                            .ghost()
                            .tooltip("Close Customize Connected Folder")
                            .label("×")
                            .on_click(cx.listener(|view, _, w, cx| view.close(w, cx))),
                    ),
            )
            .child(self.identity(cx));
        if !self.loaded {
            let frame = frame.child(self.notice.clone().unwrap_or_else(|| "Loading…".into()));
            return self.access.wrap(self, frame, w, cx);
        }
        let mut body = div()
            .id("customize-sections")
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(14.))
            .child(self.icon_picker.render(self, cx))
            .child(self.color_section(cx));
        if self.search_first && (self.search.is_some() || self.search_error.is_some()) {
            self.search_first = false;
            let scroll = self.scroll.clone();
            w.on_next_frame(move |w, _| {
                scroll.scroll_to_bottom();
                w.refresh();
            });
        }
        body = body.child(self.worker_section(cx));
        let mut role = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Role"));
        if let Some(error) = &self.role_error {
            let message = format!("Couldn’t load Role. {error}");
            role = role
                .child(Description::new("role-error", Role::Alert, message.clone()).wrap(message))
                .child(
                    Button::new("retry-role")
                        .label("Try Again")
                        .accessible()
                        .on_click(cx.listener(|view, _, w, cx| view.retry_role(w, cx))),
                );
        } else {
            for (i, label) in INPUT_LABELS[..4].iter().enumerate() {
                role = role.child(*label).child(
                    semantics::input(
                        ("role-field", i),
                        *label,
                        &self.inputs[i],
                        cx,
                        Input::new(&self.inputs[i]).w_full().disabled(self.busy),
                    )
                    .properties(|node| {
                        if self.busy {
                            node.set_disabled()
                        }
                    }),
                );
            }
            role = role.child(
                Button::new("save-role")
                    .label("Save Role")
                    .accessible()
                    .disabled(self.busy)
                    .on_click(cx.listener(|view, _, w, cx| view.save_role(w, cx))),
            );
        }
        body = body.child(Description::new("role-editor", Role::Group, "Role").wrap(role));
        let frame = frame.children(self.notice.clone());
        self.access.wrap(
            self,
            frame.child(body.child(self.search_section(cx))),
            w,
            cx,
        )
    }
}
pub fn open(folder: ConnectedFolder, state: PathBuf, cx: &mut App) {
    open_window(folder, state, false, cx);
}
pub fn open_search(folder: ConnectedFolder, state: PathBuf, cx: &mut App) {
    open_window(folder, state, true, cx);
}
fn open_window(folder: ConnectedFolder, state: PathBuf, search_first: bool, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(510.), px(660.)),
            cx,
        ))),
        ..Default::default()
    };
    if let Err(e) = cx.open_window(options, move |w, cx| {
        w.set_window_title("Customize Connected Folder");
        let view = cx.new(|cx| {
            let focus = cx.focus_handle();
            focus.focus(w);
            let initial_name = folder.name.clone();
            let name = cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(initial_name)
                    .validate(|text, _| text.encode_utf16().count() <= 80)
            });
            cx.subscribe_in(
                &name,
                w,
                |s: &mut Customize, field, event, w, cx| match event {
                    InputEvent::Blur | InputEvent::PressEnter { .. } => s.save_name(w, cx),
                    InputEvent::Change
                        if s.name_save != FieldSave::Saving
                            && field.read(cx).value().as_str() != s.folder.name =>
                    {
                        s.name_save = FieldSave::Pristine;
                        s.name_error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            )
            .detach();
            let mut view = Customize {
                access: accessibility::Tree::new(w, cx),
                focus,
                window: w.window_handle().window_id(),
                folder,
                state,
                inputs: std::array::from_fn(|index| {
                    cx.new(|cx| {
                        if index == 0 {
                            InputState::new(w, cx)
                        } else {
                            InputState::new(w, cx).multi_line(true).rows(if index == 4 {
                                3
                            } else {
                                2
                            })
                        }
                    })
                }),
                busy: true,
                loaded: false,
                notice: None,
                search_first,
                scroll: gpui::ScrollHandle::new(),
                search_details: false,
                search_technical: false,
                search: None,
                search_error: None,
                search_revision: 0,
                search_saving: false,
                appearance: Value::Null,
                icon_picker: icons::Picker::new(w, cx),
                name,
                name_error: None,
                name_save: FieldSave::Pristine,
                color: appearance_controls::color_picker(w, cx),
                can_undo: false,
                role_error: None,
                original_role: RoleFields::default(),
                instructions: String::new(),
                instructions_save: FieldSave::Pristine,
                instructions_error: None,
                close_after_save: false,
                models: worker::Models::new(w, cx),
            };
            cx.observe_global::<crate::smart_search::SearchPreferencesChanged>(
                |s: &mut Customize, cx| s.read_search(cx),
            )
            .detach();
            cx.subscribe_in(
                &view.inputs[4],
                w,
                |view: &mut Customize, _, event, w, cx| match event {
                    InputEvent::Blur => view.save_instructions(w, cx),
                    InputEvent::Change if view.instructions_save != FieldSave::Saving => {
                        view.instructions_save = FieldSave::Pristine;
                        view.instructions_error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            )
            .detach();
            view.read(w, cx);
            view.read_models(cx);
            view.read_search(cx);
            view
        });
        let closing = view.downgrade();
        w.on_window_should_close(cx, move |w, cx| {
            closing
                .update(cx, |view, cx| view.owns(w) && view.request_close(w, cx))
                .unwrap_or(true)
        });
        cx.new(|cx| Root::new(view, w, cx))
    }) {
        eprintln!("Could not open Customize Connected Folder: {e}")
    }
}

fn read_role_fields(root: &Path) -> std::io::Result<RoleFields> {
    Ok(amplefile_core::read_role_checked(root)?
        .map(|role| role.fields)
        .unwrap_or_default())
}
