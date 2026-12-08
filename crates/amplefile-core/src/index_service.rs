//! One sleeping coordinator per interactive profile. It watches the directories
//! an authorized index walk actually entered; excluded trees get no watches.
use super::*;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    cell::Cell,
    collections::BTreeSet,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

fn watch_budget(limit: Option<&str>) -> usize {
    limit
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|&value| value > 0)
        .map_or(8_192, |value| (value / 8).clamp(256, 16_384))
}

fn system_watch_budget() -> usize {
    #[cfg(target_os = "linux")]
    let limit = std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches").ok();
    #[cfg(not(target_os = "linux"))]
    let limit: Option<String> = None;
    watch_budget(limit.as_deref())
}
#[derive(Clone, PartialEq, Eq)]
enum Watch {
    Content(String),
    Portable(String),
    Conversations(String),
    State(String),
}
impl Watch {
    fn id(&self) -> &str {
        match self {
            Self::Content(id) | Self::Portable(id) | Self::Conversations(id) | Self::State(id) => {
                id
            }
        }
    }
    fn includes(&self, name: &str) -> bool {
        match self {
            Self::Content(_) => {
                name == ".gitignore"
                    || name == ".amplefile"
                    || (!always_hidden(name) && !excluded(name) && !office_lock(name))
            }
            Self::Portable(_) => matches!(name, "conversations" | "connected-folder.json"),
            Self::Conversations(_) => name.ends_with(".jsonl"),
            Self::State(_) => name == "ignore.json",
        }
    }
}
#[derive(Default)]
struct Pending {
    reconcile: bool,
    dirty: BTreeSet<String>,
    started: Option<Instant>,
    watches: BTreeMap<PathBuf, Watch>,
    paused: BTreeMap<String, usize>,
    scan: Option<(String, Arc<AtomicBool>)>,
}
struct Signals {
    changes: Mutex<Pending>,
    wake: Condvar,
    stopping: AtomicBool,
    revision: AtomicU64,
}
impl Signals {
    fn control(&self) {
        let mut p = self.changes.lock().unwrap();
        p.reconcile = true;
        p.started.get_or_insert_with(Instant::now);
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.wake.notify_one()
    }
    fn dirty(&self, id: String) {
        let mut p = self.changes.lock().unwrap();
        p.dirty.insert(id);
        p.started.get_or_insert_with(Instant::now);
        self.wake.notify_one()
    }
    fn event(&self, root: &Path, result: notify::Result<Event>) {
        let Ok(event) = result else {
            self.control();
            return;
        };
        if event.need_rescan() {
            self.control();
            return;
        }
        // Reads and closes from the indexer's own descriptors do not schedule more work.
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        let mut pending = self.changes.lock().unwrap();
        let mut changed = false;
        for path in event.paths {
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(parent) = path.parent() else {
                continue;
            };
            if parent == root
                && matches!(
                    name,
                    "connected-folder-registry.json" | "smart-search.json" | "search-index-off"
                )
            {
                pending.reconcile = true;
                self.revision.fetch_add(1, Ordering::AcqRel);
                changed = true;
            } else if let Some(w) = pending.watches.get(parent)
                && w.includes(name)
            {
                let id = w.id().to_owned();
                pending.dirty.insert(id);
                changed = true;
            } else if let Some(w) = pending.watches.get(&path) {
                let id = w.id().to_owned();
                pending.dirty.insert(id);
                changed = true;
            }
        }
        if changed {
            pending.started.get_or_insert_with(Instant::now);
            self.wake.notify_one()
        }
    }
    fn begin_scan(&self, id: &str) -> Option<Scan<'_>> {
        let mut pending = self.changes.lock().unwrap();
        if pending.paused.contains_key(id) {
            return None;
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        pending.scan = Some((id.to_owned(), cancelled.clone()));
        Some(Scan {
            signals: self,
            cancelled,
        })
    }

