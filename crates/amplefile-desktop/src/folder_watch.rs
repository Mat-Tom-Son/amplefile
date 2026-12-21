//! One OS subscription per displayed directory. Tabs sharing it receive
//! independent, coalesced batches; dormant tabs catch up on reactivation.
use super::*;
use amplefile_core::{entry_visible, list_folder, read_folder_entry};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind};
use std::{
    io, mem,
    sync::{Arc, Mutex, OnceLock, mpsc},
    time::Duration,
};

#[derive(Default)]
struct Changes {
    all: bool,
    directory_changed: bool,
    membership_changed: bool,
    paths: BTreeSet<PathBuf>,
    renames: Vec<(PathBuf, PathBuf)>,
}
type Pending = Arc<Mutex<Changes>>;
enum WatchedNames {
    FolderEntries { show_hidden: bool },
    ChatTranscripts,
    Role,
    Registrations,
}

impl WatchedNames {
    fn includes(&self, folder: &Path, name: &std::ffi::OsStr) -> bool {
        match self {
            Self::FolderEntries { show_hidden } => entry_visible(folder, name, *show_hidden),
            Self::Role => name == "role.json",
            Self::Registrations => name == amplefile_core::Registry::FILE_NAME,
            Self::ChatTranscripts => name
                .to_str()
                .and_then(|n| n.strip_suffix(".jsonl"))
                .is_some_and(amplefile_core::valid_chat_id),
        }
    }
}

struct Subscriber {
    names: WatchedNames,
    changes: Pending,
    wake: async_channel::Sender<()>,
}
type Registry = HashMap<PathBuf, HashMap<Uuid, Subscriber>>;
type Subscribers = Arc<Mutex<Registry>>;

