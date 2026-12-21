//! macOS owns the application menu and the Window list. Each command follows
//! the focused control, including when a native file panel is open.
use super::*;
use crate::window_commands::{ActualSize, CloseWindow, ToggleFullscreen, ZoomIn, ZoomOut};
use gpui::{Action, Div, Menu, MenuItem as Item, OsAction, SystemMenuType};
use gpui_component::input;
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;

mod dynamic;
pub(super) use dynamic::{registry_changed, view_checks};

actions!(
    mac_menu,
    [
        Hide,
        HideOthers,
        ShowAll,
        BringAllToFront,
        Minimize,
        ZoomWindow,
        DuplicateSelection,
        RenameSelection,
        DeleteSelection
    ]
);

pub(super) fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullscreen, None),
        KeyBinding::new("cmd-0", ActualSize, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
    ]);
    cx.on_action(|_: &Hide, cx| after_dispatch(cx, |app| app.hide(None)));
    cx.on_action(|_: &HideOthers, cx| after_dispatch(cx, |app| app.hideOtherApplications(None)));
    cx.on_action(|_: &ShowAll, cx| after_dispatch(cx, |app| app.unhideAllApplications(None)));
    cx.on_action(|_: &BringAllToFront, cx| after_dispatch(cx, |app| app.arrangeInFront(None)));
    cx.set_menus(menus(amplefile_platform::mac_update::enrolled()));
    dynamic::install(cx);
}

// Activation notifications can reenter GPUI before the current action ends.
fn after_dispatch(cx: &App, action: fn(&NSApplication)) {
    cx.foreground_executor()
        .spawn(async move {
            if let Some(main) = MainThreadMarker::new() {
                action(&NSApplication::sharedApplication(main));
            }
        })
        .detach();
}

pub(super) fn window_actions(
    body: Div,
    tabs: &tabs::FileTabs,
    cx: &mut Context<tabs::FileTabs>,
) -> Div {
    let body = if tabs.dialogs.read(cx).is_active() {
        body
    } else {
        dynamic::actions(body, cx)
    };
    body.on_action(|_: &Minimize, window, _| window.minimize_window())
        .on_action(|_: &ZoomWindow, window, _| window.zoom_window())
}

// The Edit menu uses the same selectors that AppKit panels and GPUI inputs
// expect. Only the focused file list may translate those actions to files.
fn in_list<A: Action, F: Action>(
    focus: &FocusHandle,
    action: F,
) -> impl Fn(&A, &mut Window, &mut App) + use<A, F> {
    let focus = focus.clone();
    move |_, window, cx| {
        if focus.is_focused(window) {
            window.dispatch_action(action.boxed_clone(), cx);
        }
    }
}

pub(super) fn file_edits(list: Div, focus: &FocusHandle, special: Option<SpecialPlace>) -> Div {
    let list = list
        .on_action(in_list::<input::Copy, _>(focus, file_actions::CopyFiles))
        .on_action(in_list::<input::SelectAll, _>(focus, SelectAll));
    if special.is_some() {
        return list;
    }
    list.on_action(in_list::<input::Undo, _>(focus, file_actions::UndoFile))
        .on_action(in_list::<input::Redo, _>(focus, file_actions::RedoFile))
        .on_action(in_list::<input::Cut, _>(focus, file_actions::CutFiles))
        .on_action(in_list::<input::Paste, _>(focus, file_actions::PasteFiles))
        .on_action(in_list::<DuplicateSelection, _>(
            focus,
            file_actions::DuplicateFiles,
        ))
        .on_action(in_list::<RenameSelection, _>(
            focus,
            file_actions::RenameFile,
        ))
        .on_action(in_list::<DeleteSelection, _>(
            focus,
            file_actions::TrashFiles,
        ))
}