    fn take(&self, poll: bool, power_check: Option<Instant>) -> Option<(bool, BTreeSet<String>)> {
        let mut p = self.changes.lock().unwrap();
        let rescan = poll.then(|| Instant::now() + Duration::from_secs(60));
        while !self.stopping.load(Ordering::Acquire) {
            if p.reconcile || !p.dirty.is_empty() {
                let elapsed = p.started.get_or_insert_with(Instant::now).elapsed();
                if elapsed < Duration::from_millis(300) {
                    p = self
                        .wake
                        .wait_timeout(p, Duration::from_millis(300) - elapsed)
                        .unwrap()
                        .0;
                    continue;
                }
                p.started = None;
                return Some((
                    std::mem::take(&mut p.reconcile),
                    std::mem::take(&mut p.dirty),
                ));
            }
            if let Some(deadline) = rescan.into_iter().chain(power_check).min() {
                let (next, status) = self
                    .wake
                    .wait_timeout(p, deadline.saturating_duration_since(Instant::now()))
                    .unwrap();
                p = next;
                if status.timed_out() {
                    return Some((
                        std::mem::take(&mut p.reconcile) || Some(deadline) == rescan,
                        std::mem::take(&mut p.dirty),
                    ));
                }
            } else {
                p = self.wake.wait(p).unwrap();
            }
        }
        None
    }
}
struct Scan<'a> {
    signals: &'a Signals,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Scan<'_> {
    fn drop(&mut self) {
        let mut pending = self.signals.changes.lock().unwrap();
        pending.scan = None;
        self.signals.wake.notify_all();
    }
}

/// Holds affected folders out of the background indexer's scan queue.
pub struct SmartSearchPause<'a> {
    signals: &'a Signals,
    folders: &'a [String],
}

impl Drop for SmartSearchPause<'_> {
    fn drop(&mut self) {
        let mut pending = self.signals.changes.lock().unwrap();
        for id in self.folders {
            if let Some(count) = pending.paused.get_mut(id) {
                *count -= 1;
                if *count == 0 {
                    pending.paused.remove(id);
                    pending.dirty.insert(id.clone());
                    pending.started.get_or_insert_with(Instant::now);
                }
            }
        }
        self.signals.wake.notify_all();
    }
}

struct DirectoryWatches {
    backend: Option<RecommendedWatcher>,
    signals: Arc<Signals>,
    degraded: bool,
    per_folder: usize,
}
impl DirectoryWatches {
    fn install(&mut self, path: &Path, kind: Watch, seen: &mut BTreeSet<PathBuf>) {
        if self.backend.is_none() {
            return;
        }
        if seen.len() >= self.per_folder {
            self.degraded = true;
            return;
        }
        seen.insert(path.into());
        let mut pending = self.signals.changes.lock().unwrap();
        if pending.watches.get(path) == Some(&kind) {
            return;
        }
        pending.watches.insert(path.into(), kind);
        drop(pending);
        if self
            .backend
            .as_mut()
            .unwrap()
            .watch(path, RecursiveMode::NonRecursive)
            .is_err()
        {
            self.signals.changes.lock().unwrap().watches.remove(path);
            self.degraded = true;
        }
    }
    fn retain(&mut self, keep: impl Fn(&Path, &Watch) -> bool) {
        let mut p = self.signals.changes.lock().unwrap();
        let removed: Vec<_> = p
            .watches
            .iter()
            .filter(|(path, w)| !keep(path, w))
            .map(|(path, _)| path.clone())
            .collect();
        for path in &removed {
            p.watches.remove(path);
        }
        drop(p);
        if let Some(backend) = &mut self.backend {
            for path in removed {
                let _ = backend.unwatch(&path);
            }
        }
    }
}
struct PowerMonitor {
    read: Box<dyn Fn() -> bool + Send>,
    interval: Duration,
    last: Cell<Option<(Instant, bool)>>,
}

impl PowerMonitor {
    fn next_check(&self) -> Option<Instant> {
        self.last.get().map(|(at, _)| at + self.interval)
    }

    fn paused(&self) -> bool {
        if let Some((at, paused)) = self.last.get()
            && at.elapsed() < self.interval
        {
            return paused;
        }
        let paused = (self.read)();
        self.last.set(Some((Instant::now(), paused)));
        paused
    }
}

