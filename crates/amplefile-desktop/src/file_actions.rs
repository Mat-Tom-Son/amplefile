use super::*;
use crate::appearance::theme::Color;
use amplefile_host::{HostClient, WindowAction};
use gpui::{EntityId, div};

use gpui_component::{
    button::ButtonVariant,
    input::{Input, InputEvent, InputState},
};
use std::{cell::Cell, rc::Rc};

actions!(
    file_actions,
    [
        UndoFile,
        RedoFile,
        NewFolder,
        RenameFile,
        CopyFiles,
        CutFiles,
        PasteFiles,
        MoveClipboard,
        DuplicateFiles,
        TrashFiles,
        OpenTrash,
        SaveCheckpoint
    ]
);
pub fn bind(cx: &mut App) {
    let cmd = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    cx.bind_keys([
        KeyBinding::new(&format!("{cmd}-z"), UndoFile, Some("Files")),
        KeyBinding::new(&format!("{cmd}-shift-z"), RedoFile, Some("Files")),
        KeyBinding::new(&format!("{cmd}-d"), DuplicateFiles, Some("Files")),
        KeyBinding::new(&format!("{cmd}-c"), CopyFiles, Some("Files")),
        KeyBinding::new(&format!("{cmd}-x"), CutFiles, Some("Files")),
        KeyBinding::new(&format!("{cmd}-v"), PasteFiles, Some("Files")),
        KeyBinding::new(&format!("{cmd}-alt-v"), MoveClipboard, Some("Files")),
        KeyBinding::new(&format!("{cmd}-backspace"), TrashFiles, Some("Files")),
        KeyBinding::new("delete", crate::trash::DeleteFromTrash, Some("Trash")),
        KeyBinding::new(
            "enter",
            gpui_component::input::Enter { secondary: false },
            Some("InlineRename > Input"),
        ),
        KeyBinding::new(
            "escape",
            gpui_component::input::Escape,
            Some("InlineRename > Input"),
        ),
        KeyBinding::new(
            &format!("{cmd}-backspace"),
            crate::trash::DeleteFromTrash,
            Some("Trash"),
        ),
    ]);
}
pub enum NameAction {
    NewConnectedFolder,
    Create { parent: PathBuf },
    Rename(PathBuf),
}
impl NameAction {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Create { .. } => "New Folder",
            Self::Rename(_) => "Rename",
            Self::NewConnectedFolder => "New Connected Folder",
        }
    }
}
pub struct NameEditor {
    form: Option<Entity<NameForm>>,
    pub busy: bool,
    pub jobs: Option<Entity<crate::file_jobs::FileJobs>>,
}

struct NameForm {
    input: Entity<InputState>,
    action: NameAction,
    description: Option<String>,
    label: &'static str,
    working: Rc<Cell<bool>>,
    error: Option<String>,
    inline: bool,
    focus_pending: bool,
}

impl Render for NameForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.focus_pending) {
            let input = self.input.downgrade();
            window.on_next_frame(move |w, cx| {
                if let Some(input) = input.upgrade() {
                    input.update(cx, |field, cx| field.focus(w, cx));
                    w.dispatch_action(Box::new(gpui_component::input::SelectAll), cx);
                }
            });
        }
        let field = Input::new(&self.input)
            .bg(crate::appearance::rgb(Color::Field))
            .disabled(self.working.get())
            .when(self.inline, |field| field.w_full().h(px(24.)));
        let mut body = gpui_component::v_flex()
            .gap(px(6.))
            .when_some(self.description.clone(), |body, description| {
                body.child(description)
            })
            .when(!self.inline, |body| body.child(self.label))
            .child(crate::semantics::input(
                "item-name",
                self.label,
                &self.input,
                cx,
                field,
            ));
        if !self.inline
            && let Some(error) = &self.error
        {
            body = body.child(
                div()
                    .text_color(crate::appearance::rgb(Color::DangerText))
                    .child(error.clone()),
            );
        }
        body
    }
}

impl NameEditor {
    pub fn new(_: &mut Window, _: &mut Context<FileManager>) -> Self {
        Self {
            form: None,
            busy: false,
            jobs: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.form.is_some()
    }
}

fn take_submitted_form<T>(
    form: &mut Option<T>,
    submitted: EntityId,
    identity: impl FnOnce(&T) -> EntityId,
) -> Option<T> {
    if form
        .as_ref()
        .is_some_and(|active| identity(active) == submitted)
    {
        form.take()
    } else {
        None
    }
}

impl FileManager {
    pub fn name(&mut self, action: NameAction, w: &mut Window, cx: &mut Context<Self>) {
        self.edit_name(action, false, w, cx);
    }

