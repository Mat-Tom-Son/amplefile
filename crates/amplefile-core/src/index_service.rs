//! One sleeping coordinator per interactive profile. It watches the directories
//! an authorized index walk actually entered; excluded trees get no watches.
use super::*;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

const MAX_WATCHES: usize = 8192;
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
    fn take(&self, poll: bool) -> Option<(bool, BTreeSet<String>)> {
        let mut p = self.changes.lock().unwrap();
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
            if poll {
                let (next, status) = self.wake.wait_timeout(p, Duration::from_secs(60)).unwrap();
                p = next;
                if status.timed_out() {
                    p.reconcile = true;
                }
            } else {
                p = self.wake.wait(p).unwrap();
            }
        }
        None
    }
}
struct DirectoryWatches {
    backend: Option<RecommendedWatcher>,
    signals: Arc<Signals>,
    degraded: bool,
}
impl DirectoryWatches {
    fn install(&mut self, path: &Path, kind: Watch, seen: &mut BTreeSet<PathBuf>) {
        if self.backend.is_none() {
            return;
        }
        if seen.len() >= MAX_WATCHES {
            self.degraded = true;
            return;
        }
        seen.insert(path.into());
        let mut pending = self.signals.changes.lock().unwrap();
        if pending.watches.get(path) == Some(&kind) {
            return;
        }
        if pending.watches.len() >= MAX_WATCHES {
            self.degraded = true;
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
fn run(state: PathBuf, signals: Arc<Signals>) {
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
    };
    let mut opted = BTreeMap::new();
    while let Some((reconcile, mut dirty)) = signals.take(watches.degraded) {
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
        for id in dirty {
            if cancelled() {
                break;
            }
            let Some(folder) = opted.get(&id) else {
                continue;
            };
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
            match sync::refresh_watching(&state, folder, &mut subscribe, &cancelled) {
                Ok((_, more)) => {
                    watches.install(&settings, Watch::State(id.clone()), &mut seen);
                    watches.retain(|path, w| w.id() != id || seen.contains(path));
                    if more {
                        signals.dirty(id);
                    }
                }
                Err(_) if !cancelled() => {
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
    worker: Option<JoinHandle<()>>,
}
impl SmartSearchService {
    pub fn start(state: &Path) -> io::Result<Self> {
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
            .spawn(move || run(state, owned))?;
        Ok(Self {
            signals,
            worker: Some(worker),
        })
    }
    pub fn wake(&self) {
        self.signals.control()
    }
    pub fn shutdown(mut self) {
        self.stop()
    }
    fn stop(&mut self) {
        let pending = self.signals.changes.lock().unwrap();
        self.signals.stopping.store(true, Ordering::Release);
        self.signals.wake.notify_one();
        drop(pending);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for SmartSearchService {
    fn drop(&mut self) {
        self.stop()
    }
}
