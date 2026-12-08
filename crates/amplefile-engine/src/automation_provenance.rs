//! Record the identities of files actually placed by a step's request lineage.
//! Renaming a produced file preserves its identity. An unrelated file that
//! later takes its old name can still trigger a run.
use super::{Automations, Inner, State};
use crate::{Engine, Uuid, lock};
use std::{
    collections::{HashMap, HashSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    sync::Weak,
};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(crate) struct FileId(pub u64, pub u64);
pub(crate) struct Observer(pub(super) Weak<Inner>);

/// File identities sampled before a lineage-authorized deletion.
pub struct RemovedFiles {
    epoch: u64,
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
impl Automations {
    pub(super) fn placed(st: &mut State, ids: Option<HashSet<FileId>>) {
        for w in st.watch.values_mut() {
            if let Some(ids) = &ids
                && ids.len().saturating_add(w.suppressed.len()) <= 50_000
            {
                w.suppressed.extend(ids);
            } else {
                w.followup = true;
                w.suppressed.clear();
            }
        }
    }
    pub(super) fn placed_direct(st: &mut State, root: &Path, paths: &[String]) {
        Self::placed(
            st,
            files(&paths.iter().map(|p| root.join(p)).collect::<Vec<_>>()),
        );
    }
    fn attribution_epoch(&self, folder: Option<&str>, task: Option<Uuid>) -> Option<u64> {
        let state = lock(&self.inner.state);
        if state.active.is_empty() {
            return None;
        }
        let graph = lock(&self.inner.engine.inner.graph);
        state
            .active
            .values()
            .filter_map(|a| a.turn)
            .any(|origin| graph.in_lineage(origin, folder, task))
            .then_some(state.watch_epoch)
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
        let Some(epoch) = self.attribution_epoch(folder, task) else {
            return;
        };
        let ids = files(paths);
        let mut state = lock(&self.inner.state);
        if state.watch_epoch != epoch {
            return;
        }
        if moved && let Some(ids) = &ids {
            Self::vacated(&mut state, ids);
        }
        Self::placed(&mut state, ids);
    }

    pub fn capture_removal(
        &self,
        folder: &amplefile_core::ConnectedFolder,
        task: Option<Uuid>,
        path: &Path,
    ) -> Option<RemovedFiles> {
        let epoch = self.attribution_epoch(Some(&folder.id), task)?;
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
            epoch,
            identities: files(&[path])?,
        })
    }

    pub fn note_removed_files(&self, removed: RemovedFiles) {
        let mut state = lock(&self.inner.state);
        if state.watch_epoch == removed.epoch {
            Self::vacated(&mut state, &removed.identities);
        }
    }

    fn vacated(state: &mut State, identities: &HashSet<FileId>) {
        for watch in state.watch.values_mut().filter(|watch| watch.working) {
            for id in identities {
                if watch.vacated.len() >= 50_000 {
                    break;
                }
                watch.vacated.insert(*id);
            }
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
