use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use amplefile_core::{
    IndexActivity, RoleFields, SmartSearchMode, SmartSearchStatus, read_appearance,
};
use amplefile_desktop::ui::tokens::*;
use amplefile_desktop::ui::{
    ButtonSize, Card, CustomizePane, Field, FieldKind, IconButton, IconButtonSize, Select,
    SettingsPane, SettingsRow, tokens,
};
use amplefile_host::{AppearanceAct, FolderAct, HostClient, Surface, WindowAction};
use gpui::{FontWeight, div};
use gpui_component::Disableable as _;
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::Value;

#[path = "customize_appearance.rs"]
mod appearance_controls;
#[path = "customize_icons.rs"]
mod icons;
#[path = "customize_search.rs"]
mod search;
#[path = "customize_worker.rs"]
mod worker;
use gpui_component::color_picker::ColorPickerState;
#[path = "customize_role.rs"]
mod role;

struct Customize {
    focus: FocusHandle,
    folder: ConnectedFolder,
    state: PathBuf,
    instructions_input: Entity<InputState>,
    role_draft: Option<role::Draft>,
    busy: bool,
    loaded: bool,
    notice: Option<String>,
    search_first: bool,
    scroll: gpui::ScrollHandle,
    search_details: bool,
    search_technical: bool,
    search: Option<SmartSearchStatus>,
    search_activity: IndexActivity,
    search_error: Option<String>,
    search_revision: u64,
    search_saving: bool,
    search_attention: search::Attention,
    appearance: Value,
    icon_picker: icons::Picker,
    name: Entity<InputState>,
    name_error: Option<String>,
    name_save: FieldSave,
    color: Entity<ColorPickerState>,
    can_undo: bool,
    contrast_warning: bool,
    role_error: Option<String>,
    original_role: RoleFields,
    instructions: String,
    instructions_height: f32,
    instructions_drag: Option<(f32, f32)>,
    instructions_save: FieldSave,
    instructions_error: Option<String>,
    close_after_save: bool,
    next_folder: Option<(ConnectedFolder, PathBuf, bool)>,
    role_saving: bool,
    models: worker::Models,
}

