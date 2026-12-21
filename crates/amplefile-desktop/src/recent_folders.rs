//! Open Recent records only Connected Folder identities, in the current profile.
//! Both menus resolve names and locations against the live sidebar registry.
use super::*;
use std::sync::{Arc, Mutex};

pub(super) const LIMIT: usize = 10;

enum RecentChange {
    Visit(String),
    Clear(async_channel::Sender<std::io::Result<()>>),
}

struct RecentFolders {
    saved: Snapshot,
    changes: async_channel::Sender<RecentChange>,
}

impl gpui::Global for RecentFolders {}

pub(super) fn install(state: &Path, cx: &mut App) {
    let released = amplefile_core::identity::RELEASED_LINUX;
    let path = state.join(if released {
        "recent-connected-folders.json"
    } else {
        "native-window/recent-connected-folders.json"
    });
    let (changes, queue) = async_channel::unbounded();
    let saved = Arc::new(Mutex::new(Vec::new()));
    let snapshot = saved.clone();
    let (finished, done) = async_channel::bounded(1);
    cx.background_executor()
        .spawn(async move {
            let mut ids = read_recent(&path, released);
            publish_recent(&snapshot, &ids);
            while let Ok(change) = queue.recv().await {
                let next = match &change {
                    RecentChange::Visit(id) if ids.first() == Some(id) => continue,
                    RecentChange::Visit(id) => std::iter::once(id.clone())
                        .chain(ids.iter().filter(|saved| *saved != id).cloned())
                        .take(LIMIT)
                        .collect(),
                    RecentChange::Clear(_) => Vec::new(),
                };
                let result = if released {
                    preferences::write(
                        &path,
                        &serde_json::json!({
                            "version": 1, "connectedFolderIds": next,
                        }),
                    )
                } else {
                    preferences::write(&path, &next)
                };
                if result.is_ok() {
                    ids = next;
                    publish_recent(&snapshot, &ids);
                }
                match change {
                    RecentChange::Clear(answer) => {
                        let _ = answer.try_send(result);
                    }
                    RecentChange::Visit(_) => {
                        if let Err(error) = result {
                            eprintln!("Could not save Open Recent: {error}");
                        }
                    }
                }
            }
            let _ = finished.try_send(());
        })
        .detach();
    cx.set_global(RecentFolders {
        saved: Snapshot(saved),
        changes: changes.clone(),
    });
    cx.on_app_quit(move |_| {
        changes.close();
        let done = done.clone();
        async move {
            let _ = done.recv().await;
        }
    })
    .detach();
}

impl RecentFolders {
    fn send(&self, change: RecentChange) -> bool {
        self.changes.try_send(change).is_ok()
    }
}

#[derive(Clone)]
pub(super) struct Snapshot(Arc<Mutex<Vec<String>>>);

pub(super) fn snapshot(cx: &App) -> Snapshot {
    cx.global::<RecentFolders>().saved.clone()
}

impl Snapshot {
    pub(super) fn entries(&self, folders: &[ConnectedFolder]) -> Vec<(String, String)> {
        let ids = self
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        recent_entries(&ids, folders)
    }
}

pub(super) fn clear(owner: gpui::WeakEntity<FileManager>, cx: &mut App) {
    let (answer, result) = async_channel::bounded(1);
    if !cx
        .global::<RecentFolders>()
        .send(RecentChange::Clear(answer))
    {
        return;
    }
    cx.spawn(async move |cx| {
        if let Ok(Err(error)) = result.recv().await {
            let _ = owner.update(cx, |view, cx| {
                view.chrome.error = Some(error.to_string());
                cx.notify();
            });
        }
    })
    .detach();
}

fn read_recent(path: &Path, released: bool) -> Vec<String> {
    if !released {
        let ids: Vec<String> = preferences::read(path).ok().flatten().unwrap_or_default();
        return valid_ids(ids.iter().map(String::as_str));
    }
    let Some(record) = preferences::read::<serde_json::Value>(path).ok().flatten() else {
        return Vec::new();
    };
    valid_ids(
        record["connectedFolderIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str),
    )
}

fn valid_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    ids.filter(|id| !id.is_empty() && id.len() <= 512 && !id.contains(['\0', '\n', '\r']))
        .filter(|id| seen.insert(*id))
        .take(LIMIT)
        .map(str::to_owned)
        .collect()
}

fn publish_recent(snapshot: &Mutex<Vec<String>>, ids: &[String]) {
    *snapshot.lock().unwrap_or_else(|error| error.into_inner()) = ids.to_vec();
}

pub(super) fn record(folder: &ConnectedFolder, cx: &App) {
    cx.global::<RecentFolders>()
        .send(RecentChange::Visit(folder.id.clone()));
}

fn recent_entries(ids: &[String], registry: &[ConnectedFolder]) -> Vec<(String, String)> {
    let folders: Vec<_> = ids
        .iter()
        .filter_map(|id| registry.iter().find(|f| &f.id == id))
        .collect();
    let home = env::var_os("HOME").map(PathBuf::from);
    folders
        .iter()
        .map(|folder| {
            let mut label = folder.name.clone();
            if folders.iter().filter(|f| f.name == folder.name).count() > 1 {
                let path = home
                    .as_ref()
                    .and_then(|home| folder.root.strip_prefix(home).ok())
                    .map_or_else(|| folder.root.clone(), |path| Path::new("~").join(path));
                label.push_str(&format!(" ({})", path.display()));
            }
            (label, folder.id.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_order_excludes_repeats_invalid_ids_and_old_entries() {
        let ids = [
            "b", "", "a", "b", "a\nb", "c", "d", "e", "f", "g", "h", "i", "j", "k",
        ];
        assert_eq!(
            valid_ids(ids.into_iter()),
            ["b", "a", "c", "d", "e", "f", "g", "h", "i", "j"]
        );
    }

    #[test]
    fn menu_resolves_the_current_registry_and_distinguishes_matching_names() {
        let folders: Vec<ConnectedFolder> = ["north", "south"]
            .into_iter()
            .map(|id| {
                serde_json::from_value(serde_json::json!({
                "id":id,"name":"Projects","connectedFolderRoot": format!("/Volumes/{id}/Projects"),
                "createdAt":"2026-01-01","updatedAt":"2026-01-01",
                "location":{"kind":"local","storage":"linked"}
            })).unwrap()
            })
            .collect();
        let snapshot = Snapshot(Arc::new(Mutex::new(vec![
            "south".into(),
            "gone".into(),
            "north".into(),
        ])));
        let entries = snapshot.entries(&folders);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].1, "south");
        assert!(entries[0].0.contains("south/Projects"));
        assert!(entries[1].0.contains("north/Projects"));
        assert_eq!(
            snapshot.entries(&folders[0..1]),
            [("Projects".to_string(), "north".to_string())]
        );
        publish_recent(&snapshot.0, &[]);
        assert!(snapshot.entries(&folders).is_empty());
    }
}
