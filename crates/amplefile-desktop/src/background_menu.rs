use super::*;
use crate::menus::MenuItems;
use gpui::{Context, Corner, DismissEvent, Pixels, Point, Subscription, anchored, deferred};
use gpui_component::menu::{PopupMenu, PopupMenuItem};

#[derive(Default)]
pub(super) struct BackgroundMenu {
    popup: Option<(Point<Pixels>, Entity<PopupMenu>, Subscription)>,
    pub(super) pending: Option<gpui::Task<()>>,
}

impl BackgroundMenu {
    pub fn render(&self) -> Option<impl IntoElement + use<>> {
        self.popup.as_ref().map(|(position, menu, _)| {
            deferred(
                anchored()
                    .position(*position)
                    .anchor(Corner::TopLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu.clone()),
            )
            .with_priority(1)
        })
    }
    pub(super) fn show(
        &mut self,
        position: Point<Pixels>,
        menu: Entity<PopupMenu>,
        window: &mut Window,
        cx: &mut Context<FileManager>,
    ) {
        let dismiss = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.background_menu.popup = None;
            this.background_menu.pending = None;
            cx.notify();
        });
        menu.focus_handle(cx).focus(window);
        self.popup = Some((position, menu, dismiss));
        cx.notify();
    }

    pub(super) fn showing(&self, menu: &gpui::WeakEntity<PopupMenu>) -> bool {
        self.popup
            .as_ref()
            .is_some_and(|(_, current, _)| current.downgrade() == *menu)
    }
}

impl FileManager {
    pub(super) fn open_selected_menu(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self
            .cursor
            .and_then(|i| self.entries.get(i))
            .filter(|entry| self.selected.contains(&entry.path))
        else {
            return false;
        };
        let path = entry.path.clone();
        let kind = entry.kind;
        let focus = self.focus.clone();
        let view = cx.weak_entity();
        let position = self
            .accessibility
            .file_menu_position(&path, w)
            .unwrap_or_else(|| gpui::point(px(self.side_width(w) + 16.), px(92.)));
        let revision = self.revision;
        // The menu builder reads the selection. Run it after the keyboard
        // handler has returned the FileManager to GPUI.
        w.defer(cx, move |w, cx| {
            if !view.upgrade().is_some_and(|entity| {
                let current = entity.read(cx);
                current.front_tab
                    && current.revision == revision
                    && current.selected.contains(&path)
            }) {
                return;
            }
            let menu = PopupMenu::build(w, cx, |menu, w, cx| {
                crate::menus::describe(
                    menu.action_context(focus.clone()),
                    "Context Menu",
                    Some(focus.clone()),
                    Some(focus),
                    w,
                    cx,
                    |menu, _, cx| crate::commands::entry_menu(menu, view.clone(), path, kind, cx),
                )
            });
            let _ = view.update(cx, |this, cx| {
                this.background_menu.show(position, menu, w, cx)
            });
        });
        true
    }

    pub(super) fn new_folder_here(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.special.is_some() || self.edits.busy || crate::dialog::active(w, cx) {
            return;
        }
        self.name(
            file_actions::NameAction::Create {
                parent: self.path.clone(),
            },
            w,
            cx,
        );
    }

    pub(super) fn menu_info(
        &mut self,
        path: Option<&Path>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected.clear();
        self.cursor =
            path.and_then(|path| self.entries.iter().position(|entry| entry.path == path));
        self.anchor = self.cursor;
        self.selected.extend(path.map(Path::to_path_buf));
        self.panel = true;
        self.show_folder_panel(false, w, cx);
        self.refresh_item_info(cx);
        cx.notify();
    }

    pub(super) fn open_background_menu(
        &mut self,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.background_menu.popup = None;
        self.selected.clear();
        self.cursor = None;
        self.anchor = None;
        self.refresh_item_info(cx);
        self.focus.focus(w);
        let read = crate::file_clipboard::read(cx);
        let revision = self.revision;
        self.background_menu.pending = Some(cx.spawn_in(w, async move |view, cx| {
            let can_paste = read
                .await
                .is_ok_and(|selection| !selection.paths.is_empty());
            let _ = view.update_in(cx, |this, w, cx| {
                if !this.front_tab
                    || revision != this.revision
                    || this.search.open
                    || this.special.is_some()
                {
                    return;
                }
                let path = this.path.clone();
                let connect =
                    !this.loading && !this.folders.iter().any(|folder| folder.root == path);
                let view = cx.weak_entity();
                let focus = this.focus.clone();
                let menu = PopupMenu::build(w, cx, |menu, w, cx| {
                    crate::menus::describe(
                        menu.action_context(focus.clone()),
                        "Context Menu",
                        Some(focus.clone()),
                        Some(focus),
                        w,
                        cx,
                        |menu, _, _| make_menu(menu, view, path, can_paste, connect),
                    )
                });
                this.background_menu.show(position, menu, w, cx);
            });
        }));
        cx.notify();
    }
}

fn make_menu(
    menu: PopupMenu,
    view: gpui::WeakEntity<FileManager>,
    path: PathBuf,
    can_paste: bool,
    connect: bool,
) -> PopupMenu {
    use file_actions::{NewFolder, PasteFiles};
    let terminal = view.clone();
    let terminal_path = path.clone();
    let copy_path = path.clone();
    let info = view.clone();
    let tab = view.clone();
    let tab_path = path.clone();
    let window_path = path.clone();
    let menu = menu
        .entry(
            PopupMenuItem::new("Open in New Tab").on_click(move |_, _, cx| {
                let _ = tab.update(cx, |_, cx| cx.emit(tabs::TabEvent::Open(tab_path.clone())));
            }),
        )
        .entry(
            PopupMenuItem::new("Open in New Window").on_click(move |_, _, cx| {
                crate::window_book::new(window_path.clone(), cx);
            }),
        )
        .entry(
            PopupMenuItem::new("Open Terminal Here").on_click(move |_, w, cx| {
                let _ = terminal.update(cx, |this, cx| {
                    this.terminal_here(terminal_path.clone(), w, cx)
                });
            }),
        )
        .entry(
            PopupMenuItem::new("Copy Folder Path").on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                    copy_path.to_string_lossy().into_owned(),
                ));
            }),
        )
        .entry(
            PopupMenuItem::new("Get Info")
                .action(Box::new(GetInfo))
                .on_click(move |_, w, cx| {
                    let _ = info.update(cx, |this, cx| this.menu_info(None, w, cx));
                }),
        )
        .separator()
        .command("New Folder Here…", Box::new(NewFolder));
    let menu = if can_paste {
        menu.command("Paste Here", Box::new(PasteFiles))
    } else {
        menu
    };
    let menu = menu.command("Refresh", Box::new(Refresh));
    if connect {
        menu.separator()
            .entry(
                PopupMenuItem::new("Connect This Folder").on_click(move |_, w, cx| {
                    let _ = view.update(cx, |this, cx| this.connect_at(path.clone(), w, cx));
                }),
            )
    } else {
        menu
    }
}
