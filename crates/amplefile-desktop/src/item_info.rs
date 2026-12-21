use super::*;
use amplefile_core::EntryKind;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const SELECTION_QUIET: Duration = Duration::from_millis(55);
const SIZE_CACHE_LIMIT: usize = 128;
const CONCURRENT_SIZE_WALKS: usize = 2;
static CALCULATING: Measurement = Measurement::Calculating;
static SIZE_WALKS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Debug, PartialEq)]
struct InfoTarget {
    path: PathBuf,
    connected_folder: Option<String>,
    hidden: bool,
    entry: Option<EntryDetails>,
}

#[derive(Clone, Debug, PartialEq)]
struct EntryDetails {
    kind: EntryKind,
    size: Option<u64>,
    modified: Option<std::time::SystemTime>,
}

#[derive(Default)]
pub struct SelectedInfo {
    generation: u64,
    target: Option<InfoTarget>,
    last_file_selection: Option<Instant>,
    related_ticket: u64,
    pub related: Vec<PathBuf>,
    pub kind: Option<String>,
    pub selection_refs: Vec<(String, amplefile_core::EntryKind)>,
    pub count: Option<usize>,
    pub rows: Vec<(&'static str, String)>,
    directory: bool,
    sizes: VecDeque<(PathBuf, Measurement)>,
    measurement: Option<SizeWalk>,
    requested_size: Option<PathBuf>,
}
pub enum Measurement {
    Calculating,
    Ready(amplefile_core::FolderSize),
    Failed(String),
}

struct SizeWalk {
    path: PathBuf,
    cancelled: Arc<AtomicBool>,
}

impl Drop for SizeWalk {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

struct WalkPermit;

impl Drop for WalkPermit {
    fn drop(&mut self) {
        SIZE_WALKS.fetch_sub(1, Ordering::Release);
    }
}

async fn acquire_size_walk(
    executor: &gpui::BackgroundExecutor,
    cancelled: &AtomicBool,
) -> std::io::Result<WalkPermit> {
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        if SIZE_WALKS
            .fetch_update(Ordering::Acquire, Ordering::Relaxed, |count| {
                (count < CONCURRENT_SIZE_WALKS).then_some(count + 1)
            })
            .is_ok()
        {
            return Ok(WalkPermit);
        }
        executor.timer(Duration::from_millis(45)).await;
    }
}
fn item_date(time: std::time::SystemTime) -> String {
    let local = chrono::DateTime::<chrono::Local>::from(time);
    let today = chrono::Local::now().date_naive();
    let day = if local.date_naive() == today {
        "Today".into()
    } else if Some(local.date_naive()) == today.pred_opt() {
        "Yesterday".into()
    } else {
        local.format("%b %-d, %Y").to_string()
    };
    format!("{day} at {}", local.format("%-I:%M %p"))
}
fn read(
    path: &Path,
    folder: Option<&ConnectedFolder>,
    hidden: bool,
    standard: &[(PathBuf, String, &'static str)],
) -> std::io::Result<SelectedInfo> {
    let md = std::fs::symlink_metadata(path)?;
    let mut rows = Vec::new();
    if let Some(parent) = path.parent() {
        let connected = folder
            .map(|f| (&f.root, &f.name))
            .filter(|(root, _)| parent.starts_with(root));
        let base = connected.or_else(|| {
            standard
                .iter()
                .filter(|(root, _, _)| parent.starts_with(root))
                .max_by_key(|(root, _, _)| root.components().count())
                .map(|(root, label, _)| (root, label))
        });
        let where_text = base
            .and_then(|(root, label)| {
                let relative = parent.strip_prefix(root).ok()?;
                Some(
                    std::iter::once(label.clone())
                        .chain(
                            relative
                                .components()
                                .map(|part| part.as_os_str().to_string_lossy().into_owned()),
                        )
                        .collect::<Vec<_>>()
                        .join(" › "),
                )
            })
            .unwrap_or_else(|| parent.to_string_lossy().into_owned());
        rows.push(("Where", where_text));
    }
    let mut kind = None;
    let mut file_bytes = md.is_file().then_some(md.len());
    if md.is_symlink()
        && let Ok(target) = std::fs::read_link(path)
    {
        let target_md = std::fs::metadata(path);
        let missing = target_md
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        let original = if target.is_relative() {
            path.parent().unwrap_or(path).join(target)
        } else {
            target
        };
        rows.push((
            if missing { "Missing" } else { "Original" },
            original.to_string_lossy().into_owned(),
        ));
        if let Ok(target_md) = target_md {
            let entry_kind = if target_md.is_file() {
                amplefile_core::EntryKind::File
            } else if target_md.is_dir() {
                amplefile_core::EntryKind::Folder
            } else {
                amplefile_core::EntryKind::Other
            };
            let entry = FileEntry {
                name: places::folder_name(&original),
                path: original,
                kind: entry_kind,
                size_bytes: None,
                modified: None,
            };
            kind = Some(format!("Link to {}", places::kind_label(&entry)));
            file_bytes = target_md.is_file().then_some(target_md.len());
        } else if missing {
            kind = Some("Broken Link".into());
        }
    }
    if let Ok(created) = md.created() {
        rows.push(("Created", item_date(created)))
    }
    if let Ok(modified) = md.modified() {
        rows.push(("Modified", item_date(modified)));
    }
    if let Some(bytes) = file_bytes {
        rows.push(("Size", places::bytes(bytes)));
    }
    #[cfg(target_os = "linux")]
    {
        use nix::unistd::{Gid, Group, Uid, User};
        use std::os::unix::fs::MetadataExt;
        let mode = md.mode();
        let mut glyphs = String::with_capacity(9);
        for shift in [6, 3, 0] {
            for (bit, glyph) in [(4, 'r'), (2, 'w'), (1, 'x')] {
                let set = mode & (bit << shift) != 0;
                let special = match (bit, shift) {
                    (1, 6) if mode & 0o4000 != 0 => Some(if set { 's' } else { 'S' }),
                    (1, 3) if mode & 0o2000 != 0 => Some(if set { 's' } else { 'S' }),
                    (1, 0) if mode & 0o1000 != 0 => Some(if set { 't' } else { 'T' }),
                    _ => None,
                };
                glyphs.push(special.unwrap_or(if set { glyph } else { '-' }));
            }
        }
        rows.push(("Permissions", format!("{glyphs} ({:04o})", mode & 0o7777)));
        rows.push((
            "Owner",
            User::from_uid(Uid::from_raw(md.uid()))
                .ok()
                .flatten()
                .map_or_else(|| md.uid().to_string(), |u| u.name),
        ));
        rows.push((
            "Group",
            Group::from_gid(Gid::from_raw(md.gid()))
                .ok()
                .flatten()
                .map_or_else(|| md.gid().to_string(), |g| g.name),
        ));
    }
    let count = if md.is_dir() {
        std::fs::read_dir(path).ok().and_then(|mut entries| {
            entries.try_fold(0, |n, e| {
                let entry = e.ok()?;
                Some(
                    n + usize::from(amplefile_core::entry_visible(
                        path,
                        &entry.file_name(),
                        hidden,
                    )),
                )
            })
        })
    } else {
        None
    };
    Ok(SelectedInfo {
        rows,
        count,
        kind,
        directory: md.is_dir(),
        ..SelectedInfo::default()
    })
}
impl FileManager {
    fn related_source(&self) -> Option<(ConnectedFolder, PathBuf)> {
        if self.nav.special.is_some()
            || self.agent
            || self.chat.tab != crate::chat::PanelTab::Info
            || !self
                .search
                .smart
                .status
                .as_ref()
                .is_some_and(|s| s.master_enabled && s.enabled)
        {
            return None;
        }
        Some((self.nav.folder.clone()?, self.history_file()?.to_owned()))
    }
    fn related_current(&self, ticket: u64, folder: &str, source: &Path) -> bool {
        self.inspector.item_info.related_ticket == ticket
            && self.chat.tab == crate::chat::PanelTab::Info
            && self.nav.folder.as_ref().is_some_and(|f| f.id == folder)
            && self.history_file() == Some(source)
    }
    pub(super) fn read_related(&mut self, cx: &mut Context<Self>) {
        self.inspector.item_info.related.clear();
        self.inspector.item_info.related_ticket += 1;
        let ticket = self.inspector.item_info.related_ticket;
        let Some((folder, source)) = self.related_source() else {
            return;
        };
        let state = self.state.clone();
        let expected_folder = folder.id.clone();
        let expected_source = source.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            if !this
                .read_with(cx, |v, _| {
                    v.related_current(ticket, &expected_folder, &expected_source)
                })
                .unwrap_or(false)
            {
                return;
            }
            let hits = cx
                .background_executor()
                .spawn(async move { amplefile_core::related_files(&state, &folder, &source, 5) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.related_current(ticket, &expected_folder, &expected_source) {
                    v.inspector.item_info.related = hits
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|h| h.path.map(PathBuf::from))
                        .collect();
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn show_related_file(&mut self, path: PathBuf, w: &Window, cx: &mut Context<Self>) {
        if !self.inspector.item_info.related.contains(&path) {
            return;
        }
        let Some((folder, source)) = self.related_source() else {
            return;
        };
        let state = self.state.clone();
        let expected_folder = folder.id.clone();
        let expected_source = source.clone();
        let ticket = self.inspector.item_info.related_ticket;
        // Content and ignore rules can change while the person reads Info.
        let fresh = cx
            .background_executor()
            .spawn(async move { amplefile_core::related_files(&state, &folder, &source, 5) });
        cx.spawn_in(w, async move |this, cx| {
            let hits = fresh.await.unwrap_or_default();
            let _ = this.update_in(cx, |v, w, cx| {
                if !v.related_current(ticket, &expected_folder, &expected_source) {
                    return;
                }
                v.inspector.item_info.related = hits
                    .into_iter()
                    .filter_map(|h| h.path.map(PathBuf::from))
                    .collect();
                if v.inspector.item_info.related.contains(&path) {
                    v.reveal_inspected_file(&path, w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn refresh_item_info(&mut self, cx: &mut Context<Self>) {
        self.refresh_folder_suggestions(cx);
        self.inspector.item_info.generation += 1;
        self.read_related(cx);
        self.inspector.item_info.selection_refs.clear();
        if let Some(folder) = &self.nav.folder
            && !self.agent
            && self.nav.special.is_none()
            && !self.browser.selected.is_empty()
            && !self.dragging_rectangle()
        {
            self.inspector.item_info.selection_refs.extend(
                self.browser
                    .entries
                    .selected_rows(&self.browser.selected, self.browser.selected.len())
                    .filter(|e| {
                        matches!(
                            e.kind,
                            amplefile_core::EntryKind::Folder | amplefile_core::EntryKind::File
                        ) && !self.sidebar.folders.iter().any(|nested| {
                            nested.id != folder.id
                                && e.path.starts_with(&nested.root)
                                && nested.root.starts_with(&folder.root)
                        })
                    })
                    .filter_map(|e| {
                        Some((
                            e.path.strip_prefix(&folder.root).ok()?.to_str()?.to_owned(),
                            e.kind,
                        ))
                    }),
            );
        }
        self.invalidate_composer_hint(cx);
        let search_path = self
            .search
            .inspected_path()
            .map(|(path, _)| path.to_owned());
        let inspecting_result = search_path.is_some();
        let auto_measure = inspecting_result || self.browser.selected.len() == 1;
        let path = search_path.or_else(|| match self.browser.selected.len() {
            1 => self.browser.selected.first().cloned(),
            0 if self.nav.special.is_none()
                && !self.agent
                && self.current_folder_has_item_details(cx) =>
            {
                Some(self.nav.path.clone())
            }
            _ => None,
        });
        let visible_path = path.as_deref().filter(|_| self.measuring_info());
        if self.inspector.item_info.requested_size.as_deref() != visible_path {
            self.cancel_size_walk();
        }
        if let Some(index) = visible_path.and_then(|path| {
            self.inspector
                .item_info
                .sizes
                .iter()
                .position(|(cached, _)| cached == path)
        }) && let Some(entry) = self.inspector.item_info.sizes.remove(index)
        {
            self.inspector.item_info.sizes.push_back(entry);
        }
        let visible_file =
            visible_path.is_some() && !inspecting_result && !self.dragging_rectangle();
        let Some(path) = path else {
            self.inspector.item_info.show_target(None);
            return;
        };
        let folder = if inspecting_result {
            self.sidebar
                .folders
                .iter()
                .filter(|folder| path.starts_with(&folder.root))
                .max_by_key(|folder| folder.root.components().count())
                .cloned()
        } else {
            self.nav.folder.clone()
        };
        let standard = self.sidebar.standard.clone();
        let hidden = self.browser.hidden;
        let target = InfoTarget {
            path: path.clone(),
            connected_folder: folder.as_ref().map(|f| f.id.clone()),
            hidden,
            entry: self
                .browser
                .single_selected_entry()
                .filter(|entry| entry.path == path)
                .map(|entry| EntryDetails {
                    kind: entry.kind,
                    size: entry.size_bytes,
                    modified: entry.modified,
                }),
        };
        let info = &mut self.inspector.item_info;
        let defer = info.defer_read(&target, visible_file, Instant::now());
        info.show_target(Some(target));
        let generation = info.generation;
        cx.spawn(async move |this, cx| {
            if defer {
                cx.background_executor().timer(SELECTION_QUIET).await;
            }
            if !this
                .read_with(cx, |this, _| {
                    this.inspector.item_info.generation == generation
                })
                .unwrap_or(false)
            {
                return;
            }
            let measured = path.clone();
            let rows = cx
                .background_executor()
                .spawn(async move { read(&measured, folder.as_ref(), hidden, &standard) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.item_info.generation == generation {
                    let details = rows.unwrap_or_default();
                    if auto_measure
                        && details.directory
                        && this.measuring_info()
                        && this.inspector.item_info.measurement(&path).is_none()
                    {
                        this.measure(path, cx);
                    }
                    this.inspector.item_info.count = details.count;
                    this.inspector.item_info.kind = details.kind;
                    this.inspector.item_info.rows = details.rows;
                    cx.notify()
                }
            });
        })
        .detach()
    }
}
impl FileManager {
    fn measuring_info(&self) -> bool {
        self.nav.front_tab && self.inspector.visible && self.chat.tab == crate::chat::PanelTab::Info
    }

    pub(super) fn cancel_size_walk(&mut self) {
        self.inspector.item_info.requested_size = None;
        if let Some(walk) = &self.inspector.item_info.measurement {
            walk.cancelled.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn toggle_right_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A menu action can remove a focused text field without a mouse
        // click moving focus. Preserve focus elsewhere, including Search.
        if self.inspector.visible && self.inspector.panel_focus.contains_focused(window, cx) {
            self.focus.focus(window);
        }
        self.inspector.panel_before_special = None;
        self.inspector.visible = !self.inspector.visible;
        if self.inspector.visible && self.chat.tab == crate::chat::PanelTab::Info {
            self.refresh_item_info(cx);
            self.read_smart_search(cx);
        } else {
            self.cancel_size_walk();
            self.refresh_folder_suggestions(cx);
        }
        self.mark_current_reply_seen(cx);
        cx.notify();
    }

    pub(super) fn measure(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self
            .inspector
            .item_info
            .measurement(&path)
            .is_some_and(|measurement| !matches!(measurement, Measurement::Failed(_)))
        {
            return;
        }
        self.cancel_size_walk();
        self.inspector.item_info.requested_size = Some(path);
        self.start_size_walk(cx);
        cx.notify();
    }

    fn start_size_walk(&mut self, cx: &mut Context<Self>) {
        if self.inspector.item_info.measurement.is_some() {
            return;
        }
        let Some(path) = self.inspector.item_info.requested_size.clone() else {
            return;
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        self.inspector.item_info.measurement = Some(SizeWalk {
            path: path.clone(),
            cancelled: cancelled.clone(),
        });
        let executor = cx.background_executor().clone();
        let work = cx.background_executor().spawn(async move {
            let _permit = acquire_size_walk(&executor, &cancelled).await?;
            amplefile_core::measure_folder_size_until_cancelled(&path, &cancelled)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                let mut ordering_changed = false;
                let current_folder = this.nav.path.as_path();
                let affects_order = |path: &Path| path.parent() == Some(current_folder);
                let info = &mut this.inspector.item_info;
                if let Some(walk) = info.measurement.take()
                    && !walk.cancelled.load(Ordering::Relaxed)
                {
                    info.requested_size = None;
                    info.sizes.retain(|(path, _)| *path != walk.path);
                    if info.sizes.len() == SIZE_CACHE_LIMIT
                        && let Some((path, Measurement::Ready(_))) = info.sizes.pop_front()
                    {
                        ordering_changed |= affects_order(&path);
                    }
                    let result = result.map_or_else(
                        |error| Measurement::Failed(error.to_string()),
                        Measurement::Ready,
                    );
                    ordering_changed |=
                        affects_order(&walk.path) && matches!(result, Measurement::Ready(_));
                    info.sizes.push_back((walk.path.clone(), result));
                }
                if ordering_changed && this.browser.sort == Sort::Size && this.nav.special.is_none()
                {
                    cx.emit(tabs::TabEvent::MeasuredSizeChanged);
                }
                this.start_size_walk(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl SelectedInfo {
    // A new regular file in the visible Info panel needs only a background
    // metadata lookup. Start it immediately after a pause. When selection
    // moves quickly, wait for it to settle before reading another file.
    fn defer_read(&mut self, target: &InfoTarget, visible: bool, now: Instant) -> bool {
        if !visible
            || self.target.as_ref() == Some(target)
            || target
                .entry
                .as_ref()
                .is_none_or(|entry| entry.kind != EntryKind::File)
        {
            return true;
        }
        self.last_file_selection
            .replace(now)
            .is_some_and(|previous| now.saturating_duration_since(previous) < SELECTION_QUIET)
    }

    // Activating a tab and reconciling its listing can both request the same
    // details. Keep them on screen until the current generation replaces them.
    // A different selection or listing revision must never reuse those rows.
    fn show_target(&mut self, target: Option<InfoTarget>) {
        if target.is_none() || target != self.target {
            self.rows.clear();
            self.count = None;
            self.kind = None;
        }
        self.target = target;
    }

    pub(super) fn measurement(&self, path: &Path) -> Option<&Measurement> {
        if self.requested_size.as_deref() == Some(path) {
            return Some(&CALCULATING);
        }
        self.sizes
            .iter()
            .find_map(|(cached, result)| (cached == path).then_some(result))
    }

    pub(super) fn measured_folder_sizes(&self) -> HashMap<PathBuf, u64> {
        self.sizes
            .iter()
            .filter_map(|(path, result)| match result {
                Measurement::Ready(value) => Some((path.clone(), value.bytes)),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn single_file_selection_is_prompt_and_key_repeats_coalesce() {
        let target = |path: &str, kind| InfoTarget {
            path: path.into(),
            connected_folder: None,
            hidden: false,
            entry: Some(EntryDetails {
                kind,
                size: None,
                modified: None,
            }),
        };
        let first = target("a", EntryKind::File);
        let next = target("b", EntryKind::File);
        let at = Instant::now();
        let mut info = SelectedInfo::default();
        assert!(info.defer_read(&first, false, at));
        for kind in [EntryKind::Folder, EntryKind::Symlink, EntryKind::Other] {
            assert!(info.defer_read(&target("special", kind), true, at));
        }
        assert!(info.defer_read(
            &InfoTarget {
                entry: None,
                ..first.clone()
            },
            true,
            at
        ));
        assert!(!info.defer_read(&first, true, at));
        info.show_target(Some(first.clone()));
        for i in 1..=20 {
            let file = if i % 2 == 1 { &next } else { &first };
            assert!(info.defer_read(file, true, at + Duration::from_millis(30 * i)));
            info.show_target(Some(file.clone()));
        }
        let settled = at + Duration::from_millis(600) + SELECTION_QUIET;
        assert!(info.defer_read(&first, true, settled));
        assert!(!info.defer_read(&next, true, settled));
    }

    #[test]
    fn info_stays_visible_only_while_refreshing_the_same_item() {
        let entry = InfoTarget {
            path: "North Gate/Program.txt".into(),
            connected_folder: Some("festival".into()),
            hidden: false,
            entry: Some(EntryDetails {
                kind: EntryKind::File,
                size: Some(128),
                modified: None,
            }),
        };
        for next in [
            None,
            Some(InfoTarget {
                path: "North Gate/Map.txt".into(),
                ..entry.clone()
            }),
            Some(InfoTarget {
                connected_folder: None,
                ..entry.clone()
            }),
            Some(InfoTarget {
                hidden: true,
                ..entry.clone()
            }),
            Some(InfoTarget {
                entry: Some(EntryDetails {
                    kind: EntryKind::File,
                    size: Some(256),
                    modified: None,
                }),
                ..entry.clone()
            }),
            Some(InfoTarget {
                entry: Some(EntryDetails {
                    kind: EntryKind::Folder,
                    size: None,
                    modified: None,
                }),
                ..entry.clone()
            }),
        ] {
            let mut details = SelectedInfo::default();
            details.show_target(Some(entry.clone()));
            details.rows.push(("Where", "North Gate".into()));
            details.kind = Some("Plain text".into());
            details.count = Some(1);
            for _ in 0..2 {
                details.show_target(Some(entry.clone()));
                assert_eq!(details.rows.len(), 1);
                assert_eq!(details.kind.as_deref(), Some("Plain text"));
                assert_eq!(details.count, Some(1));
            }
            details.show_target(next);
            assert!(details.rows.is_empty());
            assert!(details.kind.is_none() && details.count.is_none());
        }
    }

    #[test]
    fn where_uses_the_deepest_standard_place_for_nested_files() {
        let temp = tempfile::tempdir().unwrap();
        let documents = temp.path().join("Documents");
        let notes = documents.join("Notes");
        fs::create_dir_all(&notes).unwrap();
        let file = notes.join("welcome.txt");
        fs::write(&file, "Hello").unwrap();
        let standard = [
            (temp.path().to_owned(), "Home".into(), "home"),
            (documents, "Documents".into(), "documents"),
        ];
        assert_eq!(
            read(&file, None, false, &standard).unwrap().rows[0],
            ("Where", "Documents › Notes".into())
        );
    }
    #[test]
    fn info_distinguishes_folder_contents_and_live_and_missing_link_targets() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join("note.txt"), "cedar").unwrap();
        fs::write(root.join(".hidden"), "hidden").unwrap();
        symlink("note.txt", root.join("link")).unwrap();
        symlink("lost.txt", root.join("missing")).unwrap();
        assert_eq!(read(root, None, false, &[]).unwrap().count, Some(3));
        let live = read(&root.join("link"), None, false, &[]).unwrap();
        assert_eq!(live.kind.as_deref(), Some("Link to Plain text"));
        assert!(
            live.rows
                .iter()
                .any(|(label, value)| *label == "Size" && value == "5 B")
        );
        assert!(
            read(&root.join("missing"), None, false, &[])
                .unwrap()
                .rows
                .iter()
                .any(|(label, _)| *label == "Missing")
        );
    }
}
