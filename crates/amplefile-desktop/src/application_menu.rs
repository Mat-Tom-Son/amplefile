//! Linux file-window application menu and window actions.
use super::*;

actions!(application_menu, [CloseWindow, ToggleFullscreen]);

pub(super) fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-w", CloseWindow, None),
        KeyBinding::new("f11", ToggleFullscreen, None),
    ]);
    cx.set_menus(vec![
        Menu {
            name: "File".into(),
            items: vec![
                MenuItem::action("New Window", NewWindow),
                MenuItem::action("New Tab", tabs::NewTab),
                MenuItem::action("New Connected Folder", NewConnectedFolder),
                MenuItem::action("Connect Folder...", ConnectExistingFolder),
                MenuItem::action("Open Terminal Here", commands::Terminal),
                MenuItem::separator(),
                MenuItem::action("New Chat", NewWorkerChat),
                MenuItem::action("Refresh", Refresh),
                MenuItem::action("Get Info", GetInfo),
                MenuItem::separator(),
                MenuItem::action("Settings...", settings::OpenSettings),
                MenuItem::separator(),
                MenuItem::action("Close Tab", tabs::CloseTab),
                MenuItem::action("Close Window", CloseWindow),
                MenuItem::action("Quit", Quit),
            ],
        },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::action("Undo", file_actions::UndoFile),
                MenuItem::action("Redo", file_actions::RedoFile),
                MenuItem::separator(),
                MenuItem::action("Cut", file_actions::CutFiles),
                MenuItem::action("Copy", file_actions::CopyFiles),
                MenuItem::action("Paste", file_actions::PasteFiles),
                MenuItem::action("Delete", file_actions::TrashFiles),
                MenuItem::separator(),
                MenuItem::action("Select All", SelectAll),
            ],
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Toggle AmpleFile Agent", agent::ToggleAgent),
                MenuItem::separator(),
                MenuItem::action("Show Hidden Files", ShowHidden),
                MenuItem::action("Show Tab Bar", tabs::ToggleTabBar),
                MenuItem::action("Show Previous Tab", tabs::PriorTab),
                MenuItem::action("Show Next Tab", tabs::NextTab),
                MenuItem::separator(),
                MenuItem::action("Toggle Full Screen", ToggleFullscreen),
            ],
        },
        Menu {
            name: "Help".into(),
            items: vec![
                MenuItem::action("Shortcut Keys", settings::ShowShortcuts),
                MenuItem::separator(),
                MenuItem::action("About AmpleFile", settings::AboutAmpleFile),
            ],
        },
    ]);
}

pub(super) fn window_actions(body: gpui::Div) -> gpui::Div {
    body.on_action(|_: &CloseWindow, w, _| w.remove_window())
        .on_action(|_: &ToggleFullscreen, w, _| w.toggle_fullscreen())
}