#[derive(Default, PartialEq, Eq)]
enum FieldSave {
    #[default]
    Pristine,
    Saving,
    Saved,
}
impl FieldSave {
    fn status(&self, id: &'static str) -> Option<impl IntoElement> {
        let label = match self {
            Self::Saving => "Saving…",
            Self::Saved => "Saved",
            Self::Pristine => return None,
        };
        Some(
            crate::semantics::Description::new(id, accesskit::Role::Status, label)
                .properties(|node| node.set_live(accesskit::Live::Polite))
                .wrap(crate::views::caption(label)),
        )
    }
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
                .sidebar
                .styles
                .insert(change.id.clone(), style.clone());
        }
        if let Some(name) = &change.name {
            let id = &change.id;
            for folder in manager
                .sidebar
                .folders
                .iter_mut()
                .chain(manager.nav.folder.iter_mut())
                .chain(manager.sidebar.chats.iter_mut().map(|row| &mut row.folder))
            {
                if &folder.id == id {
                    folder.name.clone_from(name);
                }
            }
            if manager.nav.front_tab && !manager.agent {
                w.set_window_title(&format!("{} — AmpleFile", manager.nav.place_name()));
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
        if self
            .role_draft
            .as_ref()
            .is_some_and(|draft| draft.has_focused_field(w, cx))
        {
            self.cancel_role_edit(w, cx);
        } else if self.name.read(cx).focus_handle(cx).is_focused(w)
            && self.name_save != FieldSave::Saving
        {
            self.name_error = None;
            self.name.update(cx, |input, cx| {
                input.set_value(self.folder.name.clone(), w, cx)
            });
            self.focus.focus(w);
        } else if self
            .instructions_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(w)
            && self.instructions_save != FieldSave::Saving
        {
            self.instructions_error = None;
            self.instructions_input.update(cx, |input, cx| {
                input.set_value(self.instructions.clone(), w, cx)
            });
            self.focus.focus(w);
        } else {
            self.close(w, cx);
        }
    }

    fn close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.request_close(w, cx) {
            self.close_dialog(w, cx);
        }
    }

    fn close_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        crate::dialog::close_owned(cx.entity_id(), w, cx);
        if let Some((folder, state, search_first)) = self.next_folder.take() {
            w.defer(cx, move |w, cx| show(folder, state, search_first, w, cx));
        }
    }

    fn saving(&self) -> bool {
        self.busy
            || self.search_saving
            || self.models.saving
            || self.name_save == FieldSave::Saving
            || self.instructions_save == FieldSave::Saving
    }

    fn request_close(&mut self, w: &Window, cx: &mut Context<Self>) -> bool {
        self.save_name(w, cx);
        self.save_instructions(w, cx);
        if self.saving() {
            self.close_after_save = true;
            return false;
        }
        let valid = self.name_error.is_none() && self.instructions_error.is_none();
        if !valid {
            self.next_folder = None;
        }
        valid
    }

    fn close_if_saved(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.close_after_save && !self.saving() {
            self.close_after_save = false;
            if self.name_error.is_none() && self.instructions_error.is_none() {
                self.close_dialog(w, cx);
            } else {
                self.next_folder = None;
            }
        }
    }

    fn cancel_pending_close(&mut self) {
        self.close_after_save = false;
        self.next_folder = None;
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
                view.close_if_saved(w, cx);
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
        let undo = matches!(act, AppearanceAct::Undo);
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
                        this.can_undo = !undo && this.appearance != appearance;
                        this.appearance = appearance;
                        this.refresh_contrast_warning();
                        let icon = this.selected_icon();
                        if icon != previous_icon {
                            this.icon_picker.reveal_changed_icon(icon, cx);
                        }
                        this.notice = None;
                        let key = (this.state.clone(), this.folder.id.clone());
                        let changes = &mut cx.global_mut::<Dialogs>().1;
                        if this.can_undo {
                            changes.insert(key, this.appearance.clone());
                        } else {
                            changes.remove(&key);
                        }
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
                    Err(e) => {
                        this.cancel_pending_close();
                        this.notice = Some(e.to_string());
                    }
                }
                this.close_if_saved(w, cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    fn import(&mut self, w: &Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        let paths = cx.background_executor().spawn(async {
            Ok::<_, std::io::Error>(
                amplefile_platform::portal_file::choose_json_file("Import Appearance")
                    .map(|path| path.map(|path| vec![path])),
            )
        });
        #[cfg(not(target_os = "linux"))]
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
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
                        this.refresh_contrast_warning();
                        this.can_undo = cx
                            .global::<Dialogs>()
                            .1
                            .get(&(this.state.clone(), this.folder.id.clone()))
                            == Some(&this.appearance);
                        let icon = this.selected_icon();
                        this.icon_picker.reveal(icon, w, cx);
                        let color = this.folder_style().color;
                        this.color
                            .update(cx, |picker, cx| picker.set_value(gpui::rgb(color), w, cx));
                        this.instructions.clone_from(&worker);
                        this.instructions_input
                            .update(cx, |input, cx| input.set_value(worker, w, cx));
                        this.show_role(role, w, cx);
                        this.loaded = true;
                    }
                    Err(e) => this.notice = Some(e.to_string()),
                }
                this.busy = false;
                this.close_if_saved(w, cx);
                cx.notify()
            });
        })
        .detach()
    }
    fn show_role(
        &mut self,
        result: std::io::Result<RoleFields>,
        _w: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.role_error = result.as_ref().err().map(ToString::to_string);
        if let Ok(role) = result {
            self.original_role = role;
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
        let Some(draft) = &self.role_draft else {
            return;
        };
        let fields = draft.fields(cx);
        let act = FolderAct::RoleEdit {
            original: self.original_role.clone(),
            fields,
        };
        self.busy = true;
        self.role_saving = true;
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
                this.role_saving = false;
                match result {
                    Ok(fields) => {
                        this.role_draft = None;
                        this.show_role(Ok(fields), w, cx);
                    }
                    Err(error) => {
                        this.cancel_pending_close();
                        this.notice = Some(error.to_string());
                    }
                }
                this.close_if_saved(w, cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
impl Render for Customize {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = crate::appearance::ui();
        let close_label = "Close Customize Connected Folder";
        let close = crate::semantics::Description::new(
            "close-customize",
            accesskit::Role::Button,
            close_label,
        )
        .press(
            IconButton::new(ui, "close-customize", close_label, "close")
                .size(IconButtonSize::SettingsClose)
                .build(),
            cx.listener(|view, _, w, cx| view.close(w, cx)),
        );
        let frame = SettingsPane::frame(ui, true, rgb(Color::Panel))
            .id("customize")
            .key_context("FileDialog")
            .track_focus(&self.focus)
            .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, cx| {
                let Some((start_y, start_h)) = view.instructions_drag else {
                    return;
                };
                if event.pressed_button != Some(gpui::MouseButton::Left) {
                    view.instructions_drag = None;
                    cx.notify();
                    return;
                }
                let next = (start_h + (f32::from(event.position.y) - start_y)).clamp(92., 360.);
                if (view.instructions_height - next).abs() > 0.5 {
                    view.instructions_height = next;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    if view.instructions_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    if view.instructions_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(|view, _: &crate::dialog::Dismiss, w, cx| {
                cx.stop_propagation();
                view.escape(w, cx);
            }))
            .child(SettingsPane::page_header(
                ui,
                "Customize Connected Folder",
                Some(close),
            ))
            .child(self.identity(cx));
        let frame = frame.when(self.contrast_warning, |frame| {
            let warning = "Choose a higher-contrast accent.";
            frame.child(
                crate::semantics::Description::new(
                    "appearance-contrast-warning",
                    accesskit::Role::Status,
                    warning,
                )
                .wrap(crate::views::caption(warning).text_color(rgb(Color::WarningText))),
            )
        });
        if !self.loaded {
            return frame.child(self.notice.clone().unwrap_or_else(|| "Loading…".into()));
        }
        let mut body = CustomizePane::sections(&self.scroll)
            .child(self.icon_picker.render(self, w.viewport_size().width, cx))
            .child(self.color_section(cx));
        if self.search_first && (self.search.is_some() || self.search_error.is_some()) {
            self.search_first = false;
            let scroll = self.scroll.clone();
            w.on_next_frame(move |w, _| {
                scroll.scroll_to_top_of_item(4);
                w.refresh();
            });
        }
        body = body.child(self.worker_section(w, cx));
        body = body.child(self.role_section(cx));
        let frame = frame.children(self.notice.clone());
        frame.child(body.child(self.search_section(cx)))
    }
}
pub fn open(folder: ConnectedFolder, state: PathBuf, cx: &mut App) {
    open_window(folder, state, false, cx);
}
pub fn open_search(folder: ConnectedFolder, state: PathBuf, cx: &mut App) {
    open_window(folder, state, true, cx);
}
#[derive(Default)]
struct Dialogs(
    HashMap<gpui::WindowId, gpui::WeakEntity<Customize>>,
    HashMap<(PathBuf, String), Value>,
);
impl gpui::Global for Dialogs {}

fn open_window(folder: ConnectedFolder, state: PathBuf, search_first: bool, cx: &mut App) {
    let active = cx.active_window();
    cx.defer(move |cx| {
        let window = active
            .filter(|handle| {
                handle
                    .update(cx, |_, w, cx| crate::dialog::can_show(w, cx))
                    .unwrap_or(false)
            })
            .or_else(|| crate::window_book::ensure_front_window(cx));
        if let Some(window) = window {
            let _ = window.update(cx, |_, w, cx| show(folder, state, search_first, w, cx));
        }
    });
}

fn show(folder: ConnectedFolder, state: PathBuf, search_first: bool, w: &mut Window, cx: &mut App) {
    let window_id = w.window_handle().window_id();
    let existing = cx
        .try_global::<Dialogs>()
        .and_then(|dialogs| dialogs.0.get(&window_id))
        .and_then(gpui::WeakEntity::upgrade);
    if let Some(view) = existing {
        view.update(cx, |current, cx| {
            if current.folder.id == folder.id && current.state == state {
                if search_first {
                    current.search_first = true;
                    cx.notify();
                }
            } else {
                current.next_folder = Some((folder, state, search_first));
                current.close(w, cx);
            }
        });
        return;
    }
    let view = cx.new(|cx| {
        let focus = cx.focus_handle();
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
            focus,
            folder,
            state,
            instructions_input: cx.new(|cx| InputState::new(w, cx).multi_line(true).rows(5)),
            role_draft: None,
            busy: true,
            loaded: false,
            notice: None,
            search_first,
            scroll: gpui::ScrollHandle::new(),
            search_details: false,
            search_technical: false,
            search: None,
            search_activity: IndexActivity::default(),
            search_error: None,
            search_revision: 0,
            search_saving: false,
            search_attention: Default::default(),
            appearance: Value::Null,
            icon_picker: icons::Picker::new(w, cx),
            name,
            name_error: None,
            name_save: FieldSave::Pristine,
            color: appearance_controls::color_picker(w, cx),
            can_undo: false,
            contrast_warning: false,
            role_error: None,
            original_role: RoleFields::default(),
            instructions: String::new(),
            instructions_height: 112.,
            instructions_drag: None,
            instructions_save: FieldSave::Pristine,
            instructions_error: None,
            close_after_save: false,
            next_folder: None,
            role_saving: false,
            models: worker::Models::new(w, cx),
        };
        cx.observe_global::<crate::smart_search::SearchPreferencesChanged>(
            |s: &mut Customize, cx| s.read_search(cx),
        )
        .detach();
        cx.subscribe_in(
            &view.instructions_input,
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
    let owner = view.entity_id();
    let focus = view.read(cx).focus.clone();
    let closing = view.downgrade();
    let weak = closing.clone();
    let dialog = crate::dialog::FileDialog::new("Customize Connected Folder", move || view.clone())
        .surface(tokens::CUSTOMIZE_WIDTH, tokens::CUSTOMIZE_HEIGHT)
        .owned_by(owner)
        .initial_focus(focus)
        .close_with_tab_shortcut()
        .on_dismiss(move |w, cx| {
            closing
                .update(cx, |view, cx| view.request_close(w, cx))
                .unwrap_or(true)
        })
        .on_close(move |cx| {
            let dialogs = &mut cx.global_mut::<Dialogs>().0;
            if dialogs
                .get(&window_id)
                .is_some_and(|view| view.entity_id() == owner)
            {
                dialogs.remove(&window_id);
            }
        });
    cx.default_global::<Dialogs>();
    cx.global_mut::<Dialogs>().0.insert(window_id, weak);
    dialog.show(w, cx);
}

fn read_role_fields(root: &Path) -> std::io::Result<RoleFields> {
    Ok(amplefile_core::read_role_checked(root)?
        .map(|role| role.fields)
        .unwrap_or_default())
}
