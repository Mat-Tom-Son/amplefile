//! One sleeping coordinator per interactive profile. It watches the directories
//! an authorized index walk actually entered; excluded trees get no watches.
use super::*;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    cell::Cell,
    collections::BTreeSet,
    sync::{
        Arc, Condvar, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

fn watch_budget(limit: Option<&str>) -> usize {
    limit
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|&value| value > 0)
        .map_or(8_192, |value| (value / 8).min(8_192))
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
    AgentBootstrap(&'static str),
}
impl Watch {
    fn id(&self) -> &str {
        match self {
            Self::Content(id) | Self::Portable(id) | Self::Conversations(id) | Self::State(id) => {
                id
            }
            Self::AgentBootstrap(_) => AGENT_INDEX_SCOPE,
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
            Self::AgentBootstrap(child) => name == *child,
        }
    }
}
/// Live coordinator state that is not part of the committed search index.
#[derive(Default, Debug, PartialEq, Eq, Clone, Deserialize, Serialize)]
pub struct IndexActivity {
    pub work: Option<IndexWork>,
    pub watch_unavailable: bool,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Deserialize, Serialize)]
pub enum IndexWork {
    Scheduled,
    Queued,
    Reserved,
    Battery,
}

#[derive(Default)]
struct Pending {
    reconcile: bool,
    dispatching_reconcile: bool,
    dirty: BTreeSet<String>,
    working: BTreeSet<String>,
    started: Option<Instant>,
    watches: BTreeMap<PathBuf, Watch>,
    paused: BTreeMap<String, usize>,
    battery: BTreeSet<String>,
    watch_unavailable: BTreeSet<String>,
    watching_failed: bool,
    scan: Option<(String, Arc<AtomicBool>)>,
}
impl Pending {
    fn activity(&self, id: &str) -> IndexActivity {
        let scheduled = self.reconcile
            || self.dispatching_reconcile
            || self.working.contains(id)
            || self.dirty.contains(id);
        let work = if self.battery.contains(id) {
            Some(IndexWork::Battery)
        } else if self.paused.contains_key(id) {
            Some(IndexWork::Reserved)
        } else if scheduled {
            Some(
                if self.scan.as_ref().is_some_and(|(active, _)| active != id) {
                    IndexWork::Queued
                } else {
                    IndexWork::Scheduled
                },
            )
        } else {
            None
        };
        IndexActivity {
            work,
            watch_unavailable: self.watching_failed || self.watch_unavailable.contains(id),
        }
    }

    fn dispatch(&mut self, due: bool) -> (bool, BTreeSet<String>) {
        self.dispatching_reconcile = std::mem::take(&mut self.reconcile) || due;
        let dirty = std::mem::take(&mut self.dirty);
        self.working.extend(dirty.iter().cloned());
        (self.dispatching_reconcile, dirty)
    }
}

struct Signals {
    changes: Mutex<Pending>,
    wake: Condvar,
    stopping: AtomicBool,
    revision: AtomicU64,
}
fn services() -> &'static Mutex<BTreeMap<PathBuf, Weak<Signals>>> {
    static SERVICES: OnceLock<Mutex<BTreeMap<PathBuf, Weak<Signals>>>> = OnceLock::new();
    SERVICES.get_or_init(Mutex::default)
}

/// Ranked queries in the owning Engine can see work between admission and
/// the durable refresh lock, including work parked until power allows it.
pub(super) fn catching_up(state: &Path, id: &str) -> bool {
    let signals = services()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(state)
        .and_then(Weak::upgrade);
    signals.is_some_and(|signals| {
        let pending = signals.pending();
        !signals.stopping.load(Ordering::Acquire)
            && (pending.reconcile
                || pending.dispatching_reconcile
                || pending.dirty.contains(id)
                || pending.working.contains(id)
                || pending
                    .scan
                    .as_ref()
                    .is_some_and(|(scanning, _)| scanning == id))
    })
}

