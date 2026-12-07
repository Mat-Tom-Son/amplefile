use super::*;
use amplefile_host::{HostClient, WindowAction};
use gpui::{ClipboardItem, Global};
use gpui_component::input::{InputEvent, InputState};
use url::Url;

actions!(
    file_actions,
    [
        UndoFile,
        RedoFile,
        NewFolder,
        NewFile,
        RenameFile,
        CopyFiles,
        CutFiles,
        PasteFiles,
        MoveClipboard,
        DuplicateFiles,
        TrashFiles,
        CancelName,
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
        KeyBinding::new("f2", RenameFile, Some("Files")),
        KeyBinding::new(&format!("{cmd}-d"), DuplicateFiles, Some("Files")),
        KeyBinding::new(&format!("{cmd}-c"), CopyFiles, Some("Files")),
        KeyBinding::new(&format!("{cmd}-x"), CutFiles, Some("Files")),
        KeyBinding::new(&format!("{cmd}-v"), PasteFiles, Some("Files")),
        KeyBinding::new(&format!("{cmd}-alt-v"), MoveClipboard, Some("Files")),
        KeyBinding::new(&format!("{cmd}-backspace"), TrashFiles, Some("Files")),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-backspace"
            } else {
                "delete"
            },
            TrashFiles,
            Some("Files"),
        ),
        KeyBinding::new("escape", CancelName, Some("EntryName")),
    ]);
}
pub enum NameAction {
    GoTo,
    NewConnectedFolder,
    Create { parent: PathBuf, dir: bool },
    Rename(PathBuf),
}
impl NameAction {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Create { dir: true, .. } => "New Folder",
            Self::Create { dir: false, .. } => "New File",
            Self::Rename(_) => "Rename",
            Self::GoTo => "Go to Folder",
            Self::NewConnectedFolder => "New Connected Folder",
        }
    }
}
pub struct NameEditor {
    pub input: Entity<InputState>,
    pub action: Option<NameAction>,
    pub busy: bool,
    pub jobs: Option<Entity<crate::file_jobs::FileJobs>>,
}
impl NameEditor {
    pub fn new(window: &mut Window, cx: &mut Context<FileManager>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Name"));
        cx.subscribe_in(&input, window, |this, _, event, w, cx| {
            if matches!(event, InputEvent::PressEnter { secondary: false }) {
                this.submit_name(w, cx)
            }
        })
        .detach();
        Self {
            input,
            action: None,
            busy: false,
            jobs: None,
        }
    }
}
#[derive(Clone)]
struct Transfer {
    key: String,
    paths: Vec<PathBuf>,
    cut: bool,
}
impl Global for Transfer {}
impl FileManager {
    pub fn name(&mut self, action: NameAction, w: &mut Window, cx: &mut Context<Self>) {
        if self.edits.busy || (self.recents && matches!(action, NameAction::Create { .. })) {
            return;
        }
        let text = match &action {
            NameAction::Rename(path) => path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            _ => String::new(),
        };
        self.edits.action = Some(action);
        self.error = None;
        self.edits.input.update(cx, |s, cx| {
            s.set_value(text, w, cx);
            s.focus(w, cx)
        });
        cx.notify()
    }
    pub fn submit_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.edits.busy {
            return;
        }
        let name = self.edits.input.read(cx).value().to_string();
        if matches!(
            self.edits.action,
            Some(NameAction::GoTo | NameAction::NewConnectedFolder)
        ) {
            self.resolve_entry(
                name,
                matches!(self.edits.action, Some(NameAction::NewConnectedFolder)),
                w,
                cx,
            );
            return;
        }
        if name.is_empty()
            || ["..", "."].contains(&name.as_str())
            || name.contains('/')
            || name.contains('\0')
        {
            self.error = Some("Choose a single file or folder name.".into());
            cx.notify();
            return;
        }
        let action = match self.edits.action.as_ref() {
            Some(NameAction::Create { parent, dir }) => WindowAction::Create {
                parent: parent.clone(),
                name,
                directory: *dir,
            },
            Some(NameAction::Rename(path)) => WindowAction::Rename {
                path: path.clone(),
                name,
            },
            None | Some(NameAction::GoTo | NameAction::NewConnectedFolder) => return,
        };
        self.window_action(action, w, cx)
    }
    fn reverse_file_change(&mut self, redo: bool, window: &Window, cx: &mut Context<Self>) {
        if self.edits.busy {
            return;
        }
        let Some(jobs) = self.edits.jobs.clone() else {
            return;
        };
        let change = match jobs.update(cx, |j, _| j.undo.take(redo)) {
            Ok(v) => v,
            Err(e) => {
                self.operation_notice = Some(e);
                cx.notify();
                return;
            }
        };
        let Some(token) = change.token else {
            return;
        };
        let state = self.state.clone();
        self.error = None;
        self.edits.busy = true;
        let work = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.window_action(WindowAction::ReverseFileChange { token })
        });
        cx.spawn_in(window, async move |view, w| {
            let outcome = work.await;
            let _ = jobs.update(w, |j, _| j.undo.reversed(redo, outcome.as_ref().ok()));
            let _ = view.update_in(w, |v, w, cx| {
                v.edits.busy = false;
                v.load(w, cx);
                match outcome {
                    Ok(vv) if vv["error"].is_string() => {
                        v.error = vv["error"].as_str().map(str::to_owned)
                    }
                    Ok(_) => {
                        v.operation_notice = Some(format!(
                            "{} {}",
                            if redo { "Redid" } else { "Undid" },
                            change.label
                        ))
                    }
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
    pub fn window_action(&mut self, action: WindowAction, window: &Window, cx: &mut Context<Self>) {
        if self.edits.busy {
            return;
        }
        let jobs = self.edits.jobs.clone();
        if let Some(j) = &jobs
            && !j.update(cx, |j, _| j.undo.begin())
        {
            self.operation_notice = Some("A file change is being undone.".into());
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
                let _ = j.update(w, |j, _| j.undo.finish(result.as_ref().ok()));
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
                            this.operation_notice = Some(notices.join(" "));
                        }
                        this.edits.action = None;
                        if this.path == path {
                            if let Some(target) =
                                selection.or_else(|| outcome["path"].as_str().map(PathBuf::from))
                            {
                                this.reveal_on_load = Some(target.clone());
                                this.selected.clear();
                                this.selected.insert(target);
                            }
                            this.focus.focus(window);
                            this.load(window, cx)
                        }
                    }
                    Err(e) => this.error = Some(e.to_string()),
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
        let text = paths
            .iter()
            .filter_map(|p| Url::from_file_path(p).ok())
            .map(String::from)
            .collect::<Vec<_>>()
            .join("\r\n");
        if text.is_empty() {
            return;
        }
        let key = Uuid::new_v4().to_string();
        cx.set_global(Transfer {
            key: key.clone(),
            paths,
            cut,
        });
        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(text, key));
        cx.notify()
    }
    pub fn paste(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.paste_as(false, w, cx)
    }
    fn paste_as(&mut self, move_items: bool, w: &Window, cx: &mut Context<Self>) {
        if self.recents {
            return;
        }
        let Some(clip) = cx.read_from_clipboard() else {
            return;
        };
        let local = cx
            .try_global::<Transfer>()
            .filter(|saved| clip.metadata() == Some(&saved.key))
            .cloned();
        let (sources, cut) = if let Some(saved) = local {
            (saved.paths, saved.cut)
        } else {
            let paths = clip
                .text()
                .unwrap_or_default()
                .lines()
                .filter_map(|s| Url::parse(s).ok()?.to_file_path().ok())
                .collect();
            (paths, false)
        };
        if sources.is_empty() {
            self.error = Some("Copy files or folders before pasting.".into());
            cx.notify();
            return;
        }
        self.review_transfer(sources, self.path.clone(), cut || move_items, w, cx)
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
        if self.edits.action.is_none() && self.selected.len() == 1 {
            self.name(
                NameAction::Rename(self.selected.iter().next().unwrap().clone()),
                w,
                cx,
            )
        }
    }
    pub fn bind_file_actions(&self, div: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        div.on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, w, cx| {
            if event.keystroke.key == "f2"
                && !this.chat.input.read(cx).focus_handle(cx).is_focused(w)
                && !this.search.open
            {
                this.rename_selected(w, cx);
                cx.stop_propagation()
            }
        }))
        .on_action(cx.listener(|v, _: &UndoFile, w, cx| v.reverse_file_change(false, w, cx)))
        .on_action(cx.listener(|v, _: &RedoFile, w, cx| v.reverse_file_change(true, w, cx)))
        .on_action(cx.listener(|this, _: &NewFolder, w, cx| {
            this.name(
                NameAction::Create {
                    parent: this.path.clone(),
                    dir: true,
                },
                w,
                cx,
            )
        }))
        .on_action(cx.listener(|this, _: &NewFile, w, cx| {
            this.name(
                NameAction::Create {
                    parent: this.path.clone(),
                    dir: false,
                },
                w,
                cx,
            )
        }))
        .on_action(cx.listener(|this, _: &RenameFile, w, cx| this.rename_selected(w, cx)))
        .on_action(cx.listener(|this, _: &CopyFiles, _, cx| {
            this.transfer(this.selected.iter().cloned().collect(), false, cx)
        }))
        .on_action(cx.listener(|this, _: &CutFiles, _, cx| {
            this.transfer(this.selected.iter().cloned().collect(), true, cx)
        }))
        .on_action(cx.listener(|this, _: &DuplicateFiles, w, cx| {
            let sources: Vec<_> = this.selected.iter().cloned().collect();
            if let Some(destination) = sources.first().and_then(|s| s.parent()).map(Path::to_owned)
            {
                this.window_action(
                    WindowAction::Paste {
                        sources,
                        destination,
                        cut: false,
                    },
                    w,
                    cx,
                );
            }
        }))
        .on_action(cx.listener(|this, _: &MoveClipboard, w, cx| this.paste_as(true, w, cx)))
        .on_action(cx.listener(|this, _: &ClearSelection, _, cx| {
            this.selected.clear();
            this.anchor = None;
            this.cursor = None;
            if let Some(t) = cx.try_global::<Transfer>().filter(|t| t.cut).cloned() {
                if cx
                    .read_from_clipboard()
                    .is_some_and(|c| c.metadata() == Some(&t.key))
                {
                    this.transfer(t.paths, false, cx);
                }
            }
            this.refresh_item_info(cx);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &PasteFiles, w, cx| this.paste(w, cx)))
        .on_action(cx.listener(|this, _: &TrashFiles, w, cx| {
            if !this.selected.is_empty() {
                this.window_action(
                    WindowAction::Trash {
                        paths: this.selected.iter().cloned().collect(),
                    },
                    w,
                    cx,
                )
            }
        }))
        .on_action(cx.listener(|this, _: &CancelName, w, cx| {
            if !this.edits.busy {
                this.edits.action = None;
                this.focus.focus(w);
                cx.notify()
            }
        }))
        .on_action(cx.listener(|this, _: &SaveCheckpoint, w, cx| this.save_checkpoint(w, cx)))
    }
}