fn subscriptions(registry: &Mutex<Registry>) -> std::sync::MutexGuard<'_, Registry> {
    registry.lock().unwrap_or_else(|poisoned| {
        let registry_guard = poisoned.into_inner();
        registry.clear_poison();
        registry_guard
    })
}
enum ChangeWatch {
    Add {
        folder: PathBuf,
        id: Uuid,
        subscriber: Subscriber,
        connected: mpsc::Sender<io::Result<()>>,
    },
    Remove(PathBuf, Uuid),
}
struct Hub {
    commands: mpsc::Sender<ChangeWatch>,
}
// The macOS notify backend stops and recreates its shared FSEvents stream
// whenever the set of paths changes. Existing clients can lose a pending
// event in that gap, including a Worker's last write before a tab switch.
#[cfg(target_os = "macos")]
fn rescan_after_restart(subs: &Subscribers) {
    for target in subscriptions(subs)
        .values()
        .flat_map(|clients| clients.values())
    {
        if let Ok(mut changes) = target.changes.lock() {
            changes.all = true;
        }
        let _ = target.wake.try_send(());
    }
}
fn run_watcher(
    mut watcher: RecommendedWatcher,
    subs: Subscribers,
    rx: mpsc::Receiver<ChangeWatch>,
) {
    for message in rx {
        match message {
            ChangeWatch::Add {
                folder,
                id,
                subscriber,
                connected,
            } => {
                let first = !subscriptions(&subs).contains_key(&folder);
                // On macOS notify stops the shared stream *before* checking
                // the path. A Connected Folder may have no conversations yet.
                // Restarting for that missing directory wakes the sidebar,
                // which retries the same subscription and rescans every tab.
                #[cfg(target_os = "macos")]
                if first && let Err(error) = std::fs::metadata(&folder) {
                    let _ = connected.send(Err(error));
                    continue;
                }
                // The OS backend may run its event callback while watch() waits.
                let result = if first {
                    let result = watcher
                        .watch(&folder, RecursiveMode::NonRecursive)
                        .map_err(io::Error::other);
                    #[cfg(target_os = "macos")]
                    rescan_after_restart(&subs);
                    result
                } else {
                    Ok(())
                };
                if result.is_ok() {
                    subscriptions(&subs)
                        .entry(folder)
                        .or_default()
                        .insert(id, subscriber);
                }
                let _ = connected.send(result);
            }
            ChangeWatch::Remove(folder, id) => {
                let empty = {
                    let mut subs = subscriptions(&subs);
                    let Some(clients) = subs.get_mut(&folder) else {
                        continue;
                    };
                    clients.remove(&id);
                    let empty = clients.is_empty();
                    if empty {
                        subs.remove(&folder);
                    }
                    empty
                };
                if empty {
                    let _ = watcher.unwatch(&folder);
                    #[cfg(target_os = "macos")]
                    rescan_after_restart(&subs);
                }
            }
        }
    }
}
fn service() -> io::Result<&'static Hub> {
    static HUB: OnceLock<Result<Hub, String>> = OnceLock::new();
    HUB.get_or_init(|| {
        let subscribers = Subscribers::default();
        let dispatch = subscribers.clone();
        let watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            let subscriptions = subscriptions(&dispatch);
            let event = result.as_ref().ok();
            if event.is_some_and(|e| {
                matches!(
                    e.kind,
                    EventKind::Access(_) | EventKind::Modify(ModifyKind::Metadata(_))
                )
            }) {
                return;
            }
            for (folder, clients) in subscriptions.iter() {
                for target in clients.values() {
                    let Ok(mut pending) = target.changes.lock() else {
                        // Let the subscriber discard the partial batch and rescan.
                        let _ = target.wake.try_send(());
                        continue;
                    };
                    if event.is_some_and(|event| {
                        matches!(
                            event.kind,
                            EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
                        ) && event.paths.iter().any(|p| p == folder)
                    }) {
                        pending.directory_changed = true;
                    }
                    if event.is_none_or(|e| {
                        e.need_rescan() || e.paths.is_empty() || e.paths.iter().any(|p| p == folder)
                    }) {
                        pending.all = true;
                    }
                    if !pending.all
                        && let Some(e) = event
                    {
                        if matches!(
                            e.kind,
                            EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::Both))
                        ) && let [from, to] = e.paths.as_slice()
                            && [from, to].iter().all(|p| {
                                p.parent() == Some(folder)
                                    && p.file_name()
                                        .is_some_and(|n| target.names.includes(folder, n))
                            })
                        {
                            if pending.renames.len() < 512 {
                                pending.renames.push((from.clone(), to.clone()));
                            } else {
                                pending.all = true;
                            }
                        }
                        for p in &e.paths {
                            if p.parent() == Some(folder)
                                && p.file_name()
                                    .is_some_and(|name| target.names.includes(folder, name))
                            {
                                pending.membership_changed |= matches!(
                                    e.kind,
                                    EventKind::Create(_)
                                        | EventKind::Remove(_)
                                        | EventKind::Modify(ModifyKind::Name(_))
                                        | EventKind::Any
                                        | EventKind::Other
                                );
                                pending.paths.insert(p.clone());
                                if pending.paths.len() > 512 {
                                    pending.paths.clear();
                                    pending.all = true;
                                    break;
                                }
                            }
                        }
                    }
                    if pending.all || !pending.paths.is_empty() {
                        let _ = target.wake.try_send(());
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
        let (commands, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("AmpleFile folder watches".into())
            .spawn(move || run_watcher(watcher, subscribers, rx))
            .map_err(|e| e.to_string())?;
        Ok(Hub { commands })
    })
    .as_ref()
    .map_err(|message| io::Error::other(message.clone()))
}
pub(crate) struct Subscription {
    hub: &'static Hub,
    folder: PathBuf,
    id: Uuid,
    changes: Pending,
    wake: async_channel::Receiver<()>,
}
impl Subscription {
    fn take_changes(&self) -> Changes {
        match self.changes.lock() {
            Ok(mut changes) => mem::take(&mut *changes),
            Err(poisoned) => {
                eprintln!(
                    "Rescanning {} after a folder watch failure",
                    self.folder.display()
                );
                // A callback may have recorded only part of a batch.
                let mut changes = poisoned.into_inner();
                *changes = Changes::default();
                self.changes.clear_poison();
                Changes {
                    all: true,
                    directory_changed: true,
                    ..Changes::default()
                }
            }
        }
    }

    pub async fn changed_children(
        &self,
    ) -> Result<Option<BTreeSet<PathBuf>>, async_channel::RecvError> {
        self.wake.recv().await?;
        let updates = self.take_changes();
        Ok((!updates.all && !updates.directory_changed).then_some(updates.paths))
    }

    pub(crate) fn open(folder: PathBuf, hidden: bool) -> io::Result<Self> {
        Self::subscribe(
            folder,
            WatchedNames::FolderEntries {
                show_hidden: hidden,
            },
        )
    }

    fn open_listing(folder: &Path, hidden: bool) -> io::Result<Self> {
        // Folder snapshots and single-entry reads use the canonical parent.
        // Watch it too, so update and rename keys identify the same rows even
        // when the displayed folder was reached through a symlink.
        Self::open(folder.canonicalize()?, hidden)
    }

    pub(crate) fn chat_transcripts(root: &Path) -> io::Result<Self> {
        Self::subscribe(
            root.join(".amplefile/conversations"),
            WatchedNames::ChatTranscripts,
        )
    }

    pub(crate) fn role(root: &Path) -> io::Result<Self> {
        Self::subscribe(root.join(".amplefile"), WatchedNames::Role)
    }

    pub(crate) fn registrations(state: &Path) -> io::Result<Self> {
        Self::subscribe(state.canonicalize()?, WatchedNames::Registrations)
    }

    fn subscribe(folder: PathBuf, names: WatchedNames) -> io::Result<Self> {
        let hub = service()?;
        let (tx, wake) = async_channel::bounded(1);
        let changes = Pending::default();
        let id = Uuid::new_v4();
        let (connected, reply) = mpsc::channel();
        hub.commands
            .send(ChangeWatch::Add {
                folder: folder.clone(),
                id,
                subscriber: Subscriber {
                    names,
                    changes: changes.clone(),
                    wake: tx,
                },
                connected,
            })
            .map_err(|_| io::Error::other("File watcher unavailable"))?;
        reply
            .recv()
            .map_err(|_| io::Error::other("File watcher unavailable"))??;
        Ok(Self {
            hub,
            folder,
            id,
            changes,
            wake,
        })
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self
            .hub
            .commands
            .send(ChangeWatch::Remove(self.folder.clone(), self.id));
    }
}

enum Rows {
    Replace(file_list::Listing),
    Patch(file_list::Updates),
}

fn read_listing_updates(paths: BTreeSet<PathBuf>, hidden: bool) -> io::Result<file_list::Updates> {
    paths
        .into_iter()
        .map(|path| {
            let entry = read_folder_entry(&path, hidden)?;
            let link = entry.as_ref().and_then(file_list::link_kind);
            Ok((path, (entry, link)))
        })
        .collect()
}

pub struct FileWatch {
    path: PathBuf,
    hidden: bool,
    pub ready: async_channel::Receiver<()>,
    _task: gpui::Task<()>,
}
impl FileManager {
    pub fn watch_folder(&mut self, reconcile: bool, w: &Window, cx: &mut Context<Self>) {
        if !self.nav.front_tab
            || self.agent
            || self.nav.special.is_some()
            || amplefile_core::is_reserved_path(&self.nav.path)
        {
            self.nav.watch = None;
            return;
        }
        let path = self.nav.path.clone();
        let hidden = self.browser.hidden;
        if self
            .nav
            .watch
            .as_ref()
            .is_some_and(|watch| watch.path == path && watch.hidden == hidden)
        {
            return;
        }
        let dir = path.clone();
        let (done, ready) = async_channel::bounded(1);
        let setup = cx.background_executor().spawn(async move {
            let subscription = Subscription::open_listing(&dir, hidden);
            done.close();
            subscription
        });
        let task = cx.spawn_in(w, async move |view, w| {
            let subscription = match setup.await {
                Ok(watch) => watch,
                Err(e) => {
                    eprintln!("Could not observe folder {}: {e}", path.display());
                    let _ = view.update(w, |view, _| {
                        if view.nav.path == path && view.browser.hidden == hidden {
                            view.nav.watch = None;
                        }
                    });
                    return;
                }
            };
            let mut first = reconcile;
            loop {
                if !first && subscription.wake.recv().await.is_err() {
                    break;
                }
                w.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let changes = subscription.take_changes();
                if changes.directory_changed {
                    let _ = view.update_in(w, |v, w, cx| {
                        if v.nav.path == path {
                            v.nav.watch = None;
                            v.load(w, cx);
                        }
                    });
                    break;
                }
                let full = first || changes.all;
                first = false;
                if !full && changes.paths.is_empty() {
                    continue;
                }
                let snapshot;
                loop {
                    let state = view.update(w, |v, _| {
                        (
                            v.nav.loading,
                            v.nav.path == path
                                && v.browser.hidden == hidden
                                && v.nav.special.is_none(),
                            v.nav.load_revision,
                            v.browser.sort,
                            v.browser.descending,
                            v.browser.entries.truncated,
                            v.inspector.item_info.measured_folder_sizes(),
                        )
                    });
                    let Ok((loading, current, revision, sort, desc, truncated, folder_sizes)) =
                        state
                    else {
                        return;
                    };
                    if !current {
                        return;
                    }
                    if !loading {
                        snapshot = (revision, sort, desc, truncated, folder_sizes);
                        break;
                    }
                    w.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                }
                let root = path.clone();
                let (revision, sort, descending, truncated, folder_sizes) = snapshot;
                let full = full || truncated && changes.membership_changed;
                // A rapid detach and replacement can generate file events
                // before AppKit publishes the new volume inventory.
                #[cfg(target_os = "macos")]
                let volume = if root.starts_with("/Volumes") {
                    view.update(w, |view, cx| {
                        view.nav
                            .volume
                            .clone()
                            .zip(drives::mounts::Inventory::current(cx))
                    })
                    .ok()
                    .flatten()
                } else {
                    None
                };
                let work = w
                    .background_executor()
                    .spawn(async move {
                        #[cfg(target_os = "macos")]
                        if let Some((binding, mounts)) = volume
                            && mounts.resolve(&binding, &root)
                                != amplefile_platform::MacVolumeMatch::Here
                        {
                            return Ok(None);
                        }
                        let rows = if full {
                            let mut entries = list_folder(&root, hidden)?;
                            sort.apply_with_sizes(&mut entries, descending, &folder_sizes);
                            Rows::Replace(file_list::Listing::folder(entries))
                        } else {
                            Rows::Patch(read_listing_updates(changes.paths, hidden)?)
                        };
                        Ok::<_, io::Error>(Some(rows))
                    })
                    .await;
                if view
                    .update_in(w, |v, w, cx| {
                        if v.nav.path != path
                            || v.browser.hidden != hidden
                            || v.nav.special.is_some()
                        {
                            return;
                        }
                        if v.nav.load_revision != revision
                            || v.browser.sort != sort
                            || v.browser.descending != descending
                            || v.nav.loading
                        {
                            first = true;
                            return;
                        }
                        // Let a complete reload reset selection, messages
                        // and the folder context together on loss or return.
                        if v.nav.unavailable || (full && work.is_err()) {
                            v.load(w, cx);
                            return;
                        }
                        match work {
                            Ok(None) => v.load(w, cx),
                            Ok(Some(rows)) => {
                                if let Rows::Patch(updates) = &rows
                                    && v.browser.entries.needs_refill(
                                        updates,
                                        sort,
                                        descending,
                                        &v.inspector.item_info.measured_folder_sizes(),
                                    )
                                {
                                    first = true;
                                    return;
                                }
                                v.update_watched_rows(rows, changes.renames, cx);
                            }
                            Err(e) => {
                                v.chrome.error = Some(e.to_string());
                                cx.notify();
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.nav.watch = Some(FileWatch {
            path: self.nav.path.clone(),
            hidden,
            ready,
            _task: task,
        });
    }
    fn update_watched_rows(
        &mut self,
        rows: Rows,
        renames: Vec<(PathBuf, PathBuf)>,
        cx: &mut Context<Self>,
    ) {
        self.finish_rectangle(cx);
        let mut cursor = self
            .browser
            .cursor
            .and_then(|i| self.browser.entries.get(i))
            .map(|e| e.path.clone());
        let mut anchor = self
            .browser
            .anchor
            .and_then(|i| self.browser.entries.get(i))
            .map(|e| e.path.clone());
        let updated_selection = match rows {
            Rows::Replace(entries) => {
                self.browser.icons.clear();
                self.browser.entries = entries;
                true
            }
            Rows::Patch(updates) => {
                for path in updates.keys() {
                    self.browser.icons.invalidate(path);
                }
                let selected = updates.keys().any(|p| self.browser.selected.contains(p));
                let sizes = self.inspector.item_info.measured_folder_sizes();
                self.browser.entries.patch(
                    updates,
                    self.browser.sort,
                    self.browser.descending,
                    &sizes,
                );
                selected
            }
        };
        for (from, to) in renames {
            if self.browser.selected.remove(&from) {
                self.browser.selected.insert(to.clone());
            }
            if cursor.as_ref() == Some(&from) {
                cursor = Some(to.clone());
            }
            if anchor.as_ref() == Some(&from) {
                anchor = Some(to);
            }
        }
        self.browser
            .selected
            .retain(|path| self.browser.entries.index(path).is_some());
        self.browser.cursor = cursor.and_then(|path| self.browser.entries.index(&path));
        self.browser.anchor = anchor.and_then(|path| self.browser.entries.index(&path));
        if updated_selection {
            self.refresh_item_info(cx);
        }
        self.chrome
            .tour
            .observe_listing(&self.nav.path, &self.browser.entries);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_watch_observes_atomic_folder_registration() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("state");
        let folder = fixture.path().join("Book Fair");
        std::fs::create_dir(&state)?;
        std::fs::create_dir(&folder)?;
        let watch = Subscription::registrations(&state)?;
        assert!(
            !WatchedNames::Registrations.includes(&state, std::ffi::OsStr::new("settings.json"))
        );
        let registered = amplefile_core::Registry::connect(&state, &folder)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let changes = watch.take_changes();
            if changes.all
                || changes
                    .paths
                    .contains(&watch.folder.join(amplefile_core::Registry::FILE_NAME))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "missing registry update"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let registry = amplefile_core::Registry::load(&state)?;
        assert_eq!(
            registry.root_at(&folder).map(|f| &f.id),
            Some(&registered.id)
        );
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_missing_conversations_directory_does_not_wake_existing_watches() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let requests = root.path().join("requests");
        std::fs::create_dir(&requests)?;
        let missing = root.path().join(".amplefile/conversations");
        let watcher = notify::recommended_watcher(|_| {}).map_err(io::Error::other)?;
        let (commands, rx) = mpsc::channel();
        let (connected, results) = mpsc::channel();
        let (wake, events) = async_channel::bounded(1);
        for folder in [requests, missing] {
            commands
                .send(ChangeWatch::Add {
                    folder,
                    id: Uuid::new_v4(),
                    subscriber: Subscriber {
                        names: WatchedNames::ChatTranscripts,
                        changes: Pending::default(),
                        wake: wake.clone(),
                    },
                    connected: connected.clone(),
                })
                .unwrap();
        }
        drop(commands);
        run_watcher(watcher, Subscribers::default(), rx);
        results.try_recv().unwrap()?;
        assert_eq!(
            results.try_recv().unwrap().unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(events.is_empty());
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn adding_a_new_watch_reconciles_existing_fsevents_subscriptions() -> io::Result<()> {
        let first = tempfile::tempdir()?;
        let second = tempfile::tempdir()?;
        let watching = Subscription::open_listing(first.path(), false)?;
        let _another = Subscription::open_listing(second.path(), false)?;
        assert!(watching.take_changes().all);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_watched_folder_alias_patches_and_removes_the_original_row() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let folder = fixture.path().join("Folder");
        std::fs::create_dir(&folder)?;
        let alias = fixture.path().join("Alias");
        std::os::unix::fs::symlink(&folder, &alias)?;
        let note = alias.join("Parity note.txt");
        std::fs::write(&note, "original")?;
        let mut listing = file_list::Listing::folder(list_folder(&alias, false)?);
        let original_path = listing[0].path.clone();
        let watch = Subscription::open_listing(&alias, false)?;

        let patch = |listing: &mut file_list::Listing| -> io::Result<()> {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                let changes = watch.take_changes();
                // FSEvents can coalesce creation of this new directory with
                // its first edit. Mirror the window's full refresh in that case.
                #[cfg(target_os = "macos")]
                if changes.all {
                    *listing = file_list::Listing::folder(list_folder(&alias, false)?);
                    return Ok(());
                }
                if !changes.paths.is_empty() {
                    assert_eq!(changes.paths, BTreeSet::from([original_path.clone()]));
                    listing.patch(
                        read_listing_updates(changes.paths, false)?,
                        Sort::Size,
                        true,
                        &HashMap::new(),
                    );
                    return Ok(());
                }
                assert!(std::time::Instant::now() < deadline, "missing file update");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        std::fs::write(&note, "updated file content")?;
        patch(&mut listing)?;
        assert_eq!(listing.len(), 1);
        assert_eq!(listing[0].path, original_path);
        assert_eq!(listing[0].size_bytes, Some(20));

        std::fs::remove_file(&note)?;
        patch(&mut listing)?;
        assert!(listing.is_empty());
        Ok(())
    }

    #[test]
    fn the_watch_worker_processes_add_and_remove_after_registry_poison() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let folder = fixture.path().to_owned();
        let registry = Subscribers::default();
        let poison = || {
            assert!(
                std::thread::scope(|scope| scope
                    .spawn(|| {
                        let _registry = registry.lock().unwrap();
                        panic!("interrupt the watch registry holder");
                    })
                    .join())
                .is_err()
            );
        };
        let watcher = notify::recommended_watcher(|_| {}).map_err(io::Error::other)?;
        let (commands, rx) = mpsc::channel();
        let (connected, result) = mpsc::channel();
        let (wake, _) = async_channel::bounded(1);
        let id = Uuid::new_v4();
        let subscriber = Subscriber {
            names: WatchedNames::Role,
            changes: Pending::default(),
            wake,
        };

        poison();
        std::thread::scope(|scope| {
            let worker_registry = registry.clone();
            let worker = scope.spawn(move || run_watcher(watcher, worker_registry, rx));
            commands
                .send(ChangeWatch::Add {
                    folder: folder.clone(),
                    id,
                    subscriber,
                    connected,
                })
                .unwrap();
            let outcome = result.recv_timeout(Duration::from_secs(5));
            if matches!(outcome, Ok(Ok(()))) {
                assert!(registry.lock().unwrap()[&folder].contains_key(&id));
                poison();
                commands.send(ChangeWatch::Remove(folder, id)).unwrap();
            }
            drop(commands);
            worker.join().unwrap();
            outcome.map_err(io::Error::other)?
        })?;
        assert!(registry.lock().unwrap().is_empty());
        Ok(())
    }
}
