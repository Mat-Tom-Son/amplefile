use super::*;
use crate::file_menu::{Context as MenuContext, Kind, Request};
use gpui::{Pixels, Point};

impl FileManager {
    pub(super) fn new_folder_here(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav.special.is_some()
            || self.browser.name_editor.busy
            || crate::dialog::active(w, cx)
        {
            return;
        }
        self.name(
            file_actions::NameAction::Create {
                parent: self.nav.path.clone(),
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
        self.browser.selected.clear();
        self.browser.cursor = path.and_then(|path| {
            self.browser
                .entries
                .iter()
                .position(|entry| entry.path == path)
        });
        self.browser.anchor = self.browser.cursor;
        self.browser.selected.extend(path.map(Path::to_path_buf));
        self.inspector.visible = true;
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
        self.browser.background_menu = Default::default();
        self.browser.item_menu = Default::default();
        self.browser.selected.clear();
        self.browser.cursor = None;
        self.browser.anchor = None;
        self.refresh_item_info(cx);
        self.focus.focus(w);
        let read = crate::file_clipboard::read(cx);
        let revision = self.nav.load_revision;
        self.browser.background_menu.pending = Some(cx.spawn_in(w, async move |view, cx| {
            let can_paste = read
                .await
                .is_ok_and(|selection| !selection.paths.is_empty());
            let _ = view.update_in(cx, |this, w, cx| {
                if !this.nav.front_tab
                    || revision != this.nav.load_revision
                    || this.search.has_query
                    || this.nav.special.is_some()
                {
                    return;
                }
                let path = this.nav.path.clone();
                let connect = !this.nav.loading
                    && this
                        .nav
                        .folder
                        .as_ref()
                        .is_none_or(|folder| folder.root != path);
                let view = cx.weak_entity();
                let focus = this.focus.clone();
                let request = Request {
                    context: MenuContext::Background,
                    kind: Kind::Folder,
                    name: "",
                    selection: None,
                    connected: this.nav.folder.is_some(),
                    locked: false,
                    paste: can_paste,
                    connect,
                    reveal: cfg!(target_os = "macos"),
                };
                let menu =
                    crate::item_menu::build_popup(w, cx, focus, view, path, Vec::new(), &request);
                this.browser
                    .background_menu
                    .show(position, menu, w, cx, |view| {
                        &mut view.browser.background_menu
                    });
            });
        }));
        cx.notify();
    }
}
