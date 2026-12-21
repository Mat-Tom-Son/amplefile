//! Linux file-window application menu and window actions.
use super::*;
use crate::menus::{MenuButton, PopupMenu, PopupMenuItem};
use crate::semantics::Description;
use accesskit::Role;
use gpui::{WeakEntity, div};

use crate::window_commands::{ActualSize, CloseWindow, ToggleFullscreen, ZoomIn, ZoomOut};

pub(super) fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-w", CloseWindow, None),
        KeyBinding::new("f11", ToggleFullscreen, None),
        KeyBinding::new("ctrl-0", ActualSize, None),
        KeyBinding::new("ctrl-+", ZoomIn, None),
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("ctrl-shift-v", gpui_component::input::Paste, Some("Input")),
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
    let edit = MenuButton::application("Edit", focus.clone(), edit_menu).preserve_command_focus();
    let owner = view.downgrade();
    let view = MenuButton::application("View", focus.clone(), move |menu, _, cx| {
        let hidden = owner
            .upgrade()
            .is_some_and(|view| view.read(cx).browser.hidden);
        menu.command("Toggle AmpleFile Agent", Box::new(agent::ToggleAgent))
            .separator()
            .toggle("Show Hidden Files", Box::new(ShowHidden), hidden)
            .toggle("Show Tab Bar", Box::new(tabs::ToggleTabBar), show_tab_bar)
            .command("Show Previous Tab", Box::new(tabs::PriorTab))
            .command("Show Next Tab", Box::new(tabs::NextTab))
            .separator()
            .command("Actual Size", Box::new(ActualSize))
            .command("Zoom In", Box::new(ZoomIn))
            .command("Zoom Out", Box::new(ZoomOut))
            .separator()
            .command("Toggle Full Screen", Box::new(ToggleFullscreen))
    });
    let help = MenuButton::application("Help", focus, |menu, _, _| {
        menu.command("Shortcut Keys", Box::new(settings::ShowShortcuts))
            .separator()
            .command(
                format!("About AmpleFile {}", amplefile_core::identity::VERSION),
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

#[derive(Clone, Copy)]
enum EditRole {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PasteAndMatchStyle,
    Delete,
    SelectAll,
}

const EDIT_MENU: &[Option<EditRole>] = {
    use EditRole::*;
    &[
        Some(Undo),
        Some(Redo),
        None,
        Some(Cut),
        Some(Copy),
        Some(Paste),
        Some(PasteAndMatchStyle),
        Some(Delete),
        None,
        Some(SelectAll),
    ]
};

impl EditRole {
    fn label_and_shortcut(self) -> (&'static str, &'static str) {
        use EditRole::*;
        match self {
            Undo => ("Undo", "Ctrl+Z"),
            Redo => ("Redo", "Ctrl+Shift+Z"),
            Cut => ("Cut", "Ctrl+X"),
            Copy => ("Copy", "Ctrl+C"),
            Paste => ("Paste", "Ctrl+V"),
            PasteAndMatchStyle => ("Paste and Match Style", "Ctrl+Shift+V"),
            Delete => ("Delete", ""),
            SelectAll => ("Select All", "Ctrl+A"),
        }
    }

    fn command(self, input: bool) -> Option<Box<dyn gpui::Action>> {
        use EditRole::*;
        use gpui_component::input as text;
        Some(match (input, self) {
            (true, Undo) => Box::new(text::Undo),
            (true, Redo) => Box::new(text::Redo),
            (true, Cut) => Box::new(text::Cut),
            (true, Copy) => Box::new(text::Copy),
            (true, Paste | PasteAndMatchStyle) => Box::new(text::Paste),
            (true, Delete) => Box::new(text::Delete),
            (true, SelectAll) => Box::new(text::SelectAll),
            (false, Undo) => Box::new(file_actions::UndoFile),
            (false, Redo) => Box::new(file_actions::RedoFile),
            (false, Cut) => Box::new(file_actions::CutFiles),
            (false, Copy) => Box::new(file_actions::CopyFiles),
            (false, Paste) => Box::new(file_actions::PasteFiles),
            (false, SelectAll) => Box::new(super::SelectAll),
            (false, Delete | PasteAndMatchStyle) => return None,
        })
    }
}

fn edit_menu(mut menu: PopupMenu, w: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    let input = w.is_action_available(&gpui_component::input::SelectAll, cx);
    if input && let Some(focus) = w.focused(cx) {
        menu = menu.action_context(focus);
    }
    EDIT_MENU.iter().fold(menu, |menu, role| {
        let Some(role) = *role else {
            return menu.separator();
        };
        let (label, shortcut) = role.label_and_shortcut();
        menu.entry(
            PopupMenuItem::new(label)
                .shortcut_label(shortcut)
                .when_some(role.command(input), PopupMenuItem::action),
        )
    })
}

fn file_menu(
    menu: PopupMenu,
    w: &mut Window,
    cx: &mut Context<PopupMenu>,
    owner: &WeakEntity<FileManager>,
) -> PopupMenu {
    let view = owner.upgrade();
    let current = view.as_ref().map(|view| view.read(cx));
    let terminal = current.is_some_and(|view| view.nav.special.is_none());
    let new_chat =
        current.is_some_and(|view| view.nav.special.is_none() && view.nav.folder.is_some());
    let recent = current
        .map(|view| recent_folders::snapshot(cx).entries(&view.sidebar.folders))
        .unwrap_or_default();
    let owner_for_items = owner.clone();
    let terminal_owner = owner.clone();
    menu.command("New Window", Box::new(NewWindow))
        .command("New Tab", Box::new(tabs::NewTab))
        .command("New Connected Folder", Box::new(NewConnectedFolder))
        .command("Connect Folder...", Box::new(ConnectExistingFolder))
        .submenu("Open Recent", w, cx, move |mut menu, _, _| {
            let owner = owner_for_items.clone();
            for (label, id) in &recent {
                let id = id.clone();
                let owner = owner.clone();
                menu = menu.entry(PopupMenuItem::new(label.clone()).on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |view, cx| {
                        let folder = view.sidebar.folders.iter().find(|folder| folder.id == id);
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
                            recent_folders::clear(owner.clone(), cx);
                        }),
                )
        })
        .entry(
            PopupMenuItem::new("Open Terminal Here")
                .disabled(!terminal)
                .on_click(move |_, w, cx| {
                    let _ = terminal_owner.update(cx, |view, cx| {
                        if view.nav.special.is_none() {
                            view.terminal_here(view.nav.path.clone(), w, cx);
                        }
                    });
                }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_menu_matches_the_linux_application_roles() -> Result<(), serde_json::Error> {
        let released: Vec<Option<(&str, &str)>> = serde_json::from_str(include_str!(
            "../../../benchmarks/native/product-parity/file-window/edit-menu-contract.json"
        ))?;
        let preview: Vec<_> = EDIT_MENU
            .iter()
            .map(|role| role.map(EditRole::label_and_shortcut))
            .collect();
        assert_eq!(preview, released);
        Ok(())
    }
}