impl Signals {
    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn control(&self) {
        let mut p = self.pending();
        p.reconcile = true;
        p.started.get_or_insert_with(Instant::now);
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.wake.notify_one()
    }
    fn dirty(&self, id: String) {
        let mut p = self.pending();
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
        let mut pending = self.pending();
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
                    "connected-folder-registry.json"
                        | "smart-search.json"
                        | "search-index-off"
                        | "management"
                )
            {
                pending.reconcile = true;
                self.revision.fetch_add(1, Ordering::AcqRel);
                changed = true;
            } else if parent == root
                && name == "state"
                && matches!(event.kind, EventKind::Create(_))
            {
                pending.dirty.insert(AGENT_INDEX_SCOPE.into());
                changed = true;
            } else if let Some(w) = pending.watches.get(parent)
                && w.includes(name)
                && (!matches!(w, Watch::AgentBootstrap(_))
                    || matches!(event.kind, EventKind::Create(_)))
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
        let mut pending = self.pending();
        pending.working.remove(id);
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
        let mut p = self.pending();
        let rescan = poll.then(|| Instant::now() + Duration::from_secs(60));
        while !self.stopping.load(Ordering::Acquire) {
            if p.reconcile || !p.dirty.is_empty() {
                let elapsed = p.started.get_or_insert_with(Instant::now).elapsed();
                if elapsed < Duration::from_millis(300) {
                    p = self
                        .wake
                        .wait_timeout(p, Duration::from_millis(300) - elapsed)
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .0;
                    continue;
                }
                p.started = None;
                return Some(p.dispatch(false));
            }
            if let Some(deadline) = rescan.into_iter().chain(power_check).min() {
                let (next, status) = self
                    .wake
                    .wait_timeout(p, deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                p = next;
                if status.timed_out() {
                    return Some(p.dispatch(Some(deadline) == rescan));
                }
            } else {
                p = self
                    .wake
                    .wait(p)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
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
        let mut pending = self.signals.pending();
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
        let mut pending = self.signals.pending();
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
    capacity: usize,
    allowances: BTreeMap<String, usize>,
    installed: BTreeMap<String, usize>,
}
impl DirectoryWatches {
    fn rebalance(&mut self, folders: impl ExactSizeIterator<Item = String>) {
        let count = folders.len().max(1);
        let share = self.capacity / count;
        let remainder = self.capacity % count;
        self.allowances = folders
            .enumerate()
            .map(|(i, id)| (id, share + usize::from(i < remainder)))
            .collect();
        let mut available = self.allowances.clone();
        self.retain(|_, watch| {
            let Some(slots) = available.get_mut(watch.id()).filter(|slots| **slots > 0) else {
                return false;
            };
            *slots -= 1;
            true
        });
    }

    fn install(&mut self, path: &Path, kind: Watch, seen: &mut BTreeSet<PathBuf>) -> bool {
        let Some(backend) = self.backend.as_mut() else {
            return false;
        };
        let allowance = self.allowances.get(kind.id()).copied().unwrap_or(0);
        let mut pending = self.signals.pending();
        if pending.watches.get(path) == Some(&kind) {
            seen.insert(path.into());
            return true;
        }
        if seen.len() >= allowance || pending.watches.contains_key(path) {
            self.degraded = true;
            return false;
        }
        // A watch from the previous walk can occupy this folder's slot. Replace
        // an unvisited path before installing another kernel watch.
        let count = self.installed.entry(kind.id().to_owned()).or_default();
        if *count >= allowance {
            let stale = pending
                .watches
                .iter()
                .rev()
                .find(|(path, watch)| watch.id() == kind.id() && !seen.contains(*path))
                .map(|(path, _)| path.clone());
            if let Some(stale) = stale {
                pending.watches.remove(&stale);
                *count -= 1;
                drop(pending);
                let _ = backend.unwatch(&stale);
                pending = self.signals.pending();
            } else {
                self.degraded = true;
                return false;
            }
        }
        if pending.watches.len() >= self.capacity {
            self.degraded = true;
            return false;
        }
        pending.watches.insert(path.into(), kind);
        drop(pending);
        if backend.watch(path, RecursiveMode::NonRecursive).is_ok() {
            *count += 1;
            seen.insert(path.into());
            true
        } else {
            self.signals.pending().watches.remove(path);
            self.degraded = true;
            false
        }
    }
    fn retain(&mut self, mut keep: impl FnMut(&Path, &Watch) -> bool) {
        let mut p = self.signals.pending();
        let removed: Vec<_> = p
            .watches
            .iter()
            .filter(|(path, w)| !keep(path, w))
            .map(|(path, _)| path.clone())
            .collect();
        for path in &removed {
            if let Some(watch) = p.watches.remove(path)
                && let Some(count) = self.installed.get_mut(watch.id())
            {
                *count -= 1;
                if *count == 0 {
                    self.installed.remove(watch.id());
                }
            }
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
    let budget = system_watch_budget();
    let backend = (budget > 0)
        .then(|| notify::recommended_watcher(move |event| events.event(&root, event)).ok())
        .flatten()
        .and_then(|mut w| {
            w.watch(&state, RecursiveMode::NonRecursive).ok()?;
            Some(w)
        });
    signals.pending().watching_failed = backend.is_none();
    let mut watches = DirectoryWatches {
        degraded: backend.is_none(),
        backend,
        signals: Arc::clone(&signals),
        capacity: budget.saturating_sub(1), // The profile watcher uses one slot.
        allowances: BTreeMap::new(),
        installed: BTreeMap::new(),
    };
    let mut opted = BTreeMap::new();
    let mut agent_enabled = false;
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
                    return Ok((false, BTreeMap::new()));
                }
                let rows = preferences(&profile)?;
                let reg = Registry::load(&state)?;
                Ok((
                    true,
                    reg.folders()
                        .iter()
                        .filter(|f| rows.get(&f.id).is_some_and(|r| r["mode"] == "on"))
                        .map(|f| (f.id.clone(), f.clone()))
                        .collect::<BTreeMap<_, _>>(),
                ))
            })();
            match config {
                Ok((enabled, registered)) => {
                    opted = registered;
                    agent_enabled = enabled;
                }
                Err(_) => {
                    watches.degraded = true;
                    let mut pending = signals.pending();
                    pending.dispatching_reconcile = false;
                    pending.working = parked.clone();
                    continue;
                }
            }
            let scopes: Vec<_> = opted
                .keys()
                .cloned()
                .chain(agent_enabled.then(|| AGENT_INDEX_SCOPE.to_owned()))
                .collect();
            signals
                .pending()
                .watch_unavailable
                .retain(|id| opted.contains_key(id));
            watches.rebalance(scopes.iter().cloned());
            dirty.extend(scopes);
        }
        let revision = signals.revision.load(Ordering::Acquire);
        let cancelled = || {
            signals.stopping.load(Ordering::Acquire)
                || signals.revision.load(Ordering::Acquire) != revision
        };
        dirty.append(&mut parked);
        {
            let mut pending = signals.pending();
            pending.dispatching_reconcile = false;
            pending.working = dirty.clone();
        }
        for id in dirty {
            if cancelled() {
                break;
            }
            let folder = opted.get(&id);
            if folder.is_none() && !(id == AGENT_INDEX_SCOPE && agent_enabled) {
                let mut pending = signals.pending();
                pending.working.remove(&id);
                pending.battery.remove(&id);
                continue;
            }
            if power.paused() {
                signals.pending().battery.insert(id.clone());
                parked.insert(id);
                continue;
            }
            // The power sample applies to every parked folder. They become
            // queued as soon as the first scan resumes.
            signals.pending().battery.clear();
            let Some(scan) = signals.begin_scan(&id) else {
                continue;
            };
            let scan_cancelled =
                || cancelled() || scan.cancelled.load(Ordering::Acquire) || power.paused();
            let root = folder.map_or_else(|| state.join("management"), |f| f.root.clone());
            let meta = root.join(".amplefile");
            let logs = meta.join("conversations");
            let records = state.join("state");
            let agent_record = records.join(AGENT_INDEX_SCOPE);
            let agent_index = agent_record.join("index");
            let mut seen = BTreeSet::new();
            let mut watch_unavailable = false;
            let mut subscribe = |path: &Path| {
                let rule = if path == meta {
                    Watch::Portable(id.clone())
                } else if path == logs {
                    Watch::Conversations(id.clone())
                } else if folder.is_none() && path == records {
                    Watch::AgentBootstrap(AGENT_INDEX_SCOPE)
                } else if folder.is_none() && path == agent_record {
                    Watch::AgentBootstrap("index")
                } else if folder.is_none() && path == agent_index {
                    Watch::AgentBootstrap("index.sqlite")
                } else {
                    Watch::Content(id.clone())
                };
                // The walk opened this directory under its pinned root before requesting the watch.
                watch_unavailable |= !watches.install(path, rule, &mut seen);
            };
            let outcome = if let Some(folder) = folder {
                sync::refresh_watching(&state, folder, &mut subscribe, &scan_cancelled)
                    .map(|(_, more)| more)
            } else {
                sync::refresh_agent_watching(&state, &mut subscribe, &scan_cancelled)
            };
            match outcome {
                Ok(more) => {
                    if let Some(folder) = folder {
                        let settings = state
                            .join("state/connected-folders")
                            .join(state_key(&folder.root));
                        watch_unavailable |=
                            !watches.install(&settings, Watch::State(id.clone()), &mut seen);
                        let mut pending = signals.pending();
                        if watch_unavailable {
                            pending.watch_unavailable.insert(id.clone());
                        } else {
                            pending.watch_unavailable.remove(&id);
                        }
                    }
                    watches.retain(|path, w| w.id() != id || seen.contains(path));
                    if more {
                        signals.dirty(id);
                    }
                }
                Err(_) if power.paused() => {
                    let mut pending = signals.pending();
                    pending.working.insert(id.clone());
                    pending.battery.insert(id.clone());
                    parked.insert(id);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock && !scan_cancelled() => {
                    signals.dirty(id);
                }
                Err(_) if !scan_cancelled() => {
                    watches.degraded = true;
                }
                Err(_) => {}
            }
        }
        let mut pending = signals.pending();
        pending.working = parked.clone();
        pending.battery.clone_from(&parked);
    }
}
/// The interactive host owns this lease. A fresh profile waits on configuration
/// changes without scanning any disk content.
pub struct SmartSearchService {
    state: PathBuf,
    signals: Arc<Signals>,
    worker: Mutex<Option<JoinHandle<()>>>,
}
impl SmartSearchService {
    pub fn start(state: &Path) -> crate::CoreResult<Self> {
        Self::start_with_power(state, || false)
    }

