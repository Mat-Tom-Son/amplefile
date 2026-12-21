use super::*;
use crate::appearance::theme::Color;
use amplefile_desktop::ui::{DialogFrame, Field, FieldKind};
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
        OpenRecent,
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
    cx.bind_keys(list_bindings(cmd));
}

// Navigation and Quick Look work in Recents. Its rows can come from unrelated
// folders, so only a real folder list gets the file-changing shortcuts.
pub(super) fn list_context(special: Option<SpecialPlace>) -> &'static str {
    match special {
        None => "Files FolderContents",
        Some(SpecialPlace::Recents) => "Files Recents",
        Some(SpecialPlace::Trash) => "Files Trash",
    }
}

fn list_bindings(cmd: &str) -> Vec<KeyBinding> {
    let folder = Some("FolderContents");
    vec![
        KeyBinding::new("enter", RenameFile, folder),
        KeyBinding::new("enter", OpenRecent, Some("Recents")),
        KeyBinding::new(&format!("{cmd}-down"), OpenSelection, Some("Files")),
        KeyBinding::new(&format!("{cmd}-up"), Up, Some("Files")),
        KeyBinding::new("escape", ClearSelection, Some("Files")),
        KeyBinding::new(&format!("{cmd}-z"), UndoFile, folder),
        KeyBinding::new(&format!("{cmd}-shift-z"), RedoFile, folder),
        KeyBinding::new(&format!("{cmd}-d"), DuplicateFiles, folder),
        KeyBinding::new(
            &format!("{cmd}-c"),
            CopyFiles,
            Some("FolderContents || Recents"),
        ),
        KeyBinding::new(&format!("{cmd}-x"), CutFiles, folder),
        KeyBinding::new(&format!("{cmd}-v"), PasteFiles, folder),
        KeyBinding::new(&format!("{cmd}-alt-v"), MoveClipboard, folder),
        KeyBinding::new(&format!("{cmd}-backspace"), TrashFiles, folder),
        KeyBinding::new("delete", crate::trash::DeleteFromTrash, Some("Trash")),
        KeyBinding::new(
            &format!("{cmd}-backspace"),
            crate::trash::DeleteFromTrash,
            Some("Trash"),
        ),
    ]
}

// The listing resolves aliases. Use the listed paths, and never treat the
// first row's parent as a destination for rows from other folders.
pub(super) fn selection_parent(special: Option<SpecialPlace>, paths: &[PathBuf]) -> Option<&Path> {
    if special.is_some() {
        return None;
    }
    let parent = paths.first()?.parent()?;
    paths
        .iter()
        .all(|p| p.parent() == Some(parent))
        .then_some(parent)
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
}