fn run(state: PathBuf, signals: Arc<Signals>, power: PowerMonitor) {
    let root = state.clone();
    let events = Arc::clone(&signals);
    let backend = notify::recommended_watcher(move |event| events.event(&root, event))
        .ok()
        .and_then(|mut w| {
            w.watch(&state, RecursiveMode::NonRecursive).ok()?;
            Some(w)
        });
    let mut watches = DirectoryWatches {
        degraded: backend.is_none(),
        backend,
        signals: Arc::clone(&signals),
        per_folder: system_watch_budget(),
    };
    let mut opted = BTreeMap::new();
    let mut parked = BTreeSet::new();
    while let Some((reconcile, mut dirty)) = signals.take(
        watches.degraded,
        if parked.is_empty() {
            None
        } else {
            power.next_check()
        },
    ) {
        if reconcile {
            let config = (|| -> io::Result<_> {
                let profile = root_dir(&state)?;
                if !settings::enabled_at(&profile)? {
                    return Ok(BTreeMap::new());
                }
                let rows = preferences(&profile)?;
                let reg = Registry::load(&state)?;
                Ok(reg
                    .folders()
                    .iter()
                    .filter(|f| rows.get(&f.id).is_some_and(|r| r["mode"] == "on"))
                    .map(|f| (f.id.clone(), f.clone()))
                    .collect::<BTreeMap<_, _>>())
            })();
            match config {
                Ok(registered) => opted = registered,
                Err(_) => {
                    watches.degraded = true;
                    continue;
                }
            }
            watches.retain(|_, w| opted.contains_key(w.id()));
            dirty.extend(opted.keys().cloned());
        }
        let revision = signals.revision.load(Ordering::Acquire);
        let cancelled = || {
            signals.stopping.load(Ordering::Acquire)
                || signals.revision.load(Ordering::Acquire) != revision
        };
        dirty.append(&mut parked);
        for id in dirty {
            if cancelled() {
                break;
            }
            let Some(folder) = opted.get(&id) else {
                continue;
            };
            if power.paused() {
                parked.insert(id);
                continue;
            }
            let Some(scan) = signals.begin_scan(&id) else {
                continue;
            };
            let scan_cancelled =
                || cancelled() || scan.cancelled.load(Ordering::Acquire) || power.paused();
            let meta = folder.root.join(".amplefile");
            let logs = meta.join("conversations");
            let settings = state
                .join("state/connected-folders")
                .join(state_key(&folder.root));
            let mut seen = BTreeSet::new();
            let mut subscribe = |path: &Path| {
                let rule = if path == meta {
                    Watch::Portable(id.clone())
                } else if path == logs {
                    Watch::Conversations(id.clone())
                } else {
                    Watch::Content(id.clone())
                };
                // The walk opened this directory under its pinned root before requesting the watch.
                watches.install(path, rule, &mut seen)
            };
            match sync::refresh_watching(&state, folder, &mut subscribe, &scan_cancelled) {
                Ok((_, more)) => {
                    watches.install(&settings, Watch::State(id.clone()), &mut seen);
                    watches.retain(|path, w| w.id() != id || seen.contains(path));
                    if more {
                        signals.dirty(id);
                    }
                }
                Err(_) if power.paused() => {
                    parked.insert(id);
                }
                Err(_) if !scan_cancelled() => {
                    watches.degraded = true;
                }
                Err(_) => {}
            }
        }
    }
}
/// The interactive host owns this lease. A fresh profile waits on configuration
/// changes without scanning any disk content.
pub struct SmartSearchService {
    signals: Arc<Signals>,
    worker: Mutex<Option<JoinHandle<()>>>,
}
impl SmartSearchService {
    pub fn start(state: &Path) -> io::Result<Self> {
        Self::start_with_power(state, || false)
    }

    pub fn start_with_power(
        state: &Path,
        paused: impl Fn() -> bool + Send + 'static,
    ) -> io::Result<Self> {
        Self::start_with_monitor(
            state,
            PowerMonitor {
                read: Box::new(paused),
                interval: Duration::from_secs(20),
                last: Cell::new(None),
            },
        )
    }

