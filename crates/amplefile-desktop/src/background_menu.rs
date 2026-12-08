use super::*;
use crate::file_menu::{Context as MenuContext, Kind, Request};
use gpui::{Pixels, Point};
use gpui_component::menu::PopupMenu;

impl FileManager {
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
        self.background_menu = Default::default();
        self.item_menu = Default::default();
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
                let connect = !this.loading
                    && this
                        .folder
                        .as_ref()
                        .is_none_or(|folder| folder.root != path);
                let view = cx.weak_entity();
                let focus = this.focus.clone();
                let menu = PopupMenu::build(w, cx, |menu, _, _| {
                    crate::item_menu::render(
                        menu.action_context(focus),
                        view,
                        path,
                        Vec::new(),
                        &Request {
                            context: MenuContext::Background,
                            kind: Kind::Folder,
                            name: "",
                            selection: None,
                            connected: this.folder.is_some(),
                            locked: false,
                            paste: can_paste,
                            connect,
                            reveal: cfg!(target_os = "macos"),
                        },
                    )
                });
                this.background_menu
                    .show(position, menu, w, cx, |view| &mut view.background_menu);
            });
        }));
        cx.notify();
    }
}