impl Render for NameForm {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = crate::appearance::ui();
        let input = Field::input(
            ui,
            FieldKind::Dialog,
            Input::new(&self.input).disabled(self.working.get()),
        )
        .when(
            self.input.read(cx).focus_handle(cx).is_focused(w),
            |input| Field::focused(ui, input),
        );
        let mut body = DialogFrame::fields()
            .when_some(self.description.clone(), |body, description| {
                body.child(DialogFrame::paragraph(ui, description))
            })
            .child(DialogFrame::labeled_field(
                ui,
                self.label,
                crate::semantics::input("item-name", self.label, &self.input, cx, input),
            ));
        if let Some(error) = &self.error {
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
        if self.browser.name_editor.busy
            || ((self.nav.special.is_some() || self.nav.unavailable)
                && !matches!(action, NameAction::NewConnectedFolder))
            || crate::dialog::active(w, cx)
        {
            return;
        }
        let connected = self.nav.folder.is_some();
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
                let destination = self.nav.folder.as_ref().map_or_else(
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
        let field_label = if connected_create {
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
            cx.subscribe_in(&input, w, |s: &mut NameForm, _, event, w, cx| match event {
                InputEvent::Change => {
                    if s.error.take().is_some() {
                        cx.notify();
                    }
                    crate::dialog::refresh(w, cx);
                }
                InputEvent::PressEnter { secondary: false } => {
                    let owner = cx.entity_id();
                    w.defer(cx, move |w, cx| crate::dialog::submit_owned(owner, w, cx));
                }
                _ => {}
            })
            .detach();
            NameForm {
                input,
                action,
                description,
                label: field_label,
                working: working.clone(),
                error: None,
            }
        });
        self.browser.name_editor.form = Some(form.clone());
        self.chrome.error = None;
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
                    if v.browser
                        .name_editor
                        .form
                        .as_ref()
                        .is_some_and(|form| form.entity_id() == id)
                    {
                        v.browser.name_editor.form = None;
                        v.resume_tour_after_name_dialog(cx);
                        cx.notify();
                    }
                });
            })
            .show(w, cx);
        cx.notify()
    }

    fn submit_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.browser.name_editor.busy {
            return;
        }
        let Some(form) = self.browser.name_editor.form.clone() else {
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
        if !self.browser.name_editor.busy {
            self.name_error(
                form.entity_id(),
                "Wait for the current file operation to finish.".into(),
                cx,
            );
            crate::dialog::refresh(w, cx);
        }
    }

    fn resume_tour_after_name_dialog(&self, cx: &mut Context<Self>) {
        if self.visible_tour() == self.chrome.tour.step {
            return;
        }
        let window = self.window;
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, w, cx| {
                let _ = view.update(cx, |view, cx| view.advance_tour_for_location(w, cx));
            });
        });
    }

    pub(super) fn name_error(&mut self, id: EntityId, error: String, cx: &mut Context<Self>) {
        if let Some(form) = self
            .browser
            .name_editor
            .form
            .as_ref()
            .filter(|form| form.entity_id() == id)
        {
            form.update(cx, |form, cx| {
                form.working.set(false);
                form.error = Some(error);
                cx.notify();
            });
        }
    }

    pub(super) fn finish_name(&mut self, id: EntityId, w: &mut Window, cx: &mut Context<Self>) {
        if take_submitted_form(&mut self.browser.name_editor.form, id, Entity::entity_id).is_some()
        {
            crate::dialog::close_owned(id, w, cx);
        }
    }

    pub(super) fn clear_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.browser.name_editor.form.as_ref() {
            self.finish_name(form.entity_id(), w, cx);
        }
    }

    fn reverse_file_change(&mut self, redo: bool, window: &Window, cx: &mut Context<Self>) {
        let Some(jobs) = self.browser.name_editor.jobs.clone() else {
            return;
        };
        self.chrome.error = None;
        let work = jobs.update(cx, |jobs, cx| jobs.reverse(redo, cx));
        cx.spawn_in(window, async move |view, w| {
            let outcome = work.await;
            let _ = view.update_in(w, |v, w, cx| {
                v.load(w, cx);
                match outcome {
                    Ok(result) if result["error"].is_string() => {
                        v.chrome.error = result["error"].as_str().map(str::to_owned)
                    }
                    Ok(result) => {
                        v.chrome.operation_notice = Some(OperationNotice::Notice(format!(
                            "{} {}",
                            if redo { "Redid" } else { "Undid" },
                            result["performedLabel"].as_str().unwrap_or("file change")
                        )))
                    }
                    Err(e) => {
                        v.chrome.operation_notice = Some(OperationNotice::Error(e.to_string()))
                    }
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
        if self.browser.name_editor.busy {
            return;
        }
        let changes_trash = matches!(action, WindowAction::Trash { .. });
        let group = matches!(action, WindowAction::NewFolderWithSelection { .. });
        let jobs = self.browser.name_editor.jobs.clone();
        if let Some(j) = &jobs
            && !j.update(cx, |j, _| j.undo.begin())
        {
            self.chrome.operation_notice = Some(OperationNotice::Notice(
                "A file change is being undone.".into(),
            ));
            cx.notify();
            return;
        }
        self.browser.name_editor.busy = true;
        self.chrome.operation_notice = None;
        self.chrome.error = None;
        let state = self.state.clone();
        let path = self.nav.path.clone();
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
        let work = if let Some((jobs, title)) = self.browser.name_editor.jobs.as_ref().zip(job) {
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
                this.browser.name_editor.busy = false;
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
                        let warnings = outcome["warnings"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|warning| {
                                let message = warning["message"].as_str()?;
                                Some(format!("{} · {message}", warning["path"].as_str()?))
                            })
                            .collect::<Vec<_>>();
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
                            notices.extend(warnings);
                            this.chrome.operation_notice =
                                Some(OperationNotice::Error(notices.join(" ")));
                        } else if !warnings.is_empty() {
                            this.chrome.operation_notice =
                                Some(OperationNotice::Notice(warnings.join(" ")));
                        }
                        if changes_trash {
                            trash::changed(cx);
                        }
                        if let Some(form) = name_form {
                            this.finish_name(form, window, cx);
                        }
                        if this.nav.path == path && this.nav.special.is_none() {
                            if let Some(target) =
                                selection.or_else(|| outcome["path"].as_str().map(PathBuf::from))
                            {
                                this.nav.reveal_on_load = Some(target.clone());
                                this.browser.selected.clear();
                                this.browser.selected.insert(target.clone());
                                if group && this.nav.front_tab && outcome["partial"] != true {
                                    this.name(NameAction::Rename(target), window, cx);
                                }
                            }
                            if !crate::dialog::active(window, cx) {
                                this.focus.focus(window);
                            }
                            this.load(window, cx)
                        } else {
                            this.advance_tour_for_location(window, cx);
                        }
                    }
                    Err(e) => {
                        if let Some(form) = name_form {
                            this.name_error(form, e.to_string(), cx);
                            crate::dialog::refresh(window, cx);
                        } else {
                            this.chrome.error = Some(e.to_string());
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
        if paths.is_empty()
            || self.nav.is_trash()
            || cut && selection_parent(self.nav.special, &paths).is_none()
            || paths
                .iter()
                .any(|path| self.browser.entries.index(path).is_none())
        {
            return;
        }
        if let Err(e) = crate::file_clipboard::write(paths, cut, cx) {
            self.chrome.error = Some(e.to_string());
        }
        cx.notify()
    }
    pub fn paste(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.paste_as(false, w, cx)
    }
    fn paste_as(&mut self, move_items: bool, w: &Window, cx: &mut Context<Self>) {
        self.paste_into(self.nav.path.clone(), move_items, w, cx);
    }
    pub(super) fn paste_into(
        &mut self,
        destination: PathBuf,
        move_items: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.special.is_some() || self.nav.unavailable || self.browser.name_editor.busy {
            return;
        }
        let origin = self.nav.path.clone();
        self.browser.name_editor.busy = true;
        let read = crate::file_clipboard::read(cx);
        cx.spawn_in(w, async move |view, w| {
            let result = read.await;
            let _ = view.update_in(w, |v, w, cx| {
                v.browser.name_editor.busy = false;
                if v.nav.path == origin && v.nav.special.is_none() && !v.nav.unavailable {
                    match result {
                        Ok(files) if !files.paths.is_empty() => {
                            v.review_paste(files, destination, move_items, w, cx)
                        }
                        Ok(_) => {
                            v.chrome.error = Some("Copy files or folders before pasting.".into())
                        }
                        Err(e) => v.chrome.error = Some(e.to_string()),
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }

    pub(super) fn duplicate(&mut self, sources: Vec<PathBuf>, w: &Window, cx: &mut Context<Self>) {
        if let Some(destination) = selection_parent(self.nav.special, &sources).map(Path::to_owned)
        {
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
        let Some(folder) = self.nav.folder.as_ref() else {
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
        let generation = self.nav.load_revision;
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = this.update_in(w, |this, _, cx| {
                if this.nav.load_revision != generation {
                    return;
                }
                match result {
                    Ok(_) => this.show_history(cx),
                    Err(e) => this.chrome.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn rename_selected(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.browser.name_editor.form.is_none()
            && self.browser.selected.len() == 1
            && let Some(path) = self.browser.selected.iter().next()
        {
            self.name(NameAction::Rename(path.clone()), w, cx)
        }
    }
    fn clear_file_selection(&mut self, cx: &mut Context<Self>) {
        self.browser.selected.clear();
        self.browser.anchor = None;
        self.browser.cursor = None;
        self.refresh_item_info(cx);
        cx.notify();
    }
    pub fn bind_file_actions(&self, div: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        if self.nav.is_trash() {
            return div
                .on_action(cx.listener(|v, _: &crate::trash::DeleteFromTrash, w, cx| {
                    v.confirm_trash_delete(w, cx)
                }))
                .on_action(cx.listener(|v, _: &ClearSelection, _, cx| {
                    v.browser.trash.clear_selection();
                    cx.notify();
                }));
        }
        let div = div.on_action(cx.listener(|this, _: &CopyFiles, _, cx| {
            this.transfer(this.browser.selected.iter().cloned().collect(), false, cx)
        }));
        // A native menu can dispatch an action without its keyboard binding.
        // Keep the same boundary here, including for a single recent file.
        if self.nav.special == Some(SpecialPlace::Recents) {
            return div
                .on_action(cx.listener(|this, _: &OpenRecent, w, cx| {
                    if let Some(index) = this.file_action_row() {
                        this.open_entry(index, w, cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &ClearSelection, _, cx| {
                    this.clear_file_selection(cx);
                }));
        }
        div.on_action(cx.listener(|v, _: &UndoFile, w, cx| v.reverse_file_change(false, w, cx)))
            .on_action(cx.listener(|v, _: &RedoFile, w, cx| v.reverse_file_change(true, w, cx)))
            .on_action(cx.listener(|this, _: &NewFolder, w, cx| this.new_folder_here(w, cx)))
            .on_action(cx.listener(|this, _: &RenameFile, w, cx| {
                this.rename_selected(w, cx);
            }))
            .on_action(cx.listener(|this, _: &CutFiles, _, cx| {
                this.transfer(this.browser.selected.iter().cloned().collect(), true, cx)
            }))
            .on_action(cx.listener(|this, _: &DuplicateFiles, w, cx| {
                this.duplicate(this.browser.selected.iter().cloned().collect(), w, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveClipboard, w, cx| this.paste_as(true, w, cx)))
            .on_action(cx.listener(|this, _: &ClearSelection, _, cx| {
                if !this.browser.selected.is_empty() {
                    this.clear_file_selection(cx);
                } else if crate::file_clipboard::has_cut(cx)
                    && this
                        .browser
                        .entries
                        .iter()
                        .any(|row| crate::file_clipboard::is_cut(&row.path, cx))
                    && let Err(error) = crate::file_clipboard::cancel(None, cx)
                {
                    this.chrome.error = Some(error.to_string());
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &PasteFiles, w, cx| this.paste(w, cx)))
            .on_action(cx.listener(|this, _: &TrashFiles, w, cx| {
                this.request_trash(this.browser.selected.iter().cloned().collect(), w, cx)
            }))
            .on_action(cx.listener(|this, _: &SaveCheckpoint, w, cx| this.save_checkpoint(w, cx)))
    }
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    use gpui::{Action, KeyContext, Keymap, Keystroke};

    #[test]
    fn recents_keeps_navigation_but_never_dispatches_folder_edits() {
        let recents = Some(SpecialPlace::Recents);
        let trash = Some(SpecialPlace::Trash);
        for cmd in ["cmd", "ctrl"] {
            let map = Keymap::new(list_bindings(cmd));
            let check = |place, key: &str, expected: Option<&dyn Action>| {
                let input = Keystroke::parse(key).unwrap();
                let context = KeyContext::parse(list_context(place)).unwrap();
                let (matches, pending) = map.bindings_for_input(&[input], &[context]);
                assert!(!pending, "{key}");
                if let Some(action) = expected {
                    assert_eq!(matches.len(), 1, "{key}");
                    assert!(matches[0].action().partial_eq(action), "{key}");
                } else {
                    assert!(matches.is_empty(), "{key}");
                }
            };
            check(recents, "enter", Some(&OpenRecent));
            check(recents, "escape", Some(&ClearSelection));
            check(recents, &format!("{cmd}-down"), Some(&OpenSelection));
            check(recents, &format!("{cmd}-up"), Some(&Up));
            check(None, "enter", Some(&RenameFile));
            check(recents, "delete", None);
            check(trash, "delete", Some(&crate::trash::DeleteFromTrash));
            check(recents, &format!("{cmd}-c"), Some(&CopyFiles));
            check(None, &format!("{cmd}-c"), Some(&CopyFiles));
            check(trash, &format!("{cmd}-c"), None);
            let edits: [(&str, &dyn Action); 7] = [
                ("z", &UndoFile),
                ("shift-z", &RedoFile),
                ("x", &CutFiles),
                ("v", &PasteFiles),
                ("alt-v", &MoveClipboard),
                ("d", &DuplicateFiles),
                ("backspace", &TrashFiles),
            ];
            for (key, action) in edits {
                let key = format!("{cmd}-{key}");
                check(None, &key, Some(action));
                check(recents, &key, None);
            }
            check(
                trash,
                &format!("{cmd}-backspace"),
                Some(&crate::trash::DeleteFromTrash),
            );
        }
    }

    #[test]
    fn only_a_folder_selection_has_one_parent_for_file_actions() {
        let paths = [PathBuf::from("/A/one"), PathBuf::from("/A/two")];
        assert_eq!(selection_parent(None, &paths), Some(Path::new("/A")));
        assert_eq!(selection_parent(None, &[]), None);
        for place in [SpecialPlace::Recents, SpecialPlace::Trash] {
            assert_eq!(selection_parent(Some(place), &paths[..1]), None);
            assert_eq!(selection_parent(Some(place), &paths), None);
        }
        let mut mixed = [PathBuf::from("/A/one"), PathBuf::from("/B/two")];
        for _ in 0..2 {
            assert_eq!(selection_parent(Some(SpecialPlace::Recents), &mixed), None);
            assert_eq!(selection_parent(None, &mixed), None);
            mixed.reverse();
        }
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
