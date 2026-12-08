use super::*;
use amplefile_core::EntryKind;
use gpui::{ClipboardItem, WeakEntity};
use gpui_component::menu::{PopupMenu, PopupMenuItem};
use std::{
    ffi::OsString,
    io,
    path::Path,
    process::{Command, Stdio},
};

actions!(
    folder_actions,
    [OpenInNewTab, OpenInNewWindow, Reveal, Terminal, CopyPath]
);

#[derive(Copy, Clone)]
enum PlaceAction {
    Open,
    NewTab,
    NewWindow,
    Reveal,
    Terminal,
    CopyPath,
}
impl FileManager {
    fn selected_path(&self) -> PathBuf {
        self.cursor
            .and_then(|i| self.entries.get(i))
            .filter(|f| self.selected.contains(&f.path))
            .map_or_else(|| self.path.clone(), |f| f.path.clone())
    }
    fn place_action(
        &mut self,
        action: PlaceAction,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            PlaceAction::Open => {
                if path.is_dir() {
                    self.go(path, window, cx)
                } else {
                    cx.open_with_system(&path)
                }
            }
            PlaceAction::NewTab => {
                if path.is_dir() {
                    cx.emit(tabs::TabEvent::Open(path))
                }
            }
            PlaceAction::NewWindow => {
                if path.is_dir() {
                    crate::window_book::new(path, cx);
                }
            }
            PlaceAction::Reveal => cx.reveal_path(&path),
            PlaceAction::CopyPath => cx.write_to_clipboard(ClipboardItem::new_string(
                path.to_string_lossy().into_owned(),
            )),
            PlaceAction::Terminal => {
                let run = cx
                    .background_executor()
                    .spawn(async move { open_terminal(&path) });
                cx.spawn(async move |this, cx| {
                    if let Err(e) = run.await {
                        let _ = this.update(cx, |this, cx| {
                            this.operation_notice = Some(e.to_string());
                            cx.notify()
                        });
                    }
                })
                .detach();
            }
        }
    }
    pub(super) fn terminal_here(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.place_action(PlaceAction::Terminal, path, window, cx);
    }
    pub fn bind_places(&self, ui: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        if self.is_trash() {
            return ui;
        }
        ui.on_action(cx.listener(|this, _: &OpenInNewTab, w, cx| {
            this.place_action(PlaceAction::NewTab, this.selected_path(), w, cx)
        }))
        .on_action(cx.listener(|this, _: &OpenInNewWindow, w, cx| {
            this.place_action(PlaceAction::NewWindow, this.selected_path(), w, cx)
        }))
        .on_action(cx.listener(|this, _: &Reveal, w, cx| {
            this.place_action(PlaceAction::Reveal, this.selected_path(), w, cx)
        }))
        .on_action(cx.listener(|this, _: &Terminal, w, cx| {
            if this.special.is_none() {
                this.place_action(PlaceAction::Terminal, this.selected_path(), w, cx)
            }
        }))
        .on_action(cx.listener(|this, _: &CopyPath, w, cx| {
            this.place_action(PlaceAction::CopyPath, this.selected_path(), w, cx)
        }))
    }
}

pub fn place_menu(
    mut menu: PopupMenu,
    view: WeakEntity<FileManager>,
    path: PathBuf,
    folder: bool,
) -> PopupMenu {
    for (label, action) in [
        ("Open", PlaceAction::Open),
        ("Open in New Tab", PlaceAction::NewTab),
        ("Open in New Window", PlaceAction::NewWindow),
        (
            if cfg!(target_os = "macos") {
                "Show in Finder"
            } else {
                "Show in System File Manager"
            },
            PlaceAction::Reveal,
        ),
        ("Open Terminal Here", PlaceAction::Terminal),
        ("Copy Path", PlaceAction::CopyPath),
    ] {
        if !folder
            && matches!(
                action,
                PlaceAction::NewTab | PlaceAction::NewWindow | PlaceAction::Terminal
            )
        {
            continue;
        }
        menu = menu.item(place_item(label, view.clone(), path.clone(), action));
    }
    menu
}

pub(super) fn folder_navigation_menu(
    menu: PopupMenu,
    view: &WeakEntity<FileManager>,
    path: &Path,
) -> PopupMenu {
    menu.item(place_item(
        "Open in New Tab",
        view.clone(),
        path.to_owned(),
        PlaceAction::NewTab,
    ))
    .item(place_item(
        "Open in New Window",
        view.clone(),
        path.to_owned(),
        PlaceAction::NewWindow,
    ))
}

