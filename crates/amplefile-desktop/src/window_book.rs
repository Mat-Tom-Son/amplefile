use super::*;
use amplefile_platform::OpenTarget;
use gpui::{AnyWindowHandle, Global, WeakEntity, point};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
struct SavedWindow {
    id: String,
    bounds: Option<[f32; 4]>,
    maximized: bool,
}
impl SavedWindow {
    fn from_window(id: &str, w: &Window) -> Self {
        let kind = w.window_bounds();
        let b = kind.get_bounds();
        Self {
            id: id.into(),
            bounds: Some([
                b.origin.x.into(),
                b.origin.y.into(),
                b.size.width.into(),
                b.size.height.into(),
            ]),
            maximized: matches!(kind, WindowBounds::Maximized(_)),
        }
    }
    fn bounds(&self, cx: &App) -> WindowBounds {
        let centered = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let bounds = self
            .bounds
            .filter(|v| v.iter().all(|n| n.is_finite()) && v[2] >= 400. && v[3] >= 300.)
            .map(|v| Bounds::new(point(px(v[0]), px(v[1])), size(px(v[2]), px(v[3]))))
            .filter(|b| cx.displays().iter().any(|d| d.bounds().intersects(b)))
            .unwrap_or(centered);
        if self.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Saved {
    windows: Vec<SavedWindow>,
    front: String,
}
struct Active {
    handle: AnyWindowHandle,
    tabs: WeakEntity<tabs::FileTabs>,
}
pub struct Book {
    state: PathBuf,
    saved: Saved,
    active: HashMap<String, Active>,
    restoring: bool,
    pub quitting: bool,
    #[cfg(target_os = "linux")]
    backgrounded: bool,
    #[cfg(target_os = "linux")]
    file_close_notice_pending: bool,
}
impl Global for Book {}
impl Book {
    fn save(&self) {
        if !self.restoring
            && !self.quitting
            && let Err(e) =
                preferences::write(&self.state.join("native-window/windows.json"), &self.saved)
        {
            eprintln!("Could not save AmpleFile windows: {e}")
        }
    }
}
pub fn start(
    state: PathBuf,
    targets: Vec<OpenTarget>,
    home: PathBuf,
    show_files: bool,
    cx: &mut App,
) {
    crate::tour::initialize(&state, cx);
    let mut saved = preferences::read::<Saved>(&state.join("native-window/windows.json"))
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut seen = BTreeSet::new();
    saved.windows.retain(|w| {
        (w.id == "primary" || Uuid::parse_str(&w.id).is_ok()) && seen.insert(w.id.clone())
    });
    if saved.windows.is_empty() {
        saved.windows.push(SavedWindow {
            id: "primary".into(),
            ..Default::default()
        })
    }
    cx.set_global(Book {
        state: state.clone(),
        saved,
        active: HashMap::new(),
        restoring: true,
        quitting: false,
        #[cfg(target_os = "linux")]
        backgrounded: false,
        #[cfg(target_os = "linux")]
        file_close_notice_pending: false,
    });
    if !show_files {
        cx.global_mut::<Book>().restoring = false;
        return;
    }
    restore_saved(targets, home, cx);
}

fn restoration_order(saved: &Saved) -> Vec<SavedWindow> {
    let mut windows = saved.windows.clone();
    windows.sort_by_key(|w| w.id == saved.front);
    if windows.is_empty() {
        windows.push(SavedWindow {
            id: "primary".into(),
            ..Default::default()
        });
    }
    windows
}

fn restore_saved(targets: Vec<OpenTarget>, home: PathBuf, cx: &mut App) {
    let windows = restoration_order(&cx.global::<Book>().saved);
    cx.global_mut::<Book>().restoring = true;
    let n = windows.len();
    let mut targets = targets.into_iter();
    for (index, saved) in windows.into_iter().enumerate() {
        let target = if index + 1 == n { targets.next() } else { None };
        let explicit = target.is_some();
        let target = target.unwrap_or_else(|| OpenTarget {
            folder: home.clone(),
            selected: None,
        });
        open(target, saved, explicit, index + 1 == n, cx);
    }
    cx.global_mut::<Book>().restoring = false;
    cx.global::<Book>().save();
    for target in targets {
        new_target(target, cx);
    }
}

pub fn new(path: PathBuf, cx: &mut App) {
    new_target(
        OpenTarget {
            folder: path,
            selected: None,
        },
        cx,
    );
}

fn new_target(target: OpenTarget, cx: &mut App) {
    let saved = SavedWindow {
        id: Uuid::new_v4().to_string(),
        ..Default::default()
    };
    open(target, saved, true, false, cx);
}
fn open(target: OpenTarget, s: SavedWindow, explicit: bool, mark_ready: bool, cx: &mut App) {
    let state = cx.global::<Book>().state.clone();
    let options = WindowOptions {
        window_bounds: Some(s.bounds(cx)),
        #[cfg(target_os = "linux")]
        window_decorations: Some(gpui::WindowDecorations::Client),
        window_min_size: Some(size(px(740.), px(420.))),
        titlebar: Some(TitlebarOptions {
            title: Some("AmpleFile".into()),
            ..Default::default()
        }),
        app_id: Some("com.amplefile.desktop.rust-development".into()),
        ..Default::default()
    };
    let id = s.id.clone();
    let options_id = id.clone();
    let result = cx.open_window(options, move |w, cx| {
        crate::file_clipboard::install(w, cx);
        let session_file = state.join("native-window").join(if id == "primary" {
            "tabs.json".into()
        } else {
            format!("tabs-{id}.json")
        });
        let view = cx.new(|cx| {
            tabs::FileTabs::new(target, state, session_file, explicit, mark_ready, w, cx)
        });
        let book = cx.global_mut::<Book>();
        book.active.insert(
            id.clone(),
            Active {
                handle: w.window_handle(),
                tabs: view.downgrade(),
            },
        );
        if !book.saved.windows.iter().any(|s| s.id == id) {
            book.saved.windows.push(SavedWindow::from_window(&id, w));
        }
        book.saved.front = id.clone();
        view.update(cx, |_, cx| {
            let iid = id.clone();
            cx.observe_window_activation(w, move |tabs, w, cx| {
                if w.is_window_active() {
                    let state = cx.global::<Book>().state.clone();
                    crate::appearance::refresh_saved(&state, cx);
                    #[cfg(target_os = "macos")]
                    crate::appearance::refresh_device(cx);
                    tabs.refresh_panel(cx);
                    let book = cx.global_mut::<Book>();
                    book.saved.front = iid.clone();
                    book.save();
                }
            })
            .detach();
            cx.observe_window_appearance(w, |_, _, cx| crate::appearance::refresh_system(cx))
                .detach();
            cx.observe_window_bounds(w, move |_, w, cx| {
                let book = cx.global_mut::<Book>();
                if let Some(saved) = book.saved.windows.iter_mut().find(|f| f.id == id) {
                    *saved = SavedWindow::from_window(&id, w);
                    book.save()
                }
            })
            .detach();
        });
        cx.new(|cx| Root::new(view, w, cx))
    });
    match result {
        Ok(_) => {
            let book = cx.global_mut::<Book>();
            #[cfg(target_os = "linux")]
            if book.backgrounded {
                let _ = amplefile_host::HostClient::desktop_backgrounded(&book.state, false);
                book.backgrounded = false;
                book.file_close_notice_pending = false;
            }
            book.save();
        }
        Err(e) => eprintln!("Could not restore AmpleFile window {options_id}: {e}"),
    }
}
pub fn folder_removed(removed: &ConnectedFolder, remaining: &[ConnectedFolder], cx: &mut App) {
    let windows: Vec<_> = cx
        .global::<Book>()
        .active
        .values()
        .map(|window| (window.handle, window.tabs.clone()))
        .collect();
    for (handle, tabs) in windows {
        let _ = handle.update(cx, |_, w, cx| {
            let _ = tabs.update(cx, |tabs, cx| {
                tabs.folder_removed(removed, remaining, w, cx)
            });
        });
    }
}

pub fn registrations_changed(folders: &[ConnectedFolder], cx: &mut App) {
    let windows: Vec<_> = cx
        .global::<Book>()
        .active
        .values()
        .map(|window| (window.handle, window.tabs.clone()))
        .collect();
    for (handle, tabs) in windows {
        let _ = handle.update(cx, |_, w, cx| {
            let _ = tabs.update(cx, |tabs, cx| tabs.registrations_changed(folders, w, cx));
        });
    }
}

pub(super) fn sidebar_folder_removed(path: &Path, folders: &[ConnectedFolder], cx: &mut App) {
    let Some(book) = cx.try_global::<Book>() else {
        return;
    };
    let windows: Vec<_> = book
        .active
        .values()
        .map(|window| (window.handle, window.tabs.clone()))
        .collect();
    for (handle, tabs) in windows {
        let _ = handle.update(cx, |_, w, cx| {
            let _ = tabs.update(cx, |tabs, cx| {
                tabs.sidebar_folder_removed(path, folders, w, cx)
            });
        });
    }
}

pub fn closed(cx: &mut App) {
    let live = cx.windows();
    let Some(book) = cx.try_global::<Book>() else {
        return;
    };
    if book.quitting {
        return;
    }
    let book = cx.global_mut::<Book>();
    let had_file_windows = !book.active.is_empty();
    let previous = book.saved.front.clone();
    book.active.retain(|_, a| live.contains(&a.handle));
    if had_file_windows && book.active.is_empty() {
        book.saved.windows.retain(|w| w.id == previous)
    } else if had_file_windows {
        book.saved
            .windows
            .retain(|w| book.active.contains_key(&w.id));
        if !book.active.contains_key(&previous)
            && let Some(w) = book.saved.windows.last()
        {
            book.saved.front = w.id.clone();
        }
    }
    book.save();
    #[cfg(target_os = "linux")]
    if (had_file_windows || live.is_empty())
        && book.active.is_empty()
        && amplefile_host::HostClient::desktop_backgrounded(&book.state, true).is_ok()
    {
        book.backgrounded = true;
        book.file_close_notice_pending |= had_file_windows;
    }
    #[cfg(target_os = "linux")]
    if book.file_close_notice_pending && live.is_empty() {
        book.file_close_notice_pending = false;
        crate::still_running_notice::show_once(&book.state);
    }
    // GPUI's Linux backends stop their event loop when the final native
    // window is dropped. Invoking quit inside a platform close can reenter it.
    #[cfg(not(target_os = "linux"))]
    {
        #[cfg(target_os = "macos")]
        let keep = crate::status_item::active(cx);
        #[cfg(not(target_os = "macos"))]
        let keep = false;
        if live.is_empty() && !keep {
            cx.quit()
        }
    }
}
pub(super) fn reveal_file(path: PathBuf, window: &mut Window, cx: &mut App) {
    let Some(folder) = path.parent().map(Path::to_owned) else {
        return;
    };
    if let Ok(tabs) = Root::read(window, cx)
        .view()
        .clone()
        .downcast::<tabs::FileTabs>()
    {
        tabs.update(cx, |tabs, cx| {
            tabs.handed_target(folder, Some(path), window, cx)
        });
    }
}

pub fn receive_targets(targets: Vec<OpenTarget>, cx: &mut App) {
    let mut targets = targets.into_iter();
    let front = cx
        .try_global::<Book>()
        .and_then(|b| b.active.get(&b.saved.front))
        .map(|a| (a.handle, a.tabs.clone()));
    if let Some((handle, tabs)) = front {
        let first = targets.next();
        let _ = handle.update(cx, |_, w, cx| {
            w.activate_window();
            if let Some(target) = first {
                let _ = tabs.update(cx, |tabs, cx| {
                    tabs.handed_target(target.folder, target.selected, w, cx);
                });
            }
        });
    } else if let Some(target) = targets.next() {
        new_target(target, cx);
    } else {
        ensure_front_window(cx);
    }
    for target in targets {
        new_target(target, cx);
    }
}
pub fn before_quit(cx: &mut App) {
    let handles = cx
        .global::<Book>()
        .active
        .values()
        .map(|v| v.tabs.clone())
        .collect::<Vec<_>>();
    for weak in handles {
        if let Some(tabs) = weak.upgrade() {
            tabs.read(cx).save(cx);
        }
    }
    cx.global::<Book>().save();
    cx.global_mut::<Book>().quitting = true;
}

pub fn front_folder(cx: &App) -> Option<ConnectedFolder> {
    let b = cx.try_global::<Book>()?;
    b.active
        .get(&b.saved.front)?
        .tabs
        .upgrade()?
        .read(cx)
        .front_folder(cx)
}

pub(super) fn front_folder_path(cx: &App) -> Option<PathBuf> {
    let book = cx.try_global::<Book>()?;
    let tabs = book.active.get(&book.saved.front)?.tabs.upgrade()?;
    let view = tabs.read(cx).front_view()?;
    // Recents and Trash retain the folder they were opened from.
    Some(view.read(cx).path.clone())
}

pub(super) fn front_window(cx: &App) -> Option<AnyWindowHandle> {
    let book = cx.try_global::<Book>()?;
    book.active.get(&book.saved.front).map(|entry| entry.handle)
}

pub(super) fn ensure_front_window(cx: &mut App) -> Option<AnyWindowHandle> {
    if let Some(window) = front_window(cx) {
        return Some(window);
    }
    if cx.try_global::<Book>()?.active.is_empty() {
        let home = env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
        restore_saved(Vec::new(), home, cx);
    }
    front_window(cx)
}

#[cfg(test)]
mod restoration_tests {
    use super::*;

    #[test]
    fn restores_saved_file_window_identities_and_raises_the_last_front() {
        let saved: Saved = serde_json::from_value(serde_json::json!({
            "front": "primary",
            "windows": [
                {"id": "primary", "bounds": [30., 40., 900., 700.], "maximized": false},
                {"id": "second", "bounds": null, "maximized": true}
            ]
        }))
        .unwrap();
        let restored = restoration_order(&saved);
        assert_eq!(restored[0].id, "second");
        assert!(restored[0].maximized);
        assert_eq!(restored[1].id, "primary");
        assert_eq!(restored[1].bounds, Some([30., 40., 900., 700.]));
    }
}

pub(super) fn replay_tour(cx: &mut App) {
    if cx.try_global::<Book>().is_none() {
        return;
    }
    if cx.global::<Book>().active.is_empty() {
        new(
            env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/")),
            cx,
        );
    }
    let b = cx.global::<Book>();
    let Some((window, tabs)) = b
        .active
        .get(&b.saved.front)
        .map(|a| (a.handle, a.tabs.clone()))
    else {
        return;
    };
    let _ = window.update(cx, |_, w, cx| {
        w.activate_window();
        let _ = tabs.update(cx, |t, cx| t.replay_tour(w, cx));
    });
}