    pub fn start_with_power(
        state: &Path,
        paused: impl Fn() -> bool + Send + 'static,
    ) -> crate::CoreResult<Self> {
        Self::start_with_monitor(
            state,
            PowerMonitor {
                read: Box::new(paused),
                interval: Duration::from_secs(20),
                last: Cell::new(None),
            },
        )
    }

    fn start_with_monitor(state: &Path, power: PowerMonitor) -> crate::CoreResult<Self> {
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
        let profile = state.clone();
        let worker = thread::Builder::new()
            .name("amplefile-smart-search".into())
            .spawn(move || run(profile, owned, power))?;
        services()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(state.clone(), Arc::downgrade(&signals));
        Ok(Self {
            state,
            signals,
            worker: Mutex::new(Some(worker)),
        })
    }
    pub fn activity(
        &self,
        folders: impl IntoIterator<Item = String>,
    ) -> BTreeMap<String, IndexActivity> {
        let pending = self.signals.pending();
        folders
            .into_iter()
            .map(|id| {
                let activity = pending.activity(&id);
                (id, activity)
            })
            .collect()
    }

    pub fn folder_changed(&self, id: &str) {
        self.signals.dirty(id.to_owned());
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
        let mut pending = self.signals.pending();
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
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    pub fn shutdown(&self) {
        self.stop()
    }
    fn stop(&self) {
        let pending = self.signals.pending();
        self.signals.stopping.store(true, Ordering::Release);
        self.signals.wake.notify_one();
        drop(pending);
        if let Some(worker) = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = worker.join();
            let mut services = services()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if services
                .get(&self.state)
                .is_some_and(|signals| signals.ptr_eq(&Arc::downgrade(&self.signals)))
            {
                services.remove(&self.state);
            }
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
    fn index_watch_capacity_is_shared_and_rebalanced_between_folders() -> io::Result<()> {
        for (limit, expected) in [
            (None, 8192),
            (Some("broken"), 8192),
            (Some("0"), 8192),
            (Some("127"), 15),
            (Some("65536\n"), 8192),
            (Some("1048576"), 8192),
        ] {
            assert_eq!(watch_budget(limit), expected);
        }
        let files = tempfile::tempdir()?;
        let service = SmartSearchService::start(files.path())?;
        let mut watches = DirectoryWatches {
            backend: Some(notify::recommended_watcher(|_| {}).map_err(io::Error::other)?),
            signals: Arc::clone(&service.signals),
            degraded: false,
            capacity: 4,
            allowances: BTreeMap::new(),
            installed: BTreeMap::new(),
        };
        let scan = |watches: &mut DirectoryWatches, folder: &str| -> io::Result<usize> {
            let mut seen = BTreeSet::new();
            for name in ["One", "Two", "Three", "Four", "Five"] {
                let dir = files.path().join(folder).join(name);
                std::fs::create_dir_all(&dir)?;
                watches.install(&dir, Watch::Content(folder.into()), &mut seen);
            }
            Ok(seen.len())
        };
        watches.rebalance(["First".to_owned()].into_iter());
        assert_eq!(scan(&mut watches, "First")?, 4);
        watches.rebalance(["First".to_owned(), "Second".to_owned()].into_iter());
        assert_eq!(scan(&mut watches, "First")?, 2);
        assert_eq!(scan(&mut watches, "Second")?, 2);
        assert_eq!(service.signals.changes.lock().unwrap().watches.len(), 4);
        watches.rebalance(["Second".to_owned()].into_iter());
        assert_eq!(scan(&mut watches, "Second")?, 4);
        assert!(watches.degraded);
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
        assert_eq!(
            service.activity([folder.id.clone()])[&folder.id].work,
            Some(IndexWork::Battery)
        );
        let waiting = smart_search(&state, &folder, "telescope", 2)?;
        assert!(waiting.hits.is_empty());
        assert_eq!(
            waiting.coverage["running"], true,
            "queued work under low power"
        );
        let across = smart_search_everywhere(&state, "telescope", &RecallOptions::default())?;
        assert_eq!(across.coverage["running"], true);
        paused.store(false, Ordering::Release);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match smart_search(&state, &folder, "telescope", 2) {
                Ok(result) if result.hits.len() == 1 => break,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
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
            assert_eq!(
                service.activity(folders.clone())[&folders[0]].work,
                Some(IndexWork::Reserved)
            );
            assert!(service.signals.begin_scan("other").is_some());
            drop(guard);
            assert!(service.signals.begin_scan(&folders[0]).is_some());
        });
        Ok(())
    }
}
