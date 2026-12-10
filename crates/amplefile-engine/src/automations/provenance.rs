//! Record the identities of files actually placed by a step's request lineage.
//! Renaming a produced file preserves its identity. An unrelated file that
//! later takes its old name can still trigger a run.
use super::{Automations, Inner, State, Watch};
use crate::{Engine, Uuid, lock};
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    sync::{Arc, Weak},
};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(crate) struct FileId(pub u64, pub u64);
pub(crate) struct Observer(pub(super) Weak<Inner>);

struct Attribution(HashMap<String, Arc<()>>);

impl Attribution {
    fn capture(state: &State) -> Self {
        Self(
            state
                .watch
                .iter()
                .filter(|(_, watch)| watch.working)
                .map(|(id, watch)| (id.clone(), watch.observation_revision.clone()))
                .collect(),
        )
    }

    fn watches(self, state: &mut State) -> impl Iterator<Item = &mut Watch> {
        state.watch.iter_mut().filter_map(move |(id, watch)| {
            self.0
                .get(id)
                .is_some_and(|revision| Arc::ptr_eq(revision, &watch.observation_revision))
                .then_some(watch)
        })
    }

    fn record_placement(self, state: &mut State, ids: Option<HashSet<FileId>>, moved: bool) {
        for watch in self.watches(state) {
            if moved && let Some(ids) = &ids {
                watch.vacate(ids);
            }
            watch.suppress(ids.as_ref());
        }
    }
}

/// File identities sampled before a lineage-authorized deletion.
pub struct RemovedFiles {
    attribution: Attribution,
    identities: HashSet<FileId>,
}

fn files(paths: &[PathBuf]) -> Option<HashSet<FileId>> {
    let mut ids = HashSet::new();
    let mut pending = paths.to_vec();
    let mut visited = 0;
    while let Some(p) = pending.pop() {
        if p.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some(".amplefile" | ".pi" | ".work-fold")
            )
        }) {
            continue;
        }
        visited += 1;
        if visited > 50_000 || pending.len() > 50_000 {
            return None;
        }
        let Ok(info) = fs::symlink_metadata(&p) else {
            continue;
        };
        if info.is_file() {
            ids.insert(FileId(info.dev(), info.ino()));
        } else if info.is_dir()
            && let Ok(entries) = fs::read_dir(&p)
        {
            for item in entries.flatten() {
                pending.push(item.path());
                if pending.len() > 50_000 {
                    return None;
                }
            }
        }
    }
    Some(ids)
}
impl Watch {
    fn suppress(&mut self, ids: Option<&HashSet<FileId>>) {
        if let Some(ids) = ids
            && ids.len().saturating_add(self.suppressed.len()) <= 50_000
        {
            self.suppressed.extend(ids);
        } else {
            self.followup = true;
            self.suppressed.clear();
        }
    }

    fn vacate(&mut self, identities: &HashSet<FileId>) {
        for id in identities {
            if self.vacated.len() >= 50_000 {
                break;
            }
            self.vacated.insert(*id);
        }
    }
}

impl Automations {
    pub(super) fn placed_direct(st: &mut State, root: &Path, paths: &[String]) {
        let ids = files(&paths.iter().map(|p| root.join(p)).collect::<Vec<_>>());
        for watch in st.watch.values_mut() {
            watch.suppress(ids.as_ref());
        }
    }
    fn attribution(&self, folder: Option<&str>, task: Option<Uuid>) -> Option<Attribution> {
        let state = lock(&self.inner.state);
        if state.active.is_empty() || state.watch.is_empty() {
            return None;
        }
        let graph = lock(&self.inner.engine.inner.graph);
        state
            .active
            .values()
            .filter_map(|a| a.turn)
            .any(|origin| graph.in_lineage(origin, folder, task))
            .then(|| Attribution::capture(&state))
    }

    /// Immediately after the host places files. Paths are absolute.
    pub fn note_placed_files(&self, folder: Option<&str>, task: Option<Uuid>, paths: &[PathBuf]) {
        self.note_placement(folder, task, paths, false);
    }

    /// A same-disk move also vacates the earlier name for each moved identity.
    pub fn note_moved_files(&self, folder: &str, task: Option<Uuid>, paths: &[PathBuf]) {
        self.note_placement(Some(folder), task, paths, true);
    }

    fn note_placement(
        &self,
        folder: Option<&str>,
        task: Option<Uuid>,
        paths: &[PathBuf],
        moved: bool,
    ) {
        let Some(attribution) = self.attribution(folder, task) else {
            return;
        };
        let ids = files(paths);
        attribution.record_placement(&mut lock(&self.inner.state), ids, moved);
    }

    pub fn capture_removal(
        &self,
        folder: &amplefile_core::ConnectedFolder,
        task: Option<Uuid>,
        path: &Path,
    ) -> Option<RemovedFiles> {
        let attribution = self.attribution(Some(&folder.id), task)?;
        if !path
            .components()
            .all(|segment| matches!(segment, Component::Normal(_)))
        {
            return None;
        }
        let path = folder.root.join(path);
        let parent = path.parent()?;
        if parent.canonicalize().ok().as_deref() != Some(parent) {
            return None;
        }
        Some(RemovedFiles {
            attribution,
            identities: files(&[path])?,
        })
    }