    fn edit_name(
        &mut self,
        action: NameAction,
        inline: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.edits.busy
            || (self.special.is_some() && matches!(action, NameAction::Create { .. }))
            || crate::dialog::active(w, cx)
        {
            return;
        }
        let connected = self.folder.is_some();
        let text = match &action {
            NameAction::Rename(path) => super::places::folder_name(path),
            NameAction::Create { .. } if !connected => "untitled folder".into(),
            NameAction::Create { .. } | NameAction::NewConnectedFolder => String::new(),
        };
        let title = action.label();
        let label = match action {
            NameAction::Create { .. } if connected => "Create Folder",
            NameAction::Create { .. } => "Create",
            NameAction::Rename(_) => "Rename",
            NameAction::NewConnectedFolder => "Create Folder",
        };
        let limit = matches!(action, NameAction::NewConnectedFolder);
        let connected_create = connected && matches!(action, NameAction::Create { .. });
        let description = match &action {
            NameAction::Create { parent } if connected_create => {
                let destination = self.folder.as_ref().map_or_else(
                    || places::folder_name(parent),
                    |folder| {
                        parent
                            .strip_prefix(&folder.root)
                            .ok()
                            .filter(|path| !path.as_os_str().is_empty())
                            .map_or_else(|| folder.name.clone(), |path| path.display().to_string())
                    },
                );
                Some(format!("Create inside {destination}."))
            }
            _ => None,
        };
        let field_label = if inline {
            "Rename"
        } else if connected_create {
            "Folder Name"
        } else {
            "Name"
        };
        let working = Rc::new(Cell::new(false));
        let form = cx.new(|cx| {
            let input = cx.new(|cx| {
                let max = if limit { 80 } else { 255 };
                let mut input = InputState::new(w, cx)
                    .validate(move |input, _| input.encode_utf16().count() <= max);
                if connected_create {
                    input = input.placeholder("Untitled folder");
                }
                input
            });
            input.update(cx, |input, cx| input.set_value(text, w, cx));
            cx.subscribe_in(&input, w, |s: &mut NameForm, _, event, w, cx| {
                if matches!(event, InputEvent::Change) {
                    if s.error.take().is_some() {
                        cx.notify();
                    }
                    crate::dialog::refresh(w, cx);
                }
            })
            .detach();
            NameForm {
                input,
                action,
                description,
                label: field_label,
                working: working.clone(),
                error: None,
                inline,
                focus_pending: inline,
            }
        });
        self.edits.form = Some(form.clone());
        self.error = None;
        if inline {
            cx.notify();
            return;
        }
        let owner = cx.weak_entity();
        let cancel_owner = owner.clone();
        let input = form.read(cx).input.clone();
        let id = form.entity_id();
        crate::dialog::FileDialog::new(title, move || form.clone())
            .owned_by(id)
            .select_input(input.clone())
            .confirm_when(move |cx| !input.read(cx).value().trim().is_empty())
            .confirm(label, ButtonVariant::Primary, move |w, cx| {
                let _ = owner.update(cx, |v, cx| v.submit_name(w, cx));
                false
            })
            .block_while(move || working.get())
            .on_close(move |cx| {
                let _ = cancel_owner.update(cx, |v, cx| {
                    if v.edits
                        .form
                        .as_ref()
                        .is_some_and(|form| form.entity_id() == id)
                    {
                        v.edits.form = None;
                        cx.notify();
                    }
                });
            })
            .show(w, cx);
        cx.notify()
    }

