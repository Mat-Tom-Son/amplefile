use super::*;
use amplefile_desktop::ui::tokens::{
    FILE_WINDOW_CASCADE, FILE_WINDOW_HEIGHT, FILE_WINDOW_MIN_HEIGHT, FILE_WINDOW_MIN_WIDTH,
    FILE_WINDOW_WIDTH,
};
use amplefile_platform::OpenTarget;
use gpui::{AnyWindowHandle, Global, Pixels, WeakEntity, point};
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
struct SavedWindow {
    id: String,
    bounds: Option<[f32; 4]>,
    maximized: bool,
    #[serde(skip)]
    released_slot: Option<u32>,
}
impl SavedWindow {
    fn from_window(id: &str, w: &Window) -> Self {
        let kind = w.window_bounds();
        let b = kind.get_bounds();
        // AppKit creates titled windows from a content rectangle. Saving the
        // outer frame as that rectangle adds a title bar on every relaunch.
        #[cfg(target_os = "macos")]
        let b = if matches!(kind, WindowBounds::Windowed(_)) {
            let content = w.viewport_size();
            let scale = w.content_scale();
            Bounds::new(
                b.origin,
                size(content.width * scale, content.height * scale),
            )
        } else {
            b
        };
        Self {
            id: id.into(),
            bounds: Some([
                b.origin.x.into(),
                b.origin.y.into(),
                b.size.width.into(),
                b.size.height.into(),
            ]),
            maximized: matches!(kind, WindowBounds::Maximized(_)),
            released_slot: None,
        }
    }
    fn bounds(&self, cx: &App) -> WindowBounds {
        let centered = Bounds::centered(None, size(FILE_WINDOW_WIDTH, FILE_WINDOW_HEIGHT), cx);
        let bounds = self
            .bounds
            .filter(|v| v.iter().all(|n| n.is_finite()) && v[2] >= 400. && v[3] >= 300.)
            .map(|v| {
                Bounds::new(
                    point(Pixels::from(v[0]), Pixels::from(v[1])),
                    size(
                        Pixels::from(v[2]).max(FILE_WINDOW_MIN_WIDTH),
                        Pixels::from(v[3]).max(FILE_WINDOW_MIN_HEIGHT),
                    ),
                )
            })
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
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReleasedWindow {
    slot: Option<u32>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    is_maximized: bool,
}

fn released_windows(state: &Path) -> Saved {
    let mut placements = std::collections::BTreeMap::new();
    if let Ok(Some(record)) =
        preferences::read::<serde_json::Value>(&state.join("window-state.json"))
        && let Some(windows) = record["windows"].as_array()
    {
        for (index, value) in windows.iter().enumerate() {
            let Ok(window) = serde_json::from_value::<ReleasedWindow>(value.clone()) else {
                continue;
            };
            let slot = window
                .slot
                .filter(|slot| *slot > 0)
                .unwrap_or(index as u32 + 1);
            placements.entry(slot).or_insert(window);
        }
    }
    let windows: Vec<_> = placements
        .into_iter()
        .take(12)
        .enumerate()
        .map(|(index, (slot, window))| SavedWindow {
            id: if index == 0 {
                "primary".into()
            } else {
                Uuid::new_v4().to_string()
            },
            bounds: Some([
                window.x.round(),
                window.y.round(),
                window.width.round().max(1.),
                window.height.round().max(1.),
            ]),
            maximized: window.is_maximized,
            released_slot: Some(slot),
        })
        .collect();
    Saved {
        front: windows
            .last()
            .map(|window| window.id.clone())
            .unwrap_or_default(),
        windows,
    }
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
pub fn start(state: PathBuf, home: PathBuf, show_files: bool, cx: &mut App) {
    crate::tour::initialize(&state, cx);
    let mut saved = preferences::read::<Saved>(&state.join("native-window/windows.json"))
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            if amplefile_core::identity::RELEASED_LINUX {
                released_windows(&state)
            } else {
                Saved::default()
            }
        });
    let mut seen = BTreeSet::new();
    saved.windows.retain(|w| {
        (w.id == "primary" || Uuid::parse_str(&w.id).is_ok()) && seen.insert(w.id.clone())
    });
    if saved.windows.is_empty() {
        saved.windows.push(SavedWindow {
            id: "primary".into(),
            released_slot: amplefile_core::identity::RELEASED_LINUX.then_some(1),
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
    watch_registrations(state, cx);
    if !show_files {
        cx.global_mut::<Book>().restoring = false;
        return;
    }
    restore_saved(None, home, cx);
}

// A CLI or Worker can connect or disconnect a folder without going through
// a file window. Use one subscription for every window and tab in this app.
fn watch_registrations(state: PathBuf, cx: &mut App) {
    cx.spawn(async move |cx| {
        let root = state.clone();
        let watch = cx
            .background_executor()
            .spawn(async move { crate::folder_watch::Subscription::registrations(&root) })
            .await;
        let watch = match watch {
            Ok(watch) => watch,
            Err(error) => {
                eprintln!("Could not watch Connected Folders: {error}");
                return;
            }
        };
        // Read after subscribing to cover a change during window restoration.
        loop {
            let root = state.clone();
            let snapshot = cx
                .background_executor()
                .spawn(async move { amplefile_core::Registry::load(&root) })
                .await;
            match snapshot {
                Ok(registry) => {
                    if cx
                        .update(|cx| registrations_changed(registry.folders(), cx))
                        .is_err()
                    {
                        return;
                    }
                }
                Err(error) => eprintln!("Could not refresh Connected Folders: {error}"),
            }
            if watch.changed_children().await.is_err() {
                return;
            }
            cx.background_executor()
                .timer(std::time::Duration::from_millis(80))
                .await;
        }
    })
    .detach();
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

fn restore_saved(mut requested: Option<OpenTarget>, home: PathBuf, cx: &mut App) {
    let windows = restoration_order(&cx.global::<Book>().saved);
    cx.global_mut::<Book>().restoring = true;
    let n = windows.len();
    for (index, saved) in windows.into_iter().enumerate() {
        let target = if index + 1 == n {
            requested.take()
        } else {
            None
        };
        let explicit = target.is_some();
        let target = target.unwrap_or_else(|| OpenTarget {
            folder: home.clone(),
            selected: None,
        });
        open(target, saved, explicit, index + 1 == n, cx);
    }
    cx.global_mut::<Book>().restoring = false;
    cx.global::<Book>().save();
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

pub(super) fn new_target(target: OpenTarget, cx: &mut App) {
    // The last closed window keeps its slot for reopening. Adding another
    // slot before restoring it would revive an invisible window on next launch.
    if restore_if_closed(Some(target.clone()), cx) {
        return;
    }
    let saved = SavedWindow {
        id: Uuid::new_v4().to_string(),
        bounds: cascade_from_front(cx),
        maximized: false,
        released_slot: None,
    };
    open(target, saved, true, false, cx);
}
fn cascade_from_front(cx: &mut App) -> Option<[f32; 4]> {
    let book = cx.global::<Book>();
    let bounds = |saved: &SavedWindow| saved.bounds(cx).get_bounds();
    let source = book
        .saved
        .windows
        .iter()
        .find(|saved| saved.id == book.saved.front)?;
    if !book.active.contains_key(&source.id) {
        return None;
    }
    let source = bounds(source);
    let taken = book
        .saved
        .windows
        .iter()
        .filter(|saved| book.active.contains_key(&saved.id))
        .map(|saved| bounds(saved).origin)
        .collect::<Vec<_>>();
    let display = cx
        .displays()
        .into_iter()
        .find(|display| display.bounds().intersects(&source))?;
    let cascade = cascade_bounds(source, display.bounds(), &taken);
    Some([
        cascade.origin.x.into(),
        cascade.origin.y.into(),
        cascade.size.width.into(),
        cascade.size.height.into(),
    ])
}

fn cascade_bounds(
    mut bounds: Bounds<gpui::Pixels>,
    display: Bounds<gpui::Pixels>,
    taken: &[gpui::Point<gpui::Pixels>],
) -> Bounds<gpui::Pixels> {
    let step = FILE_WINDOW_CASCADE;
    bounds.size.width = bounds.size.width.min(display.size.width);
    bounds.size.height = bounds.size.height.min(display.size.height);
    let max_x = display.right() - bounds.size.width;
    let max_y = display.bottom() - bounds.size.height;
    let advance = |value: gpui::Pixels, start: gpui::Pixels, end: gpui::Pixels| {
        if value + step <= end {
            value + step
        } else {
            (start + step).min(end)
        }
    };
    let source = bounds.origin;
    for _ in 0..=taken.len() {
        bounds.origin.x = advance(bounds.origin.x.max(display.left()), display.left(), max_x);
        bounds.origin.y = advance(bounds.origin.y.max(display.top()), display.top(), max_y);
        if !taken.iter().any(|other| {
            (other.x - bounds.origin.x).abs() < step * 0.5
                && (other.y - bounds.origin.y).abs() < step * 0.5
        }) {
            return bounds;
        }
    }
    bounds.origin = source;
    let mut y = display.top();
    loop {
        let mut x = display.left();
        loop {
            let point = point(x, y);
            if !taken.contains(&point) {
                bounds.origin = point;
                return bounds;
            }
            if x == max_x {
                break;
            }
            x = (x + step).min(max_x);
        }
        if y == max_y {
            break;
        }
        y = (y + step).min(max_y);
    }
    bounds
}

fn tab_session(state: &Path, id: &str) -> PathBuf {
    state.join("native-window").join(if id == "primary" {
        "tabs.json".into()
    } else {
        format!("tabs-{id}.json")
    })
}

fn open(target: OpenTarget, s: SavedWindow, explicit: bool, mark_ready: bool, cx: &mut App) {
    let state = cx.global::<Book>().state.clone();
    let bounds = s.bounds(cx);
    #[cfg(target_os = "linux")]
    let x11_position = (amplefile_core::identity::RELEASED_LINUX
        && cx.global::<Book>().restoring
        && s.bounds.is_some()
        && !s.maximized
        && cx.compositor_name() == "X11")
        .then(crate::linux_picker::X11Window::watch)
        .flatten();
    let options = WindowOptions {
        window_bounds: Some(bounds),
        #[cfg(target_os = "linux")]
        window_decorations: Some(gpui::WindowDecorations::Client),
        window_min_size: Some(size(FILE_WINDOW_MIN_WIDTH, FILE_WINDOW_MIN_HEIGHT)),
        titlebar: Some(TitlebarOptions {
            title: Some("AmpleFile".into()),
            ..Default::default()
        }),
        app_id: Some(amplefile_core::identity::WINDOW_APP_ID.into()),
        ..Default::default()
    };
    let id = s.id.clone();
    let options_id = id.clone();
    let result = cx.open_window(options, move |w, cx| {
        #[cfg(target_os = "linux")]
        if let Some(window) = x11_position {
            window.restore_position(
                bounds.get_bounds().origin,
                w.scale_factor(),
                cx.background_executor(),
            );
        }
        crate::window_commands::apply_zoom(w, cx);
        crate::file_clipboard::install(w, cx);
        let session_file = tab_session(&state, &id);
        let view = cx.new(|cx| {
            if let Some(slot) = s.released_slot {
                tabs::release::seed(&state, &session_file, slot);
            }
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
            let weak = cx.weak_entity();
            w.on_window_should_close(cx, move |_, cx| {
                if let Some(tabs) = weak.upgrade() {
                    tabs.read(cx).save(cx);
                }
                true
            });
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
    let mut closed = Vec::new();
    book.active.retain(|id, a| {
        let keep = live.contains(&a.handle);
        if !keep {
            closed.push(id.clone());
        }
        keep
    });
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
    // The last window is retained for reopening. A discarded window's
    // private tab file should not keep text or file references indefinitely.
    for id in closed {
        if !book.saved.windows.iter().any(|w| w.id == id)
            && let Err(error) = std::fs::remove_file(tab_session(&book.state, &id))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("Could not remove the closed window's tab session: {error}");
        }
    }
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

pub(super) fn opening_failed(message: String, cx: &mut App) {
    ensure_front_window(cx);
    let book = cx.global::<Book>();
    if let Some(view) = book
        .active
        .get(&book.saved.front)
        .and_then(|entry| entry.tabs.upgrade())
        .and_then(|tabs| tabs.read(cx).front_view())
    {
        view.update(cx, |view, cx| {
            view.show_operation_notice(OperationNotice::Error(message), None, cx);
        });
    }
}

pub(super) fn quitting(cx: &App) -> bool {
    cx.global::<Book>().quitting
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

/// A request with no explicit folder should bring back the saved window
/// when it was the last one closed. Substituting the home folder here
/// would erase the active tab's Chat, search and selection.
pub(super) fn new_window(cx: &mut App) {
    if restore_if_closed(None, cx) {
        return;
    }
    let path = front_folder_path(cx)
        .unwrap_or_else(|| env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from));
    new(path, cx);
}

fn front_folder_path(cx: &App) -> Option<PathBuf> {
    let book = cx.try_global::<Book>()?;
    let tabs = book.active.get(&book.saved.front)?.tabs.upgrade()?;
    let view = tabs.read(cx).front_view()?;
    // Recents and Trash retain the folder they were opened from.
    Some(view.read(cx).nav.path.clone())
}

#[cfg(target_os = "macos")]
pub(super) fn file_windows(cx: &App) -> Vec<AnyWindowHandle> {
    cx.global::<Book>()
        .active
        .values()
        .map(|a| a.handle)
        .collect()
}

pub(super) fn front_window(cx: &App) -> Option<AnyWindowHandle> {
    let book = cx.try_global::<Book>()?;
    book.active.get(&book.saved.front).map(|entry| entry.handle)
}

fn restore_if_closed(target: Option<OpenTarget>, cx: &mut App) -> bool {
    let Some(book) = cx.try_global::<Book>() else {
        return false;
    };
    if !book.active.is_empty() || book.restoring {
        return false;
    }
    let home = env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from);
    restore_saved(target, home, cx);
    true
}

pub(super) fn ensure_front_window(cx: &mut App) -> Option<AnyWindowHandle> {
    restore_if_closed(None, cx);
    front_window(cx)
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

#[cfg(test)]
mod restoration_tests {
    use super::*;

    #[test]
    fn cascade_moves_past_taken_positions_and_stays_on_the_display() {
        let display = Bounds::new(
            point(Pixels::ZERO, Pixels::ZERO),
            size(1440_f32.into(), 900_f32.into()),
        );
        let front = Bounds::new(
            point(80_f32.into(), 50_f32.into()),
            size(FILE_WINDOW_WIDTH, FILE_WINDOW_HEIGHT),
        );
        let first = cascade_bounds(front, display, &[front.origin]);
        assert_eq!(first.origin, point(108_f32.into(), 78_f32.into()));
        let next = cascade_bounds(front, display, &[front.origin, first.origin]);
        assert_eq!(next.origin, point(136_f32.into(), 28_f32.into()));
        assert_eq!(next.size, front.size);
    }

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