    fn start_with_monitor(state: &Path, power: PowerMonitor) -> io::Result<Self> {
        let state = state.canonicalize()?;
        if !smart_search_master_enabled(&state)?
            && let Err(err) = set_smart_search_master(&state, false)
        {
            eprintln!("Smart Search remains off. Some search caches could not be removed: {err}");
        }
        let signals = Arc::new(Signals {
            changes: Mutex::new(Pending {
                reconcile: true,
                ..Default::default()
            }),
            wake: Condvar::new(),
            stopping: AtomicBool::new(false),
            revision: AtomicU64::new(0),
        });
        let owned = Arc::clone(&signals);
        let worker = thread::Builder::new()
            .name("amplefile-smart-search".into())
            .spawn(move || run(state, owned, power))?;
        Ok(Self {
            signals,
            worker: Mutex::new(Some(worker)),
        })
    }
    pub fn wake(&self) {
        self.signals.control()
    }
    /// Let any blocking file read finish before the caller ejects its drive.
    /// On timeout, return the ID of the folder that still has an active scan.
    pub fn pause<'a>(
        &'a self,
        folders: &'a [String],
        timeout: Duration,
    ) -> Result<SmartSearchPause<'a>, String> {
        let pause = SmartSearchPause {
            signals: &self.signals,
            folders,
        };
        let mut pending = self.signals.changes.lock().unwrap();
        for id in folders {
            *pending.paused.entry(id.clone()).or_default() += 1;
        }
        let deadline = Instant::now() + timeout;
        loop {
            let Some((id, cancelled)) = &pending.scan else {
                return Ok(pause);
            };
            if !folders.contains(id) {
                return Ok(pause);
            }
            cancelled.store(true, Ordering::Release);
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                let id = id.clone();
                drop(pending);
                return Err(id);
            }
            pending = self
                .signals
                .wake
                .wait_timeout(pending, remaining)
                .unwrap()
                .0;
        }
    }

    pub fn shutdown(&self) {
        self.stop()
    }
    fn stop(&self) {
        let pending = self.signals.changes.lock().unwrap();
        self.signals.stopping.store(true, Ordering::Release);
        self.signals.wake.notify_one();
        drop(pending);
        if let Some(worker) = self.worker.lock().unwrap().take() {
            let _ = worker.join();
        }
    }
}
impl Drop for SmartSearchService {
    fn drop(&mut self) {
        self.stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_watch_allowance_is_a_bounded_share_of_the_linux_limit_per_folder() -> io::Result<()> {
        for (limit, expected) in [
            (None, 8192),
            (Some("broken"), 8192),
            (Some("0"), 8192),
            (Some("127"), 256),
            (Some("65536\n"), 8192),
            (Some("1048576"), 16384),
        ] {
            assert_eq!(watch_budget(limit), expected);
        }
        let files = tempfile::tempdir()?;
        let service = SmartSearchService::start(files.path())?;
        let mut watches = DirectoryWatches {
            backend: Some(notify::recommended_watcher(|_| {}).map_err(io::Error::other)?),
            signals: Arc::clone(&service.signals),
            degraded: false,
            per_folder: 2,
        };
        for folder in ["First", "Second"] {
            let mut seen = BTreeSet::new();
            for name in ["One", "Two", "Three"] {
                let dir = files.path().join(folder).join(name);
                std::fs::create_dir_all(&dir)?;
                watches.install(&dir, Watch::Content(folder.into()), &mut seen);
            }
            assert_eq!(seen.len(), 2);
        }
        assert_eq!(service.signals.changes.lock().unwrap().watches.len(), 4);
        service.shutdown();
        Ok(())
    }

    #[test]
    fn low_power_parks_pending_index_work_and_automatically_resumes_it() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let state = scratch.path().join("profile");
        let root = scratch.path().join("Project");
        std::fs::create_dir(&root)?;
        std::fs::write(root.join("notes.txt"), "telescope in the archive")?;
        let folder = Registry::connect(&state, &root)?;
        set_smart_search_enabled(&state, &folder, true)?;
        let paused = Arc::new(AtomicBool::new(true));
        let power = Arc::clone(&paused);
        let (probe, sampled) = std::sync::mpsc::channel();
        let service = SmartSearchService::start_with_monitor(
            &state,
            PowerMonitor {
                read: Box::new(move || {
                    let value = power.load(Ordering::Acquire);
                    let _ = probe.send(value);
                    value
                }),
                interval: Duration::from_millis(40),
                last: Cell::new(None),
            },
        )?;
        for _ in 0..2 {
            assert!(
                sampled
                    .recv_timeout(Duration::from_secs(5))
                    .expect("power check")
            );
        }
        assert_eq!(smart_search_status(&state, &folder)?.last_sync_at, None);
        assert!(
            smart_search(&state, &folder, "telescope", 2)?
                .hits
                .is_empty()
        );
        paused.store(false, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if smart_search(&state, &folder, "telescope", 2)?.hits.len() == 1 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "index should resume without a new file event"
            );
            thread::sleep(Duration::from_millis(25));
        }
        service.shutdown();
        Ok(())
    }

    #[test]
    fn pause_cancels_in_flight_work_and_prevents_rescanning_until_release() -> io::Result<()> {
        let state = tempfile::tempdir()?;
        let service = SmartSearchService::start(state.path())?;
        let folders = vec!["leaving".to_owned()];
        let scan = service.signals.begin_scan(&folders[0]).unwrap();
        let (started, released) = std::sync::mpsc::sync_channel(0);
        thread::scope(|scope| {
            let pause = scope.spawn(|| {
                started.send(()).unwrap();
                service.pause(&folders, Duration::from_secs(2))
            });
            released.recv().unwrap();
            let deadline = Instant::now() + Duration::from_secs(1);
            while !scan.cancelled.load(Ordering::Acquire) && Instant::now() < deadline {
                thread::yield_now();
            }
            assert!(scan.cancelled.load(Ordering::Acquire));
            assert!(!pause.is_finished());
            drop(scan);
            let guard = pause.join().unwrap().expect("pending read finished");
            assert!(service.signals.begin_scan(&folders[0]).is_none());
            assert!(service.signals.begin_scan("other").is_some());
            drop(guard);
            assert!(service.signals.begin_scan(&folders[0]).is_some());
        });
        Ok(())
    }
}