    pub(super) fn inline_name(&self, path: &Path, cx: &Context<Self>) -> Option<gpui::AnyElement> {
        let form = self.edits.form.as_ref()?;
        let row = form.read(cx);
        if !row.inline || !matches!(&row.action, NameAction::Rename(target) if target == path) {
            return None;
        }
        let id = form.entity_id();
        Some(
            div()
                .id("inline-rename")
                .key_context("InlineRename")
                .min_w_0()
                .flex_1()
                .child(form.clone())
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(gpui::MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .capture_action(
                    cx.listener(|this, _: &gpui_component::input::Enter, w, cx| {
                        this.submit_name(w, cx);
                        cx.stop_propagation();
                    }),
                )
                .capture_action(cx.listener(
                    move |this, _: &gpui_component::input::Escape, w, cx| {
                        if !this.edits.busy {
                            this.finish_name(id, w, cx);
                            this.focus.focus(w);
                            cx.notify();
                        }
                        cx.stop_propagation();
                    },
                ))
                .into_any_element(),
        )
    }

    pub(super) fn inline_name_focused(&self, window: &Window, cx: &App) -> bool {
        self.edits.form.as_ref().is_some_and(|form| {
            let form = form.read(cx);
            form.inline && form.input.read(cx).focus_handle(cx).is_focused(window)
        })
    }

    fn submit_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.edits.busy {
            return;
        }
        let Some(form) = self.edits.form.clone() else {
            return;
        };
        let row = form.read(cx);
        let name = row.input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.name_error(form.entity_id(), "Enter name.".into(), cx);
            return;
        }
        if [".", ".."].contains(&name.as_str()) || name.contains('/') || name.contains('\0') {
            self.name_error(
                form.entity_id(),
                "Choose a single file or folder name.".into(),
                cx,
            );
            return;
        }
        row.working.set(true);
        let action = match &row.action {
            NameAction::NewConnectedFolder => {
                form.update(cx, |_, cx| cx.notify());
                crate::dialog::refresh(w, cx);
                self.create_named_folder(form.entity_id(), name, w, cx);
                return;
            }
            NameAction::Create { parent } => WindowAction::Create {
                parent: parent.clone(),
                name,
                directory: true,
            },
            NameAction::Rename(path) => WindowAction::Rename {
                path: path.clone(),
                name,
            },
        };
        form.update(cx, |s, cx| {
            s.error = None;
            cx.notify()
        });
        crate::dialog::refresh(w, cx);
        self.run_window_action(action, None, Some(form.entity_id()), w, cx);
        if !self.edits.busy {
            self.name_error(
                form.entity_id(),
                "Wait for the current file operation to finish.".into(),
                cx,
            );
            crate::dialog::refresh(w, cx);
        }
    }

    pub(super) fn name_error(&mut self, id: EntityId, error: String, cx: &mut Context<Self>) {
        if let Some(form) = self
            .edits
            .form
            .as_ref()
            .filter(|form| form.entity_id() == id)
        {
            if form.read(cx).inline {
                self.error = Some(error.clone());
                cx.notify();
            }
            form.update(cx, |form, cx| {
                form.working.set(false);
                form.error = Some(error);
                cx.notify();
            });
        }
    }

    pub(super) fn finish_name(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        if take_submitted_form(&mut self.edits.form, id, Entity::entity_id).is_some() {
            crate::dialog::close_owned(id, w, cx);
        }
    }

