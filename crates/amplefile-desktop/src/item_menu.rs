//! Item menu inputs and command dispatch. File system probes run only on menu
//! open, so ordinary drawing and scrolling never resolve links.
use super::*;
use crate::commands::PlaceAction;
use crate::file_menu::{self, Command, Context as MenuContext, Item, Kind, Request, Selection};
use crate::menus::{PopupMenu, PopupMenuItem};
use amplefile_core::EntryKind;
use gpui::{ClipboardItem, Pixels, Point, WeakEntity};

impl FileManager {
    pub(super) fn open_item_menu(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.special.is_some() {
            return;
        }
        let Some(entry) = self.browser.entries.get(index).cloned() else {
            return;
        };
        if !self.browser.selected.contains(&entry.path) {
            self.select(index, false, false, window, cx);
        }
        let targets: Vec<_> = self.browser.selected.iter().cloned().collect();
        let several = targets.len() > 1;
        let clipboard =
            (!several && entry.kind == EntryKind::Folder).then(|| crate::file_clipboard::read(cx));
        let (folders, links) = if several {
            let mut folders = 0;
            let mut links = Vec::new();
            for row in self
                .browser
                .entries
                .iter()
                .filter(|row| self.browser.selected.contains(&row.path))
            {
                match row.kind {
                    EntryKind::Folder => folders += 1,
                    EntryKind::Symlink => links.push(row.path.clone()),
                    _ => {}
                }
            }
            (folders, links)
        } else {
            (0, Vec::new())
        };
        let probe = cx.background_executor().spawn({
            let path = entry.path.clone();
            async move {
                let kind = match entry.kind {
                    EntryKind::Folder => Kind::Folder,
                    EntryKind::Symlink => match std::fs::metadata(path) {
                        Ok(metadata) if metadata.is_dir() => Kind::FolderLink,
                        Ok(_) => Kind::FileLink,
                        Err(_) => Kind::BrokenLink,
                    },
                    _ => Kind::File,
                };
                (
                    kind,
                    folders + links.iter().filter(|path| path.is_dir()).count(),
                )
            }
        });
        let revision = self.nav.load_revision;
        self.browser.background_menu = Default::default();
        self.browser.item_menu = Default::default();
        self.browser.item_menu.pending = Some(cx.spawn_in(window, async move |view, cx| {
            let paste = match clipboard {
                Some(read) => read.await.is_ok_and(|files| !files.paths.is_empty()),
                None => false,
            };
            let (kind, folders) = probe.await;
            let _ = view.update_in(cx, |this, window, cx| {
                if revision != this.nav.load_revision
                    || !this.nav.front_tab
                    || this.search.has_query
                    || !this.browser.selected.iter().eq(&targets)
                {
                    return;
                }
                let locked = this
                    .sidebar
                    .folders
                    .iter()
                    .any(|folder| targets.binary_search(&folder.root).is_ok());
                let request = Request {
                    context: MenuContext::Item,
                    kind,
                    name: &entry.name,
                    selection: several.then_some(Selection {
                        files: targets.len() - folders,
                        folders,
                    }),
                    connected: this.nav.folder.is_some(),
                    locked,
                    paste,
                    connect: kind == Kind::Folder,
                    reveal: cfg!(target_os = "macos"),
                };
                let focus = this.focus.clone();
                let menu = build_popup(
                    window,
                    cx,
                    focus,
                    view.clone(),
                    entry.path,
                    targets,
                    &request,
                );
                if keyboard {
                    menu.update(cx, |menu, _| menu.show_keyboard_focus());
                }
                this.browser
                    .item_menu
                    .show(position, menu, window, cx, |view| {
                        &mut view.browser.item_menu
                    });
            });
        }));
        cx.notify();
    }

    fn run_file_menu(
        &mut self,
        command: Command,
        target: PathBuf,
        paths: Vec<PathBuf>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Command::*;
        match command {
            Open if target
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.is_symlink()) =>
            {
                self.open_link(target, false, w, cx)
            }
            Open => self.place_action(PlaceAction::Open, target, w, cx),
            OpenInNewTab => self.place_action(PlaceAction::NewTab, target, w, cx),
            OpenInNewWindow => self.place_action(PlaceAction::NewWindow, target, w, cx),
            OpenTerminal => self.terminal_here(target, w, cx),
            Reveal => cx.reveal_path(&target),
            ShowOriginal => self.open_link(target, true, w, cx),
            GetInfo => self.menu_info((!paths.is_empty()).then_some(target.as_path()), w, cx),
            CopyPath => {
                let payload = if paths.is_empty() {
                    target.to_string_lossy().into_owned()
                } else {
                    paths
                        .iter()
                        .map(|path| path.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                cx.write_to_clipboard(ClipboardItem::new_string(payload));
                self.announce_paths_copied(paths.len() > 1, cx);
            }
            Copy | Cut => self.transfer(paths, command == Cut, cx),
            Duplicate => self.duplicate(paths, w, cx),
            Compress => self.window_action(amplefile_host::WindowAction::Compress { paths }, w, cx),
            Extract => self.extract(target, w, cx),
            VersionHistory => self.open_version_history(&target, w, cx),
            NewFolder => self.name(file_actions::NameAction::Create { parent: target }, w, cx),
            Paste => self.paste_into(target, false, w, cx),
            Refresh => self.load(w, cx),
            GiveWorker => self.connect_at_in(
                target,
                self.nav.folder.as_ref().map(|folder| folder.id.clone()),
                w,
                cx,
            ),
            Rename => self.name(file_actions::NameAction::Rename(target), w, cx),
            Delete => self.request_trash(paths, w, cx),
            NewFolderWithSelection => self.window_action(
                amplefile_host::WindowAction::NewFolderWithSelection { paths },
                w,
                cx,
            ),
            OpenWith => {}
        }
    }
}

pub(super) fn build_popup(
    window: &mut Window,
    cx: &mut App,
    focus: FocusHandle,
    view: WeakEntity<FileManager>,
    target: PathBuf,
    paths: Vec<PathBuf>,
    request: &Request<'_>,
) -> Entity<PopupMenu> {
    PopupMenu::build(window, cx, |menu, _, _| {
        render(menu.action_context(focus), view, target, paths, request)
    })
}

pub(super) fn render(
    mut menu: PopupMenu,
    view: WeakEntity<FileManager>,
    target: PathBuf,
    paths: Vec<PathBuf>,
    request: &Request<'_>,
) -> PopupMenu {
    let paths = std::rc::Rc::new(paths);
    for item in file_menu::items(request) {
        match item {
            Item::Separator => menu = menu.separator(),
            Item::Item {
                command: Command::OpenWith,
                ..
            } => {
                #[cfg(target_os = "linux")]
                {
                    menu = menu.entry(crate::open_with::item(view.clone(), target.clone()));
                }
            }
            Item::Item { label, command } => {
                let view = view.clone();
                let target = target.clone();
                let paths = paths.clone();
                menu = menu.entry(PopupMenuItem::new(label).on_click(move |_, w, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.run_file_menu(command, target.clone(), paths.to_vec(), w, cx)
                    });
                }));
            }
        }
    }
    menu
}
