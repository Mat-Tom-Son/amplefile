use super::*;
use crate::menus::{PopupMenu, PopupMenuItem};
use gpui::WeakEntity;
use std::path::Path;

actions!(
    folder_actions,
    [OpenInNewTab, OpenInNewWindow, Reveal, Terminal, CopyPath]
);

#[derive(Copy, Clone)]
pub(super) enum PlaceAction {
    Open,
    NewTab,
    NewWindow,
    Reveal,
    Terminal,
    CopyPath,
}
impl FileManager {
    fn selected_path(&self) -> PathBuf {
        self.browser
            .cursor
            .and_then(|i| self.browser.entries.get(i))
            .filter(|f| self.browser.selected.contains(&f.path))
            .map_or_else(|| self.nav.path.clone(), |f| f.path.clone())
    }
    pub(super) fn place_action(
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
            PlaceAction::CopyPath => self.copy_path_segment(&path, cx),
            PlaceAction::Terminal => {
                let run = cx
                    .background_executor()
                    .spawn(async move { amplefile_platform::terminal::open(&path) });
                cx.spawn(async move |this, cx| {
                    if let Err(e) = run.await {
                        let _ = this.update(cx, |this, cx| {
                            this.chrome.operation_notice =
                                Some(OperationNotice::Error(e.to_string()));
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
        if let Some(place) = self.nav.special {
            // Neither special view has a current folder. The retained path is
            // navigation history, never the implicit target of a menu action.
            return ui.when(
                place == SpecialPlace::Recents
                    && !self.search.has_query
                    && self.browser.single_selected_entry().is_some(),
                |ui| {
                    ui.on_action(cx.listener(|this, _: &Reveal, _, cx| {
                        if let Some(entry) = this.browser.single_selected_entry() {
                            cx.reveal_path(&entry.path);
                        }
                    }))
                },
            );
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
            if this.nav.special.is_none() {
                this.terminal_here(this.nav.path.clone(), w, cx)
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
        menu = menu.entry(place_item(label, view.clone(), path.clone(), action));
    }
    menu
}

pub(super) fn folder_navigation_menu(
    menu: PopupMenu,
    view: &WeakEntity<FileManager>,
    path: &Path,
) -> PopupMenu {
    menu.entry(place_item(
        "Open in New Tab",
        view.clone(),
        path.to_owned(),
        PlaceAction::NewTab,
    ))
    .entry(place_item(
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
