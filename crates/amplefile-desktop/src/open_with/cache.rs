//! Linux desktop entries are shared by every file window. Watch the XDG
//! locations only after the first chooser is opened, and keep parsed results
//! by the file's detected MIME type.
use amplefile_platform::linux_file_manager::open_with::{self, Application};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

struct Cache {
    by_mime: HashMap<String, Arc<[Application]>>,
    invalidated: Arc<AtomicBool>,
    watcher: Option<RecommendedWatcher>,
    started: Instant,
}

impl Cache {
    fn new() -> Self {
        let invalidated = Arc::new(AtomicBool::new(false));
        let flag = invalidated.clone();
        let locations = open_with::discovery_locations();
        let relevant = locations.clone();
        let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            if event.is_ok_and(|event| {
                matches!(event.kind, EventKind::Access(_))
                    || (!event.paths.is_empty()
                        && !event.paths.iter().any(|path| {
                            relevant
                                .iter()
                                .any(|(root, _)| path.starts_with(root) || root.starts_with(path))
                        }))
            }) {
                return;
            }
            flag.store(true, Ordering::Release);
        })
        .ok()
        .map(|watcher| install_watches(watcher, locations));
        Self {
            by_mime: HashMap::new(),
            invalidated,
            watcher,
            started: Instant::now(),
        }
    }
}

fn install_watches(
    mut watcher: RecommendedWatcher,
    locations: Vec<(PathBuf, bool)>,
) -> RecommendedWatcher {
    let mut watched = HashSet::<PathBuf>::new();
    for (dir, recursive) in locations {
        if let Some(existing) = dir.ancestors().find(|path| path.is_dir()) {
            let mode = if existing == dir && recursive {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            if watched.insert(existing.into()) {
                let _ = watcher.watch(existing, mode);
            }
        }
    }
    watcher
}

pub(super) fn applications(path: &Path) -> Arc<[Application]> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let mime = open_with::file_mime_type(path);
    let mut cache = CACHE
        .get_or_init(|| Mutex::new(Cache::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if cache.invalidated.load(Ordering::Acquire)
        || cache.started.elapsed() >= Duration::from_secs(300)
    {
        *cache = Cache::new();
    }
    if cache.by_mime.len() >= 64 {
        cache.by_mime.clear();
    }
    if cache.watcher.is_none() {
        return open_with::applications_for_mime(&mime).into();
    }
    if let Some(apps) = cache.by_mime.get_mut(&mime) {
        open_with::resume_icon_resolution(apps);
        return apps.clone();
    }
    let apps: Arc<[Application]> = open_with::applications_for_mime(&mime).into();
    cache.by_mime.insert(mime, apps.clone());
    apps
}
