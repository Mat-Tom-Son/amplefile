//! Linux file-window application menu and window actions.
use super::*;
use crate::menus::{MenuButton, PopupMenu, PopupMenuItem};
use crate::semantics::Description;
use accesskit::Role;
use gpui::{Div, WeakEntity, div};
use std::sync::{Arc, Mutex};

actions!(
    application_menu,
    [CloseWindow, ToggleFullscreen, ActualSize, ZoomIn, ZoomOut]
);

// Electron's menu roles take half a Chromium zoom level per invocation.
const MIN_ZOOM_STEP: i8 = -16;
const MAX_ZOOM_STEP: i8 = 18;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 5.0;

#[derive(Clone, Copy, Default)]
struct ZoomLevel(i8);

impl gpui::Global for ZoomLevel {}

impl ZoomLevel {
    fn stepped(self, step: i8) -> Self {
        Self((self.0 + step).clamp(MIN_ZOOM_STEP, MAX_ZOOM_STEP))
    }

    fn scale(self) -> f32 {
        1.2_f64
            .powf(f64::from(self.0) / 2.)
            .clamp(f64::from(MIN_ZOOM), f64::from(MAX_ZOOM)) as f32
    }
}

pub(super) fn apply_zoom(window: &mut Window, cx: &App) {
    window.set_content_scale(
        cx.try_global::<ZoomLevel>()
            .copied()
            .unwrap_or_default()
            .scale(),
    );
}

fn zoom(window: &mut Window, cx: &mut App, delta: Option<i8>) {
    let level = delta.map_or_else(ZoomLevel::default, |step| {
        cx.try_global::<ZoomLevel>()
            .copied()
            .unwrap_or_default()
            .stepped(step)
    });
    cx.set_global(level);
    let current = window.window_handle();
    window.set_content_scale(level.scale());
    for handle in cx.windows().into_iter().filter(|handle| *handle != current) {
        let _ = handle.update(cx, |_, other, _| other.set_content_scale(level.scale()));
    }
}

pub(super) fn bind(state: &Path, cx: &mut App) {
    RecentFolders::install(state, cx);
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
        .map(|view| recent_entries(&cx.global::<RecentFolders>().ids(), &view.sidebar.folders))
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
                            let (answer, result) = async_channel::bounded(1);
                            if !cx
                                .global::<RecentFolders>()
                                .send(RecentChange::Clear(answer))
                            {
                                return;
                            }
                            let owner = owner.clone();
                            cx.spawn(async move |cx| {
                                if let Ok(Err(error)) = result.recv().await {
                                    let _ = owner.update(cx, |view, cx| {
                                        view.chrome.error = Some(error.to_string());
                                        cx.notify();
                                    });
                                }
                            })
                            .detach();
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

enum RecentChange {
    Visit(String),
    Clear(async_channel::Sender<std::io::Result<()>>),
}

struct RecentFolders {
    saved: Arc<Mutex<Vec<String>>>,
    changes: async_channel::Sender<RecentChange>,
}

impl gpui::Global for RecentFolders {}

impl RecentFolders {
    fn install(state: &Path, cx: &mut App) {
        let released = amplefile_core::identity::RELEASED_LINUX;
        let path = state.join(if released {
            "recent-connected-folders.json"
        } else {
            "native-window/recent-connected-folders.json"
        });
        let (changes, queue) = async_channel::unbounded();
        let saved = Arc::new(Mutex::new(Vec::new()));
        let snapshot = saved.clone();
        let (finished, done) = async_channel::bounded(1);
        cx.background_executor()
            .spawn(async move {
                let mut ids = read_recent(&path, released);
                publish_recent(&snapshot, &ids);
                while let Ok(change) = queue.recv().await {
                    let next = match &change {
                        RecentChange::Visit(id) if ids.first() == Some(id) => continue,
                        RecentChange::Visit(id) => std::iter::once(id.clone())
                            .chain(ids.iter().filter(|saved| *saved != id).cloned())
                            .take(10)
                            .collect(),
                        RecentChange::Clear(_) => Vec::new(),
                    };
                    let result = if released {
                        preferences::write(
                            &path,
                            &serde_json::json!({
                                "version": 1, "connectedFolderIds": next,
                            }),
                        )
                    } else {
                        preferences::write(&path, &next)
                    };
                    if result.is_ok() {
                        ids = next;
                        publish_recent(&snapshot, &ids);
                    }
                    match change {
                        RecentChange::Clear(answer) => {
                            let _ = answer.try_send(result);
                        }
                        RecentChange::Visit(_) => {
                            if let Err(error) = result {
                                eprintln!("Could not save Open Recent: {error}");
                            }
                        }
                    }
                }
                let _ = finished.try_send(());
            })
            .detach();
        cx.set_global(Self {
            saved,
            changes: changes.clone(),
        });
        cx.on_app_quit(move |_| {
            changes.close();
            let done = done.clone();
            async move {
                let _ = done.recv().await;
            }
        })
        .detach();
    }

    fn send(&self, change: RecentChange) -> bool {
        self.changes.try_send(change).is_ok()
    }

    fn ids(&self) -> Vec<String> {
        self.saved
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

fn read_recent(path: &Path, released: bool) -> Vec<String> {
    if !released {
        return preferences::read(path).ok().flatten().unwrap_or_default();
    }
    let Some(record) = preferences::read::<serde_json::Value>(path).ok().flatten() else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    record["connectedFolderIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 512 && !id.contains(['\0', '\n', '\r']))
        .filter(|id| seen.insert(*id))
        .take(10)
        .map(str::to_owned)
        .collect()
}

fn publish_recent(snapshot: &Mutex<Vec<String>>, ids: &[String]) {
    *snapshot.lock().unwrap_or_else(|error| error.into_inner()) = ids.to_vec();
}

pub(super) fn record_recent(folder: &ConnectedFolder, cx: &App) {
    cx.global::<RecentFolders>()
        .send(RecentChange::Visit(folder.id.clone()));
}

fn recent_entries(ids: &[String], registry: &[ConnectedFolder]) -> Vec<(String, String)> {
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
        .on_action(|_: &ActualSize, w, cx| zoom(w, cx, None))
        .on_action(|_: &ZoomIn, w, cx| zoom(w, cx, Some(1)))
        .on_action(|_: &ZoomOut, w, cx| zoom(w, cx, Some(-1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_levels_saturate_and_return_exactly_to_actual_size() {
        let mut zoom = ZoomLevel::default();
        assert_eq!(zoom.stepped(1).scale(), (1.2_f64.sqrt()) as f32);
        for _ in 0..100 {
            zoom = zoom.stepped(1);
        }
        assert_eq!(zoom.scale(), 5.);
        for _ in 0..18 {
            zoom = zoom.stepped(-1);
        }
        assert_eq!(zoom.scale(), 1.);
        for _ in 0..100 {
            zoom = zoom.stepped(-1);
        }
        assert_eq!(zoom.scale(), 0.25);
        for _ in 0..16 {
            zoom = zoom.stepped(1);
        }
        assert_eq!(zoom.scale(), 1.);
    }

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