    pub(super) fn clear_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.edits.form.as_ref() {
            self.finish_name(form.entity_id(), w, cx);
        }
    }

    fn reverse_file_change(&mut self, redo: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(jobs) = self.edits.jobs.clone() else {
            return;
        };
        self.error = None;
        let work = jobs.update(cx, |jobs, cx| jobs.reverse(redo, cx));
        cx.spawn_in(window, async move |view, w| {
            let outcome = work.await;
            let _ = view.update_in(w, |v, w, cx| {
                v.load(w, cx);
                match outcome {
                    Ok(result) if result["error"].is_string() => {
                        v.error = result["error"].as_str().map(str::to_owned)
                    }
                    Ok(result) => {
                        v.operation_notice = Some(OperationNotice::Notice(format!(
                            "{} {}",
                            if redo { "Redid" } else { "Undid" },
                            result["performedLabel"].as_str().unwrap_or("file change")
                        )))
                    }
                    Err(e) => v.operation_notice = Some(OperationNotice::Error(e.to_string())),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
    pub fn window_action(&mut self, action: WindowAction, window: &Window, cx: &mut Context<Self>) {
        self.window_action_for_selection(action, None, window, cx)
    }
    pub(super) fn window_action_for_selection(
        &mut self,
        action: WindowAction,
        moved_selection: Option<crate::file_clipboard::Selection>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.run_window_action(action, moved_selection, None, window, cx);
    }

    fn run_window_action(
        &mut self,
        action: WindowAction,
        moved_selection: Option<crate::file_clipboard::Selection>,
        name_form: Option<EntityId>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.edits.busy {
            return;
        }
        let changes_trash = matches!(action, WindowAction::Trash { .. });
        let group = matches!(action, WindowAction::NewFolderWithSelection { .. });
        let jobs = self.edits.jobs.clone();
        if let Some(j) = &jobs
            && !j.update(cx, |j, _| j.undo.begin())
        {
            self.operation_notice = Some(OperationNotice::Notice(
                "A file change is being undone.".into(),
            ));
            cx.notify();
            return;
        }
        self.edits.busy = true;
        self.operation_notice = None;
        self.error = None;
        let state = self.state.clone();
        let path = self.path.clone();
        let selection = match &action {
            WindowAction::Create { parent, name, .. } => Some(parent.join(name)),
            WindowAction::Rename { path, name } => path.parent().map(|p| p.join(name)),
            _ => None,
        };
        let job = match &action {
            WindowAction::Compress { .. } => Some("Compressing"),
            WindowAction::Extract { .. } => Some("Extracting"),
            WindowAction::Paste { cut, .. } | WindowAction::ResolveTransfer { cut, .. } => {
                Some(if *cut { "Moving" } else { "Copying" })
            }
            _ => None,
        };
        let work = if let Some((jobs, title)) = self.edits.jobs.as_ref().zip(job) {
            jobs.update(cx, |jobs, cx| jobs.run(title, action, cx))
        } else {
            cx.background_executor()
                .spawn(async move { HostClient::launch(&state)?.window_action(action) })
        };
        cx.spawn_in(window, async move |this, w| {
            let result = work.await;
            if let Some(j) = jobs {
                let _ = j.update(w, |j, cx| {
                    j.undo.finish(result.as_ref().ok());
                    j.next_reversal(cx)
                });
            }
            if result.as_ref().is_ok_and(|v| {
                v["partial"] != true && !v["failed"].is_object() && v["stopped"] != true
            }) && let Some(selection) = moved_selection
            {
                let _ = w.update(|_, cx| crate::file_clipboard::consumed(&selection, cx));
            }
            let _ = this.update_in(w, |this, window, cx| {
                this.edits.busy = false;
                match result {
                    Ok(outcome) => {
                        let mut notices = Vec::new();
                        if outcome["partial"] == true || outcome["failed"].is_object() {
                            let failed = &outcome["failed"];
                            let path = failed["path"].as_str().unwrap_or("File operation");
                            let detail = failed["error"]
                                .as_str()
                                .unwrap_or("Some items could not be transferred.");
                            notices.push(format!("{path} · {detail}"));
                        }
                        let gone = outcome["replaced"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|item| item["recovery"] == "gone")
                            .count();
                        if gone > 0 {
                            notices.push(format!(
                                "{gone} replaced {} could not be moved to Trash and {} removed.",
                                if gone == 1 { "item" } else { "items" },
                                if gone == 1 { "was" } else { "were" }
                            ));
                        }
                        if !notices.is_empty() {
                            this.operation_notice = Some(OperationNotice::Error(notices.join(" ")));
                        }
                        if changes_trash {
                            trash::changed(cx);
                        }
                        if let Some(form) = name_form {
                            this.finish_name(form, window, cx);
                        }
                        if this.path == path && this.special.is_none() {
                            if let Some(target) =
                                selection.or_else(|| outcome["path"].as_str().map(PathBuf::from))
                            {
                                this.reveal_on_load = Some(target.clone());
                                this.selected.clear();
                                this.selected.insert(target.clone());
                                if group && this.front_tab && outcome["partial"] != true {
                                    this.edit_name(NameAction::Rename(target), true, window, cx);
                                }
                            }
                            if !crate::dialog::active(window, cx) {
                                this.focus.focus(window);
                            }
                            this.load(window, cx)
                        }
                    }
                    Err(e) => {
                        if let Some(form) = name_form {
                            this.name_error(form, e.to_string(), cx);
                            crate::dialog::refresh(window, cx);
                        } else {
                            this.error = Some(e.to_string());
                        }
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub fn transfer(&mut self, paths: Vec<PathBuf>, cut: bool, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        if let Err(e) = crate::file_clipboard::write(paths, cut, cx) {
            self.error = Some(e.to_string());
        }
        cx.notify()
    }
    pub fn paste(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.paste_as(false, w, cx)
    }
    fn paste_as(&mut self, move_items: bool, w: &Window, cx: &mut Context<Self>) {
        self.paste_into(self.path.clone(), move_items, w, cx);
    }
    pub(super) fn paste_into(
        &mut self,
        destination: PathBuf,
        move_items: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.special.is_some() || self.edits.busy {
            return;
        }
        let origin = self.path.clone();
        self.edits.busy = true;
        let read = crate::file_clipboard::read(cx);
        cx.spawn_in(w, async move |view, w| {
            let result = read.await;
            let _ = view.update_in(w, |v, w, cx| {
                v.edits.busy = false;
                if v.path == origin && v.special.is_none() {
                    match result {
                        Ok(files) if !files.paths.is_empty() => {
                            v.review_paste(files, destination, move_items, w, cx)
                        }
                        Ok(_) => v.error = Some("Copy files or folders before pasting.".into()),
                        Err(e) => v.error = Some(e.to_string()),
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }

    pub(super) fn duplicate(&mut self, sources: Vec<PathBuf>, w: &Window, cx: &mut Context<Self>) {
        if let Some(destination) = sources.first().and_then(|s| s.parent()).map(Path::to_owned) {
            self.window_action(
                WindowAction::Paste {
                    sources,
                    destination,
                    cut: false,
                },
                w,
                cx,
            );
        }
    }
    pub fn save_checkpoint(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.as_ref() else {
            return;
        };
        let id = folder.id.clone();
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.act(
                Uuid::new_v4(),
                &id,
                amplefile_host::FolderAct::History(amplefile_host::HistoryAct::Save(None)),
                amplefile_host::Surface::MainWindow,
            )
        });
        let generation = self.revision;
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = this.update_in(w, |this, _, cx| {
                if this.revision != generation {
                    return;
                }
                match result {
                    Ok(_) => this.show_history(cx),
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn rename_selected(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.edits.form.is_none()
            && self.selected.len() == 1
            && let Some(path) = self.selected.iter().next()
        {
            self.name(NameAction::Rename(path.clone()), w, cx)
        }
    }
    pub fn bind_file_actions(&self, div: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        if self.is_trash() {
            return div
                .on_action(cx.listener(|v, _: &crate::trash::DeleteFromTrash, w, cx| {
                    v.confirm_trash_delete(w, cx)
                }))
                .on_action(cx.listener(|v, _: &ClearSelection, _, cx| {
                    v.trash.clear_selection();
                    cx.notify();
                }));
        }
        div.on_action(cx.listener(|v, _: &UndoFile, w, cx| v.reverse_file_change(false, w, cx)))
            .on_action(cx.listener(|v, _: &RedoFile, w, cx| v.reverse_file_change(true, w, cx)))
            .on_action(cx.listener(|this, _: &NewFolder, w, cx| this.new_folder_here(w, cx)))
            .on_action(cx.listener(|this, _: &RenameFile, w, cx| {
                if this.special == Some(SpecialPlace::Recents) {
                    if let Some(index) = this.cursor {
                        this.open_entry(index, w, cx);
                    }
                } else {
                    this.rename_selected(w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CopyFiles, _, cx| {
                this.transfer(this.selected.iter().cloned().collect(), false, cx)
            }))
            .on_action(cx.listener(|this, _: &CutFiles, _, cx| {
                this.transfer(this.selected.iter().cloned().collect(), true, cx)
            }))
            .on_action(cx.listener(|this, _: &DuplicateFiles, w, cx| {
                this.duplicate(this.selected.iter().cloned().collect(), w, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveClipboard, w, cx| this.paste_as(true, w, cx)))
            .on_action(cx.listener(|this, _: &ClearSelection, _, cx| {
                if !this.selected.is_empty() {
                    this.selected.clear();
                    this.anchor = None;
                    this.cursor = None;
                    this.refresh_item_info(cx);
                    cx.notify();
                } else if crate::file_clipboard::has_cut(cx)
                    && this
                        .entries
                        .iter()
                        .any(|row| crate::file_clipboard::is_cut(&row.path, cx))
                    && let Err(error) = crate::file_clipboard::cancel(None, cx)
                {
                    this.error = Some(error.to_string());
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &PasteFiles, w, cx| this.paste(w, cx)))
            .on_action(cx.listener(|this, _: &TrashFiles, w, cx| {
                this.request_trash(this.selected.iter().cloned().collect(), w, cx)
            }))
            .on_action(cx.listener(|this, _: &SaveCheckpoint, w, cx| this.save_checkpoint(w, cx)))
    }
}

#[cfg(test)]
mod completion_tests {
    use super::*;

    #[test]
    fn a_delayed_rename_cannot_take_the_new_folder_form() {
        let rename = EntityId::from(7);
        let new_folder = EntityId::from(8);
        let mut active = Some((new_folder, "New Folder"));
        assert_eq!(
            take_submitted_form(&mut active, rename, |form| form.0),
            None
        );
        assert_eq!(active, Some((new_folder, "New Folder")));
        assert_eq!(
            take_submitted_form(&mut active, new_folder, |form| form.0),
            Some((new_folder, "New Folder"))
        );
        assert_eq!(active, None);
    }
}
