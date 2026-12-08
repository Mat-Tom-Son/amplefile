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

#[cfg(target_os = "linux")]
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

pub fn entry_menu(
    menu: PopupMenu,
    view: WeakEntity<FileManager>,
    path: PathBuf,
    kind: EntryKind,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Some(owner) = view.upgrade() else {
        return menu;
    };
    let folder = kind == EntryKind::Folder;
    let menu = menu.action_context(owner.read(cx).focus.clone());
    #[cfg(not(target_os = "linux"))]
    let menu = place_menu(menu, view.clone(), path.clone(), folder);
    #[cfg(target_os = "linux")]
    let menu = if folder {
        place_menu(menu, view.clone(), path.clone(), true)
    } else {
        let link = kind == EntryKind::Symlink;
        let selection = &owner.read(cx).selected;
        let several = selection.contains(&path) && selection.len() > 1;
        if several {
            let targets: Vec<_> = selection.iter().cloned().collect();
            menu.item(PopupMenuItem::new("Copy Paths").on_click(move |_, _, cx| {
                let paths = targets
                    .iter()
                    .map(|path| path.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("\n");
                cx.write_to_clipboard(ClipboardItem::new_string(paths));
            }))
        } else {
            let menu = menu.item(place_item(
                file_open_label(&path),
                view.clone(),
                path.clone(),
                PlaceAction::Open,
            ));
            let menu = if kind == EntryKind::File {
                menu.item(super::open_with::item(view.clone(), path.clone()))
            } else {
                menu
            };
            menu.item(place_item(
                if link {
                    "Copy Link Path"
                } else {
                    "Copy File Path"
                },
                view.clone(),
                path.clone(),
                PlaceAction::CopyPath,
            ))
        }
    };
    let info = view.clone();
    let info_path = path.clone();
    let menu = menu.item(
        PopupMenuItem::new("Get Info")
            .action(Box::new(GetInfo))
            .on_click(move |_, w, cx| {
                let _ = info.update(cx, |this, cx| this.menu_info(Some(&info_path), w, cx));
            }),
    );
    use EntryAction::*;
    let add = |menu: PopupMenu, label: &'static str, action| {
        let view = view.clone();
        let target = path.clone();
        menu.item(PopupMenuItem::new(label).on_click(move |_, w, cx| {
            let _ = view.update(cx, |this, cx| {
                let selected = if this.selected.contains(&target) {
                    this.selected.iter().cloned().collect()
                } else {
                    vec![target.clone()]
                };
                match action {
                    Copy | Cut => this.transfer(selected, matches!(action, Cut), cx),
                    Compress => this.window_action(
                        amplefile_host::WindowAction::Compress { paths: selected },
                        w,
                        cx,
                    ),
                    Extract => this.extract(target.clone(), w, cx),
                    Attach => {
                        this.panel = true;
                        this.drop_worker_files(vec![target.clone()], cx);
                    }
                    VersionHistory => this.open_version_history(&target, w, cx),
                    Rename => this.name(
                        super::file_actions::NameAction::Rename(target.clone()),
                        w,
                        cx,
                    ),
                    Trash => this.request_trash(selected, w, cx),
                }
            });
        }))
    };
    let mut menu = menu.separator();
    for (label, action) in [("Copy", Copy), ("Cut", Cut), ("Compress", Compress)] {
        menu = add(menu, label, action);
    }
    if !folder && is_archive(&path) {
        menu = add(menu, "Extract", Extract);
    }
    let view_state = owner.read(cx);
    let multiple = view_state.selected.contains(&path) && view_state.selected.len() > 1;
    if kind == EntryKind::File
        && !multiple
        && let Some(folder) = view_state.version_history_folder(&path)
    {
        if view_state.special.is_none()
            && view_state
                .folder
                .as_ref()
                .is_some_and(|current| current.id == folder.id)
        {
            menu = add(menu, "Attach to Chat", Attach);
        }
        menu = add(menu, "Version History", VersionHistory);
    }
    let menu = add(menu.separator(), "Rename…", Rename);
    add(menu, "Move to Trash", Trash)
}

#[derive(Clone, Copy)]
enum EntryAction {
    Copy,
    Cut,
    Compress,
    Extract,
    Attach,
    VersionHistory,
    Rename,
    Trash,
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