fn place_item(
    label: &'static str,
    view: WeakEntity<FileManager>,
    path: PathBuf,
    action: PlaceAction,
) -> PopupMenuItem {
    PopupMenuItem::new(label).on_click(move |_, w, cx| {
        let _ = view.update(cx, |this, cx| {
            this.place_action(action, path.clone(), w, cx)
        });
    })
}

fn file_open_label(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    match ext.to_ascii_lowercase().as_str() {
        "docx" | "dotx" => "Open in Word",
        "xlsx" | "csv" => "Open in Excel",
        "pptx" | "potx" => "Open in PowerPoint",
        _ => "Open",
    }
}

impl FileManager {
    pub(super) fn open_item_menu(
        &mut self,
        index: usize,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.entries.get(index).cloned() else {
            return;
        };
        if !self.selected.contains(&entry.path) {
            self.select(index, false, false, window, cx);
        }
        let targets: Vec<_> = self.selected.iter().cloned().collect();
        let single = targets.len() == 1;
        let clipboard =
            (single && entry.kind == EntryKind::Folder).then(|| crate::file_clipboard::read(cx));
        let link = (single && entry.kind == EntryKind::Symlink).then(|| {
            let path = entry.path.clone();
            cx.background_executor().spawn(async move {
                let target = std::fs::canonicalize(path).ok()?;
                Some(target.is_dir())
            })
        });
        let revision = self.revision;
        self.background_menu = Default::default();
        self.background_menu.pending = Some(cx.spawn_in(window, async move |view, cx| {
            let can_paste = if let Some(clipboard) = clipboard {
                clipboard.await.is_ok_and(|files| !files.paths.is_empty())
            } else {
                false
            };
            let link_is_folder = if let Some(link) = link {
                link.await
            } else {
                None
            };
            let _ = view.update_in(cx, |this, window, cx| {
                if revision != this.revision
                    || !this.front_tab
                    || this.search.open
                    || !this.selected.iter().eq(&targets)
                {
                    return;
                }
                let focus = this.focus.clone();
                let view = cx.weak_entity();
                let menu = PopupMenu::build(window, cx, |menu, _, _| {
                    entry_menu(
                        menu.action_context(focus),
                        view,
                        entry,
                        targets,
                        can_paste,
                        link_is_folder,
                        this,
                    )
                });
                this.background_menu.show(position, menu, window, cx);
            });
        }));
        cx.notify();
    }

