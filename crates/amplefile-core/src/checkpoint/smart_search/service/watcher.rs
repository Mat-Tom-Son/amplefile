use super::Signals;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
#[cfg(target_os = "macos")]
use std::{collections::BTreeMap, path::PathBuf};
use std::{path::Path, sync::Arc};

// FSEvents already reports whole trees. notify implements NonRecursive by
// filtering those events in memory, and stops the *entire* stream on every
// watch/unwatch. Doing this for every subdirectory can lose a write to an
// unrelated folder. Keep the OS subscriptions stable while the walk updates
// its existing per-directory filter in Pending::watches.
pub(super) struct IndexWatcher {
    watcher: RecommendedWatcher,
    #[cfg(target_os = "macos")]
    profile: PathBuf,
    #[cfg(target_os = "macos")]
    roots: BTreeMap<PathBuf, String>,
    #[cfg(target_os = "macos")]
    restarted: bool,
}

impl IndexWatcher {
    pub(super) fn start(state: &Path, signals: Arc<Signals>) -> notify::Result<Self> {
        let root = state.to_owned();
        let mut watcher = notify::recommended_watcher(move |event| signals.event(&root, event))?;
        #[cfg(target_os = "macos")]
        {
            if state.to_str().is_none() {
                return Err(notify::Error::path_not_found());
            }
            watcher.watch(state, RecursiveMode::Recursive)?;
        }
        #[cfg(not(target_os = "macos"))]
        watcher.watch(state, RecursiveMode::NonRecursive)?;
        Ok(Self {
            watcher,
            #[cfg(target_os = "macos")]
            profile: state.to_owned(),
            #[cfg(target_os = "macos")]
            roots: BTreeMap::new(),
            #[cfg(target_os = "macos")]
            restarted: false,
        })
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn add(&mut self, path: &Path, _: &str) -> notify::Result<()> {
        self.watcher.watch(path, RecursiveMode::NonRecursive)
    }

    #[cfg(target_os = "macos")]
    pub(super) fn add(&mut self, path: &Path, scope: &str) -> notify::Result<()> {
        // Give nested Connected Folders independent subscriptions so
        // turning off the parent does not silence the child.
        if path.starts_with(&self.profile)
            || path
                .ancestors()
                .any(|p| self.roots.get(p).is_some_and(|id| id == scope))
        {
            return Ok(());
        }
        if path.to_str().is_none() || !path.is_dir() {
            return Err(notify::Error::path_not_found());
        }
        self.watcher.watch(path, RecursiveMode::Recursive)?;
        self.roots.insert(path.into(), scope.to_owned());
        self.restarted = true;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn take_restart(&mut self) -> bool {
        std::mem::take(&mut self.restarted)
    }

    pub(super) fn remove(&mut self, path: &Path) {
        #[cfg(target_os = "macos")]
        {
            if self.roots.remove(path).is_none() {
                return;
            }
            self.restarted = true;
        }
        let _ = self.watcher.unwatch(path);
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn only_changes_to_index_roots_restart_the_mac_event_stream()
-> Result<(), Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    let content = tempfile::tempdir()?;
    let root = content.path();
    let child = root.join("child");
    std::fs::create_dir_all(child.join("reports"))?;
    let mut events = IndexWatcher::start(state.path(), Arc::default())?;
    events.add(root, "parent")?;
    assert!(events.take_restart());
    events.add(&child, "parent")?;
    events.add(&child.join("reports"), "parent")?;
    events.remove(&child.join("reports"));
    events.remove(&child);
    assert!(!events.take_restart());
    events.add(&child, "child")?;
    events.remove(root);
    assert!(events.take_restart());
    events.add(&child.join("reports"), "child")?;
    assert!(!events.take_restart());
    assert_eq!(events.roots.keys().collect::<Vec<_>>(), [&child]);
    events.remove(&child);
    assert!(events.roots.is_empty());
    Ok(())
}
