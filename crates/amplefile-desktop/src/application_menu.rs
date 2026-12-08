//! Linux file-window application menu and window actions.
use super::*;
use crate::menus::{MenuButton, MenuItems};
use crate::semantics::Description;
use accesskit::Role;
use gpui::{Div, WeakEntity, div};
use gpui_component::menu::{PopupMenu, PopupMenuItem};

actions!(application_menu, [CloseWindow, ToggleFullscreen]);

pub(super) fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-w", CloseWindow, None),
        KeyBinding::new("f11", ToggleFullscreen, None),
    ]);
}

pub(super) fn bar(
    view: &Entity<FileManager>,
    show_tab_bar: bool,
    cx: &App,
) -> impl IntoElement + use<> {
    let focus = view.read(cx).focus.clone();
    let owner = view.downgrade();
    let file = MenuButton::application("File", focus.clone(), move |menu, w, cx| {
        file_menu(menu, w, cx, &owner)
    });
    let edit = MenuButton::application("Edit", focus.clone(), |menu, _, _| {
        menu.command("Undo", Box::new(file_actions::UndoFile))
            .command("Redo", Box::new(file_actions::RedoFile))
            .separator()
            .command("Cut", Box::new(file_actions::CutFiles))
            .command("Copy", Box::new(file_actions::CopyFiles))
            .command("Paste", Box::new(file_actions::PasteFiles))
            .command("Delete", Box::new(file_actions::TrashFiles))
            .separator()
            .command("Select All", Box::new(SelectAll))
    });
    let owner = view.downgrade();
    let view = MenuButton::application("View", focus.clone(), move |menu, _, cx| {
        let hidden = owner.upgrade().is_some_and(|view| view.read(cx).hidden);
        menu.command("Toggle AmpleFile Agent", Box::new(agent::ToggleAgent))
            .separator()
            .toggle("Show Hidden Files", Box::new(ShowHidden), hidden)
            .toggle("Show Tab Bar", Box::new(tabs::ToggleTabBar), show_tab_bar)
            .command("Show Previous Tab", Box::new(tabs::PriorTab))
            .command("Show Next Tab", Box::new(tabs::NextTab))
            .separator()
            .command("Toggle Full Screen", Box::new(ToggleFullscreen))
    });
    let help = MenuButton::application("Help", focus, |menu, _, _| {
        menu.command("Shortcut Keys", Box::new(settings::ShowShortcuts))
            .separator()
            .command(
                concat!("About AmpleFile ", env!("CARGO_PKG_VERSION")),
                Box::new(settings::AboutAmpleFile),
            )
    });
    Description::new("application-menu", Role::MenuBar, "Application Menu").wrap(
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(file)
            .child(edit)
            .child(view)
            .child(help),
    )
}

fn file_menu(
    menu: PopupMenu,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
    owner: &WeakEntity<FileManager>,
) -> PopupMenu {
    let view = owner.upgrade();
    let current = view.as_ref().map(|view| view.read(cx));
    let terminal = current.is_some_and(|view| view.special.is_none() && !view.folder_unavailable);
    let new_chat = current.is_some_and(|view| view.special.is_none() && view.folder.is_some());
    let recent = current
        .map(|view| recent_entries(&view.state, &view.folders))
        .unwrap_or_default();
    let owner_for_items = owner.clone();
    menu.command("New Window", Box::new(NewWindow))
        .command("New Tab", Box::new(tabs::NewTab))
        .command("New Connected Folder", Box::new(NewConnectedFolder))
        .command("Connect Folder...", Box::new(ConnectExistingFolder))
        .submenu("Open Recent", w, cx, move |menu, w, cx| {
            let owner = owner_for_items.clone();
            crate::menus::describe(menu, "Open Recent", None, None, w, cx, |mut menu, _, _| {
                for (label, id) in &recent {
                    let id = id.clone();
                    let owner = owner.clone();
                    menu =
                        menu.entry(PopupMenuItem::new(label.clone()).on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                let folder = view.folders.iter().find(|folder| folder.id == id);
                                if let Some(folder) = folder {
                                    view.go(folder.root.clone(), w, cx);
                                }
                            });
                        }));
                }
                menu.when(!recent.is_empty(), |menu| menu.separator())
                    .entry(
                        PopupMenuItem::new("Clear Menu")
                            .disabled(recent.is_empty())
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    if let Err(error) = save_recents(&view.state, &[]) {
                                        view.error = Some(error.to_string());
                                        cx.notify();
                                    }
                                });
                            }),
                    )
            })
        })
        .entry(
            PopupMenuItem::new("Open Terminal Here")
                .action(Box::new(commands::Terminal))
                .disabled(!terminal),
        )
        .separator()
        .entry(
            PopupMenuItem::new("New Chat")
                .action(Box::new(NewWorkerChat))
                .disabled(!new_chat),
        )
        .command("Refresh", Box::new(Refresh))
        .command("Get Info", Box::new(GetInfo))
        .separator()
        .command("Settings...", Box::new(settings::OpenSettings))
        .separator()
        .command("Close Tab", Box::new(tabs::CloseTab))
        .command("Close Window", Box::new(CloseWindow))
        .command("Quit", Box::new(Quit))
}

fn recent_path(state: &Path) -> PathBuf {
    state.join("native-window/recent-connected-folders.json")
}

fn load_recents(state: &Path) -> Vec<String> {
    preferences::read(&recent_path(state))
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn save_recents(state: &Path, ids: &[String]) -> std::io::Result<()> {
    preferences::write(&recent_path(state), &ids)
}

pub(super) fn record_recent(state: &Path, folder: &ConnectedFolder) {
    let mut ids = load_recents(state);
    if ids.first() == Some(&folder.id) {
        return;
    }
    ids.retain(|id| id != &folder.id);
    ids.insert(0, folder.id.clone());
    ids.truncate(10);
    if let Err(error) = save_recents(state, &ids) {
        eprintln!("Could not save Open Recent: {error}");
    }
}

fn recent_entries(state: &Path, registry: &[ConnectedFolder]) -> Vec<(String, String)> {
    let ids = load_recents(state);
    let folders: Vec<_> = ids
        .iter()
        .filter_map(|id| registry.iter().find(|f| &f.id == id))
        .collect();
    let home = env::var_os("HOME").map(PathBuf::from);
    folders
        .iter()
        .map(|folder| {
            let mut label = folder.name.clone();
            if folders.iter().filter(|f| f.name == folder.name).count() > 1 {
                let path = home
                    .as_ref()
                    .and_then(|home| folder.root.strip_prefix(home).ok())
                    .map_or_else(|| folder.root.clone(), |path| Path::new("~").join(path));
                label.push_str(&format!(" ({})", path.display()));
            }
            (label, folder.id.clone())
        })
        .collect()
}

pub(super) fn window_actions(body: Div) -> Div {
    body.on_action(|_: &CloseWindow, w, _| w.remove_window())
        .on_action(|_: &ToggleFullscreen, w, _| w.toggle_fullscreen())
}