    pub(super) fn open_link(
        &mut self,
        path: PathBuf,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revision = self.revision;
        let resolve = cx
            .background_executor()
            .spawn(async move { std::fs::canonicalize(path) });
        cx.spawn_in(w, async move |view, cx| {
            let result = resolve.await;
            let _ = view.update_in(cx, |this, w, cx| {
                if this.revision != revision {
                    return;
                }
                match result {
                    Ok(path) if reveal => {
                        if let Some(parent) = path.parent().map(Path::to_owned) {
                            this.reveal_on_load = Some(path);
                            if this.path == parent && this.special.is_none() {
                                this.load(w, cx);
                            } else {
                                this.go(parent, w, cx);
                            }
                        } else {
                            this.go(path, w, cx);
                        }
                    }
                    Ok(path) if path.is_dir() => this.go(path, w, cx),
                    Ok(path) => cx.open_with_system(&path),
                    Err(error) => {
                        this.error = Some(error.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

fn entry_menu(
    mut menu: PopupMenu,
    view: WeakEntity<FileManager>,
    entry: amplefile_core::FileEntry,
    paths: Vec<PathBuf>,
    can_paste: bool,
    link_is_folder: Option<bool>,
    state: &FileManager,
) -> PopupMenu {
    let several = paths.len() > 1;
    let folder = entry.kind == EntryKind::Folder;
    let link = entry.kind == EntryKind::Symlink;
    let file = entry.kind == EntryKind::File;
    let item_word = match entry.kind {
        EntryKind::Folder => "Folder",
        EntryKind::Symlink => "Link",
        _ => "File",
    };
    let rows = || {
        state
            .entries
            .iter()
            .filter(|row| state.selected.contains(&row.path))
    };
    let locked = state
        .folders
        .iter()
        .any(|f| paths.binary_search(&f.root).is_ok());
    let connected = state.special.is_none() && state.folder.is_some();
    let can_attach = connected
        && (if several {
            rows().all(|row| row.kind == EntryKind::File)
        } else {
            file
        });
    let path = entry.path;
    let action = |label: String, act: EntryAction| {
        let paths = paths.clone();
        let target = path.clone();
        let view = view.clone();
        PopupMenuItem::new(label).on_click(move |_, w, cx| {
            let _ = view.update(cx, |this, cx| {
                this.run_entry_action(act, target.clone(), paths.clone(), w, cx)
            });
        })
    };
    let add = |menu: PopupMenu, label: &'static str, act| menu.item(action(label.into(), act));

    use EntryAction::*;
    if several {
        if can_attach {
            menu = add(menu, "Attach to Chat", Attach);
        }
        menu = add(menu, "Copy Paths", CopyPaths);
    } else {
        if folder || link_is_folder == Some(true) {
            menu = add(menu, "Open Folder", Open);
        } else if link_is_folder == Some(false) || (file && opens_directly(&path)) {
            menu = add(
                menu,
                if link { "Open" } else { file_open_label(&path) },
                Open,
            );
        }
        if link_is_folder.is_some() {
            menu = add(menu, "Show Original", ShowOriginal);
        }
        if folder {
            menu = folder_navigation_menu(menu, &view, &path);
            menu = add(menu, "Open Terminal Here", OpenTerminal);
        }
        #[cfg(target_os = "linux")]
        if file {
            menu = menu.item(super::open_with::item(view.clone(), path.clone()));
        }
        #[cfg(target_os = "macos")]
        {
            menu = menu.item(place_item(
                "Show in Finder",
                view.clone(),
                path.clone(),
                PlaceAction::Reveal,
            ));
        }
        menu = menu
            .item(action(format!("Copy {item_word} Path"), CopyPaths))
            .item(action("Get Info".into(), Info).action(Box::new(GetInfo)));
    }
    if !locked {
        let named = if several {
            format!("{} Items", paths.len())
        } else {
            format!("“{}”", entry.name)
        };
        menu = menu
            .separator()
            .item(action(format!("Copy {named}"), Copy))
            .item(action(format!("Cut {named}"), Cut))
            .item(action("Duplicate".into(), Duplicate))
            .item(action(format!("Compress {named}"), Compress));
        if !several && file && is_archive(&path) {
            menu = menu.item(action(format!("Extract {named}"), Extract));
        }
    }
    if !several {
        if can_attach {
            menu = add(menu, "Attach to Chat", Attach);
        }
        if file && state.version_history_folder(&path).is_some() {
            menu = add(menu, "Version History", VersionHistory);
        }
        if folder {
            menu = add(menu.separator(), "New Folder Here…", NewFolder);
            if !locked {
                if can_paste {
                    menu = add(menu, "Paste Here", Paste);
                }
                menu = add(menu, "Add Files Here…", AddFiles);
            }
            menu = add(menu, "Refresh", RefreshFolder);
            if !locked && state.special.is_none() {
                menu = add(menu.separator(), "Connect This Folder", Connect);
            }
        }
    }
    if !locked {
        menu = menu.separator();
        if !several {
            menu = add(menu, "Rename…", Rename);
        }
        let label = if !connected {
            "Move to Trash".into()
        } else if !several {
            format!("Delete {item_word}")
        } else {
            let folders = rows()
                .filter(|entry| entry.kind == EntryKind::Folder)
                .count();
            let word = match folders {
                0 => "Files",
                count if count == paths.len() => "Folders",
                _ => "Items",
            };
            format!("Delete {} {word}", paths.len())
        };
        menu = menu.item(action(label, Trash));
    }
    menu
}

#[derive(Clone, Copy)]
enum EntryAction {
    Open,
    OpenTerminal,
    ShowOriginal,
    Info,
    CopyPaths,
    Copy,
    Cut,
    Duplicate,
    Compress,
    Extract,
    Attach,
    VersionHistory,
    NewFolder,
    Paste,
    AddFiles,
    RefreshFolder,
    Connect,
    Rename,
    Trash,
}

impl FileManager {
    fn run_entry_action(
        &mut self,
        action: EntryAction,
        target: PathBuf,
        paths: Vec<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use EntryAction::*;
        match action {
            Open if target
                .symlink_metadata()
                .is_ok_and(|data| data.is_symlink()) =>
            {
                self.open_link(target, false, w, cx)
            }
            Open => self.place_action(PlaceAction::Open, target, w, cx),
            OpenTerminal => self.terminal_here(target, w, cx),
            ShowOriginal => self.open_link(target, true, w, cx),
            Info => self.menu_info(Some(&target), w, cx),
            CopyPaths => cx.write_to_clipboard(ClipboardItem::new_string(copy_paths_text(&paths))),
            Copy | Cut => self.transfer(paths, matches!(action, Cut), cx),
            Duplicate => self.duplicate(paths, w, cx),
            Compress => self.window_action(amplefile_host::WindowAction::Compress { paths }, w, cx),
            Extract => self.extract(target, w, cx),
            Attach => {
                self.panel = true;
                self.drop_worker_files(paths, cx);
            }
            VersionHistory => self.open_version_history(&target, w, cx),
            NewFolder => self.name(file_actions::NameAction::Create { parent: target }, w, cx),
            Paste => self.paste_into(target, false, w, cx),
            AddFiles => self.pick_files_for_folder(target, w, cx),
            RefreshFolder => self.load(w, cx),
            Connect => self.connect_at(target, w, cx),
            Rename => self.name(file_actions::NameAction::Rename(target), w, cx),
            Trash => self.request_trash(paths, w, cx),
        }
    }
}

fn copy_paths_text(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n")
}

fn opens_directly(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "pdf"
                    | "docx"
                    | "dotx"
                    | "xlsx"
                    | "csv"
                    | "pptx"
                    | "potx"
                    | "txt"
                    | "md"
                    | "markdown"
                    | "rtf"
                    | "json"
                    | "xml"
                    | "png"
                    | "jpg"
                    | "jpeg"
                    | "gif"
                    | "webp"
                    | "svg"
            )
        })
}

fn is_archive(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            let lower = name.to_ascii_lowercase();
            [".zip", ".tar", ".tar.gz", ".tgz"]
                .iter()
                .any(|extension| lower.ends_with(extension))
        })
}
fn open_terminal(folder: &Path) -> io::Result<()> {
    if !folder.is_absolute() || !folder.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("Choose a folder to open in a terminal."));
    }
    let mut command;
    #[cfg(target_os = "macos")]
    {
        let mut directory = folder.as_os_str().to_owned();
        directory.push("/");
        command = Command::new("/usr/bin/open");
        command.args(["-b", "com.apple.Terminal"]).arg(directory);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let installed = |name: &std::ffi::OsStr| -> Option<PathBuf> {
            use std::os::unix::fs::PermissionsExt;
            let path = Path::new(name);
            let candidates: Vec<_> = if path.is_absolute() {
                vec![path.to_owned()]
            } else {
                env::split_paths(&env::var_os("PATH")?)
                    .filter(|d| d.is_absolute())
                    .map(|d| d.join(path))
                    .collect()
            };
            candidates.into_iter().find(|p| {
                p.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
        };
        let preferred = installed(OsString::from("xdg-terminal-exec").as_os_str()).filter(|exe| {
            Command::new(exe)
                .arg("--print-id")
                .output()
                .is_ok_and(|out| out.status.success() && !out.stdout.is_empty())
        });
        if let Some(exe) = preferred {
            command = Command::new(exe);
            let mut arg = OsString::from("--dir=");
            arg.push(folder);
            command.arg(arg);
        } else {
            let terminal = env::var_os("TERMINAL")
                .into_iter()
                .chain(
                    [
                        "ghostty",
                        "foot",
                        "kitty",
                        "alacritty",
                        "gnome-terminal",
                        "kgx",
                        "konsole",
                        "xfce4-terminal",
                        "mate-terminal",
                        "xterm",
                    ]
                    .map(OsString::from),
                )
                .find_map(|program| installed(&program))
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        "AmpleFile couldn’t find an installed terminal.",
                    )
                })?;
            command = Command::new(&terminal);
            match terminal.file_name().and_then(|v| v.to_str()) {
                Some("kitty") => {
                    command.arg("--directory").arg(folder);
                }
                Some("konsole") => {
                    command.arg("--workdir").arg(folder);
                }
                Some("alacritty") => {
                    command.arg("--working-directory").arg(folder);
                }
                Some(
                    "gnome-terminal" | "ghostty" | "foot" | "kgx" | "xfce4-terminal"
                    | "mate-terminal",
                ) => {
                    let mut arg = OsString::from("--working-directory=");
                    arg.push(folder);
                    command.arg(arg);
                }
                _ => {}
            }
        }
    }
    let mut child = command
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_paths_preserves_spaces_unicode_and_every_selected_path() {
        let paths = [
            PathBuf::from("/workspace/Project Files"),
            PathBuf::from("/workspace/Résumé.rtf"),
            PathBuf::from("/workspace/notes.txt"),
        ];
        assert_eq!(
            copy_paths_text(&paths),
            "/workspace/Project Files\n/workspace/Résumé.rtf\n/workspace/notes.txt",
        );
    }
}
