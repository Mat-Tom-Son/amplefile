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

    fn lookup(&mut self, mime: &str) -> Arc<[Application]> {
        if self.by_mime.len() >= 64 {
            self.by_mime.clear();
        }
        if self.watcher.is_none() {
            return open_with::applications_for_mime(mime).into();
        }
        let apps = self
            .by_mime
            .entry(mime.to_owned())
            .or_insert_with(|| open_with::application_entries_for_mime(mime).into());
        open_with::resume_icon_resolution(apps);
        apps.clone()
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
    cache.lookup(&mime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process::Command};

    #[test]
    fn a_cached_mime_entry_resolves_an_icon_skipped_on_an_earlier_open() {
        const FIXTURE: &str = "AMPLEFILE_TEST_OPEN_WITH_CACHE";
        let Some(root) = env::var_os(FIXTURE).map(PathBuf::from) else {
            let root = tempfile::tempdir().unwrap();
            let result = Command::new(env::current_exe().unwrap())
                .args(["--exact", "open_with::cache::tests::a_cached_mime_entry_resolves_an_icon_skipped_on_an_earlier_open"])
                .env(FIXTURE, root.path())
                .env("HOME", root.path().join("home"))
                .env("XDG_CONFIG_HOME", root.path().join("config"))
                .env("XDG_CONFIG_DIRS", root.path().join("system-config"))
                .env("XDG_DATA_HOME", root.path().join("data"))
                .env("XDG_DATA_DIRS", root.path().join("system-data"))
                .env("XDG_ICON_THEME", "hicolor")
                .env_remove("XDG_CURRENT_DESKTOP")
                .output().unwrap();
            assert!(
                result.status.success(),
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        };
        let apps = root.join("data/applications");
        let config = root.join("config");
        fs::create_dir_all(&apps).unwrap();
        fs::create_dir_all(&config).unwrap();
        let entry = apps.join("reader.desktop");
        let icon = root.join("reader.svg");
        fs::write(&icon, "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        fs::write(&entry, format!(
            "[Desktop Entry]\nType=Application\nName=Fixture Reader\nExec=/usr/bin/true %f\nMimeType=application/pdf;\nIcon={}\n",
            icon.display()
        )).unwrap();
        fs::write(
            config.join("mimeapps.list"),
            "[Default Applications]\napplication/pdf=reader.desktop;\n",
        )
        .unwrap();

        let mut cache = Cache::new();
        assert!(cache.watcher.is_some());
        // Associate a real desktop entry, then seed what an exhausted icon
        // budget leaves in the live MIME cache.
        let first_open: Arc<[Application]> =
            open_with::application_entries_for_mime("application/pdf").into();
        assert_eq!(first_open.len(), 1);
        assert!(first_open[0].icon.is_none());
        cache
            .by_mime
            .insert("application/pdf".into(), first_open.clone());
        fs::remove_file(entry).unwrap();

        let next_open = cache.lookup("application/pdf");
        assert_eq!(next_open.len(), 1);
        assert_eq!(next_open[0].label, "Fixture Reader (Default)");
        assert_eq!(next_open[0].icon.as_deref(), Some(icon.as_path()));
        assert!(first_open[0].icon.is_none());
        assert!(Arc::ptr_eq(&next_open, &cache.lookup("application/pdf")));
    }
}