    pub fn note_removed_files(&self, removed: RemovedFiles) {
        let mut state = lock(&self.inner.state);
        for watch in removed.attribution.watches(&mut state) {
            watch.vacate(&removed.identities);
        }
    }
    pub(super) fn attach_observer(&self) {
        *lock(&self.inner.engine.inner.automation_observer) =
            Some(Observer(std::sync::Arc::downgrade(&self.inner)));
    }
}
impl Engine {
    pub(crate) fn note_tool_placement(&self, task: Uuid, cwd: &Path, paths: Vec<PathBuf>) {
        let target = lock(&self.inner.automation_observer)
            .as_ref()
            .and_then(|w| w.0.upgrade());
        if let Some(inner) = target {
            let paths = paths.into_iter().map(|p| cwd.join(p)).collect::<Vec<_>>();
            Automations { inner }.note_placed_files(None, Some(task), &paths);
        }
    }
}
#[derive(Default)]
pub(crate) struct ToolFiles(HashMap<String, Vec<PathBuf>>);
impl ToolFiles {
    pub fn add(&mut self, id: &str, paths: impl Iterator<Item = impl AsRef<str>>) {
        if id.is_empty() || id.len() > 1024 || self.0.len() >= 128 {
            return;
        }
        let paths = paths
            .filter_map(|s| {
                let s = s.as_ref();
                (!s.is_empty() && s.len() <= 4096).then(|| PathBuf::from(s))
            })
            .take(1024)
            .collect::<Vec<_>>();
        if !paths.is_empty() {
            self.0.insert(id.into(), paths);
        }
    }
    pub fn settle(&mut self, id: &str) -> Option<Vec<PathBuf>> {
        self.0.remove(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automations::{field, now, watch_contract::wait_for_run};
    use amplefile_core::{Registry, save_checkpoint};
    use serde_json::{Value, json};
    use std::io;

    #[test]
    fn admitting_another_run_does_not_forget_a_placement() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let profile = temp.path().join("profile");
        let connect = |name: &str| {
            let path = temp.path().join(name);
            fs::create_dir(&path)?;
            Registry::connect(&profile, &path)
        };
        let watched = connect("watched")?;
        let blocked = connect("blocked")?;
        let unrelated = connect("unrelated")?;
        let target = connect("target")?;
        fs::write(watched.root.join("input.txt"), b"first hop")?;
        fs::write(unrelated.root.join("input.txt"), b"other hop")?;
        let engine = Engine::open_with_programs(&profile, HashMap::new())?;
        let service = Automations::open(&profile, engine.clone())?;
        let enable = |id: &str, from: &str, to: &str, path: &str, trigger: Value| {
            let doc = json!({
                "kind":"amplefile.automation","version":6,"id":id,"createdBy":"human",
                "createdAt":"2025-01-01T00:00:00.000Z","title":id,"trigger":trigger,
                "steps":[{"kind":"files","id":"copy","fromConnectedFolder":from,
                    "from":{"kind":"paths","paths":[path]},"toConnectedFolder":to,"to":"Inbox"}]
            });
            let pinned = Automations::declaration(doc.clone())?;
            service.enable(Uuid::new_v4(), "cli", doc, field(&pinned, "digest")?)
        };
        let watch_id = "automation-observe-placement";
        let watch = enable(
            watch_id,
            &watched.id,
            &target.id,
            "arrival.txt",
            json!({
                "kind":"files-changed","connectedFolder":watched.id,
                "watch":{"kind":"tree","path":"","recursive":false,"extensions":[".txt"]},
                "ifMissed":"skip","debounceSeconds":1,"cooldownMinutes":0
            }),
        )?;
        let first = "automation-first-placement";
        let second = "automation-unrelated-placement";
        enable(
            first,
            &watched.id,
            &blocked.id,
            "input.txt",
            json!({"kind":"manual"}),
        )?;
        enable(
            second,
            &unrelated.id,
            &target.id,
            "input.txt",
            json!({"kind":"manual"}),
        )?;
        save_checkpoint(&profile, &blocked, None)?;
        let folder_state = fs::read_dir(profile.join("state/connected-folders"))?
            .filter_map(Result::ok)
            .find(|item| item.file_name().to_string_lossy().starts_with("blocked-"))
            .expect("the blocked destination has History");
        let history = fs::File::open(folder_state.path().join("history"))?;
        history.lock()?;
        let first_run = service.run(Uuid::new_v4(), "cli", first)?;
        let placed = watched.root.join("placed.txt");
        fs::write(&placed, b"attributed to the first run")?;
        // Pause the placement between lineage attribution and the filesystem
        // sample. An unrelated admission must preserve the watch's baseline.
        let attribution = Attribution::capture(&lock(&service.inner.state));
        let other_run = service.run(Uuid::new_v4(), "cli", second)?;
        assert_eq!(other_run["outcome"], "accepted");
        attribution.record_placement(&mut lock(&service.inner.state), files(&[placed]), false);
        history.unlock()?;
        wait_for_run(&service, field(&first_run, "runId")?)?;
        wait_for_run(&service, field(&other_run, "runId")?)?;

        fs::write(watched.root.join("arrival.txt"), b"outside both runs")?;
        let ms = now();
        service.tick_one(&watch, ms)?;
        service.tick_one(&watch, ms + 1000)?;
        let receipts = service.receipts(Some(watch_id))?;
        let run = receipts
            .iter()
            .find(|row| row["outcome"] == "accepted" && row["scope"] == "run")
            .expect("the external arrival starts a follow-up");
        assert_eq!(run["cause"]["changedPaths"], json!(["arrival.txt"]));
        wait_for_run(&service, field(run, "runId")?)?;
        assert_eq!(
            fs::read(target.root.join("Inbox/arrival.txt"))?,
            b"outside both runs"
        );
        service.shutdown();
        engine.shutdown();
        Ok(())
    }
}
