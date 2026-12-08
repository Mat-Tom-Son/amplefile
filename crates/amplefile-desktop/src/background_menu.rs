use super::*;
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
    pub(super) fn new_folder_here(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.name(
            file_actions::NameAction::Create {
                parent: self.path.clone(),
                dir: true,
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
                let menu = PopupMenu::build(w, cx, |menu, _, _| {
                    make_menu(menu.action_context(focus), view, path, can_paste, connect)
                });
                this.background_menu.show(position, menu, w, cx);
            });
        }));
        cx.notify();
    }

    fn add_files_here(&mut self, destination: PathBuf, w: &Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add Files Here…".into()),
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = picker.await;
            let _ = view.update_in(cx, |this, w, cx| match result {
                Ok(Ok(Some(paths))) => this.review_transfer(paths, destination, false, w, cx),
                Ok(Err(error)) => {
                    this.error = Some(error.to_string());
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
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
    let add = view.clone();
    let add_path = path.clone();
    let tab = view.clone();
    let tab_path = path.clone();
    let window_path = path.clone();
    let menu = menu
        .item(
            PopupMenuItem::new("Open in New Tab").on_click(move |_, _, cx| {
                let _ = tab.update(cx, |_, cx| cx.emit(tabs::TabEvent::Open(tab_path.clone())));
            }),
        )
        .item(
            PopupMenuItem::new("Open in New Window").on_click(move |_, _, cx| {
                crate::window_book::new(window_path.clone(), cx);
            }),
        )
        .item(
            PopupMenuItem::new("Open Terminal Here").on_click(move |_, w, cx| {
                let _ = terminal.update(cx, |this, cx| {
                    this.terminal_here(terminal_path.clone(), w, cx)
                });
            }),
        )
        .item(
            PopupMenuItem::new("Copy Folder Path").on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                    copy_path.to_string_lossy().into_owned(),
                ));
            }),
        )
        .item(
            PopupMenuItem::new("Get Info")
                .action(Box::new(GetInfo))
                .on_click(move |_, w, cx| {
                    let _ = info.update(cx, |this, cx| this.menu_info(None, w, cx));
                }),
        )
        .separator()
        .menu("New Folder Here…", Box::new(NewFolder));
    let menu = if can_paste {
        menu.menu("Paste Here", Box::new(PasteFiles))
    } else {
        menu
    };
    let menu = menu
        .item(
            PopupMenuItem::new("Add Files Here…").on_click(move |_, w, cx| {
                let _ = add.update(cx, |this, cx| this.add_files_here(add_path.clone(), w, cx));
            }),
        )
        .menu("Refresh", Box::new(Refresh));
    if connect {
        menu.separator()
            .item(
                PopupMenuItem::new("Connect This Folder").on_click(move |_, w, cx| {
                    let _ = view.update(cx, |this, cx| this.connect_at(path.clone(), w, cx));
                }),
            )
    } else {
        menu
    }
}