fn menus(updates: bool) -> Vec<Menu> {
    let mut app = vec![Item::action("About AmpleFile", settings::AboutAmpleFile)];
    if updates {
        app.push(Item::action(
            "Check for Updates…",
            settings::CheckForUpdates,
        ));
    }
    app.extend([
        Item::separator(),
        Item::action("Settings…", settings::OpenSettings),
        Item::separator(),
        Item::os_submenu("Services", SystemMenuType::Services),
        Item::separator(),
        Item::action("Hide AmpleFile", Hide),
        Item::action("Hide Others", HideOthers),
        Item::action("Show All", ShowAll),
        Item::separator(),
        Item::action("Quit AmpleFile", Quit),
    ]);
    vec![
        Menu {
            name: "AmpleFile".into(),
            items: app,
        },
        Menu {
            name: "File".into(),
            items: vec![
                Item::action("New Window", NewWindow),
                Item::action("New Tab", tabs::NewTab),
                Item::action("New Folder…", file_actions::NewFolder),
                Item::action("New Connected Folder…", NewConnectedFolder),
                Item::action("New Chat", NewWorkerChat),
                Item::separator(),
                Item::action("Open Folder…", OpenFolder),
                dynamic::open_recent(),
                Item::action("Connect Folder…", ConnectExistingFolder),
                Item::action("Connect This Folder", ConnectFolder),
                Item::action("Open in New Tab", commands::OpenInNewTab),
                Item::action("Open in New Window", commands::OpenInNewWindow),
                Item::action("Open Terminal Here", commands::Terminal),
                Item::separator(),
                Item::action("Get Info", GetInfo),
                Item::action("Show in Finder", commands::Reveal),
                Item::action("Save Checkpoint", file_actions::SaveCheckpoint),
                Item::separator(),
                Item::action("Duplicate", DuplicateSelection),
                Item::action("Rename…", RenameSelection),
                Item::action("Delete Selected Items", DeleteSelection),
                Item::separator(),
                Item::action("Close Tab", tabs::CloseTab),
                Item::action("Close Window", CloseWindow),
            ],
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                Item::os_action("Undo", input::Undo, OsAction::Undo),
                Item::os_action("Redo", input::Redo, OsAction::Redo),
                Item::separator(),
                Item::os_action("Cut", input::Cut, OsAction::Cut),
                Item::os_action("Copy", input::Copy, OsAction::Copy),
                Item::os_action("Paste", input::Paste, OsAction::Paste),
                Item::action("Delete", input::Delete),
                Item::separator(),
                Item::os_action("Select All", input::SelectAll, OsAction::SelectAll),
            ],
        },
        Menu {
            name: "View".into(),
            items: vec![
                Item::action("Refresh", Refresh),
                Item::action("Show Hidden Files", ShowHidden),
                Item::action("Show Tab Bar", tabs::ToggleTabBar),
                Item::action("Show Previous Tab", tabs::PriorTab),
                Item::action("Show Next Tab", tabs::NextTab),
                Item::separator(),
                Item::action("Search", search::FindFiles),
                Item::action("Show or Hide Panel", TogglePanel),
                Item::action("Toggle AmpleFile Agent", agent::ToggleAgent),
                Item::separator(),
                Item::action("Actual Size", ActualSize),
                Item::action("Zoom In", ZoomIn),
                Item::action("Zoom Out", ZoomOut),
                Item::action("Toggle Full Screen", ToggleFullscreen),
            ],
        },
        Menu {
            name: "Go".into(),
            items: vec![
                Item::action("Back", Back),
                Item::action("Forward", Forward),
                Item::action("Enclosing Folder", Up),
                Item::separator(),
                Item::action("Go to Folder…", GoToFolder),
                Item::action("Trash", file_actions::OpenTrash),
            ],
        },
        Menu {
            name: "Window".into(),
            items: vec![
                Item::action("Minimize", Minimize),
                Item::action("Zoom", ZoomWindow),
                Item::separator(),
                Item::action("Bring All to Front", BringAllToFront),
            ],
        },
        Menu {
            name: "Help".into(),
            items: vec![Item::action("Shortcut Keys", settings::ShowShortcuts)],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_menu_is_native_and_only_distribution_offers_updates() {
        for enrolled in [true, false] {
            let bar = menus(enrolled);
            let labels = bar.iter().map(|m| m.name.as_ref()).collect::<Vec<&str>>();
            assert_eq!(
                labels,
                ["AmpleFile", "File", "Edit", "View", "Go", "Window", "Help"]
            );
            let has = |menu: &str, item: &str| {
                bar.iter().any(|m| {
                    m.name.as_ref() == menu
                        && m.items.iter().any(
                            |i| matches!(i, Item::Action { name, .. } if name.as_ref() == item),
                        )
                })
            };
            assert_eq!(has("AmpleFile", "Check for Updates…"), enrolled);
            assert!(has("File", "Close Window") && has("File", "Close Tab"));
            assert!(has("View", "Actual Size") && has("Window", "Zoom"));
            assert!(has("Window", "Minimize") && has("Window", "Bring All to Front"));
            assert!(has("Edit", "Select All") && has("Edit", "Delete"));
            assert!(!has("Edit", "Delete Selected Items"));
            assert_eq!(
                bar[2]
                    .items
                    .iter()
                    .filter(|i| matches!(
                        i,
                        Item::Action {
                            os_action: Some(_),
                            ..
                        }
                    ))
                    .count(),
                6
            );
        }
    }
}
