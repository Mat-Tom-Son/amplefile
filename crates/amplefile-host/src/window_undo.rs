//! Ephemeral file-window inverses. The window holds opaque, one-use tokens;
//! ownership, History points and the observed filesystem entries stay here.
use crate::{Server, Surface, WindowAction};
use amplefile_core::{self as core, CheckpointGuard, ConnectedFolder, Registry};
use amplefile_platform::Entry;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn changed(s: &str) -> io::Error {
    io::Error::other(s)
}
fn text<'a>(v: &'a Value, k: &str) -> crate::HostResult<&'a str> {
    v[k].as_str()
        .ok_or_else(|| changed("The file operation did not report its recovery details."))
        .map_err(Into::into)
}
fn items<'a>(v: &'a Value, k: &str) -> impl DoubleEndedIterator<Item = &'a Value> {
    v[k].as_array().into_iter().flatten()
}
#[derive(Clone)]
struct Place {
    path: PathBuf,
    parent: (u64, u64),
    owner: Option<String>,
}
impl Place {
    fn new(s: &Server, r: &Registry, path: &Path) -> crate::HostResult<Self> {
        let parent = path
            .parent()
            .ok_or_else(|| changed("Missing parent."))?
            .canonicalize()?;
        let m = fs::metadata(&parent)?;
        let path = parent.join(path.file_name().ok_or_else(|| changed("Missing name."))?);
        let owner = s.window_scope(r, &path, true)?.map(|f| f.id.clone());
        Ok(Self {
            path,
            parent: (m.dev(), m.ino()),
            owner,
        })
    }
    fn check(&self, s: &Server, r: &Registry) -> crate::HostResult<()> {
        let now = Self::new(s, r, &self.path)?;
        if now.parent != self.parent || now.owner != self.owner || now.path != self.path {
            return Err(changed(
                "The original folder or its Connected Folder registration changed.",
            )
            .into());
        }
        Ok(())
    }

    fn open_parent(
        &self,
        s: &Server,
        r: &Registry,
    ) -> crate::HostResult<(std::os::fd::OwnedFd, &std::ffi::OsStr)> {
        use rustix::fs::{Mode, OFlags, fstat, open};
        self.check(s, r)?;
        let path = self
            .path
            .parent()
            .ok_or_else(|| changed("Missing parent."))?;
        let name = self
            .path
            .file_name()
            .ok_or_else(|| changed("Missing name."))?;
        let parent = open(
            path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let actual = fstat(&parent)?;
        if (actual.st_dev as u64, actual.st_ino as u64) != self.parent {
            return Err(changed("The original folder changed.").into());
        }
        Ok((parent, name))
    }
}
#[derive(Clone)]
struct MoveTarget {
    path: PathBuf,
    owner: Option<String>,
    // Nearest existing parent first. Stop at a Connected Folder, home or mount.
    anchors: Vec<(PathBuf, (u64, u64))>,
}
impl MoveTarget {
    fn new(s: &Server, r: &Registry, path: &Path) -> crate::HostResult<Self> {
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            || core::is_reserved_path(path)
        {
            return Err(changed("Choose an ordinary original location.").into());
        }
        let parent = path.parent().ok_or_else(|| changed("Missing parent."))?;
        let owner = r.context(parent).map(|f| f.id.clone());
        let home = std::env::var_os("HOME").and_then(|p| PathBuf::from(p).canonicalize().ok());
        let boundary = owner
            .as_deref()
            .and_then(|o| r.select(o).ok().map(|f| f.root.as_path()))
            .or(home.as_deref().filter(|h| parent.starts_with(h)));
        let mut anchors = Vec::new();
        for dir in parent.ancestors().take(17) {
            if boundary.is_some_and(|root| !dir.starts_with(root)) {
                break;
            }
            let m = match fs::symlink_metadata(dir) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            if !m.is_dir() || dir.canonicalize()? != dir {
                return Err(changed("The original folder path contains a link.").into());
            }
            let id = (m.dev(), m.ino());
            if anchors
                .first()
                .is_some_and(|(_, a): &(PathBuf, (u64, u64))| a.0 != id.0)
            {
                break;
            }
            // A filesystem root is not an authority to create missing system directories.
            if boundary.is_none() && dir.parent().is_none() {
                break;
            }
            anchors.push((dir.to_owned(), id));
            if Some(dir) == boundary {
                break;
            }
        }
        if anchors.is_empty() {
            return Err(changed("The original folder is unavailable.").into());
        }
        let target = Self {
            path: path.into(),
            owner,
            anchors,
        };
        let anchor = &target.anchors[0].0;
        let next = path
            .strip_prefix(anchor)
            .ok()
            .and_then(|p| p.components().next())
            .ok_or_else(|| changed("Missing target name."))?;
        target.scope(s, r, &anchor.join(next))?;
        Ok(target)
    }
    fn scope(&self, s: &Server, r: &Registry, path: &Path) -> crate::HostResult<()> {
        if s.window_scope(r, path, true)?.map(|f| &f.id) != self.owner.as_ref() {
            return Err(changed("The original destination changed Connected Folders.").into());
        }
        Ok(())
    }
    fn parents(
        &self,
        s: &Server,
        r: &Registry,
        made: &std::collections::HashMap<PathBuf, (u64, u64)>,
    ) -> crate::HostResult<core::MoveParents> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| changed("Missing File Undo folder."))?;
        for dir in parent.ancestors().take(17) {
            let m = match fs::symlink_metadata(dir) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            let recorded = made
                .get(dir)
                .copied()
                .or_else(|| self.anchors.iter().find(|(d, _)| d == dir).map(|(_, k)| *k));
            let id = (m.dev(), m.ino());
            if !m.is_dir() || dir.canonicalize()? != dir || recorded != Some(id) {
                return Err(
                    changed("A different folder occupies the original destination.").into(),
                );
            }
            return core::recreate_move_parents(dir, id, parent, |p| {
                self.scope(s, r, p).map_err(Into::into)
            })
            .map_err(Into::into);
        }
        Err(changed("The original location has no remaining parent folder.").into())
    }
}
enum Step {
    History(ConnectedFolder, CheckpointGuard),
    Move {
        from: Place,
        to: MoveTarget,
        identity: (u64, u64),
    },
    Remove {
        at: Place,
        stamp: Vec<u8>,
    },
    RemoveEmptyFolder {
        at: Place,
        identity: (u64, u64),
    },
    CreateEmptyFolder(Place),
    PutBack {
        at: Place,
        id: String,
    },
    Recover {
        at: Place,
        id: String,
    },
}
#[derive(Clone)]
struct WithdrawnEntry {
    token: Uuid,
    path: PathBuf,
    evidence: OriginalEvidence,
}
#[derive(Clone)]
enum OriginalEvidence {
    Move((u64, u64)),
    History(Vec<u8>),
}
struct Plan {
    withdrawn_entries: Vec<WithdrawnEntry>,
    label: String,
    incomplete: Option<String>,
    steps: VecDeque<Step>,
}
#[derive(Default)]
pub(super) struct Tokens(VecDeque<(Uuid, Plan)>);
impl Tokens {
    fn save(&mut self, p: Plan) -> Uuid {
        if self.0.len() >= 512 {
            self.0.pop_front();
        }
        let token = Uuid::new_v4();
        self.0.push_back((token, p));
        token
    }
    fn before_history(&self, folder: &ConnectedFolder, g: &CheckpointGuard) -> Vec<WithdrawnEntry> {
        let mut pins = Vec::new();
        for (token, plan) in &self.0 {
            for step in &plan.steps {
                if let Step::History(f, held) = step
                    && f.id == folder.id
                    && f.root == folder.root
                {
                    for (path, stamp) in g.present_roots() {
                        if held.observed(path) == Some(Some(stamp)) {
                            pins.push(WithdrawnEntry {
                                token: *token,
                                path: folder.root.join(path),
                                evidence: OriginalEvidence::History(stamp.to_vec()),
                            });
                        }
                    }
                }
                let Step::Move { from, identity, .. } = step else {
                    continue;
                };
                if from.owner.as_deref() != Some(&folder.id) {
                    continue;
                }
                let Some(Some(stamp)) = folder
                    .relative_path(&from.path)
                    .ok()
                    .and_then(|p| g.observed(p))
                else {
                    continue;
                };
                if Entry::open(&from.path).is_ok_and(|entry| entry.identity() == *identity)
                    && core::entry_tree_stamp(&from.path).ok().as_deref() == Some(stamp)
                {
                    pins.push(WithdrawnEntry {
                        token: *token,
                        path: from.path.clone(),
                        evidence: OriginalEvidence::Move(*identity),
                    });
                }
            }
        }
        pins
    }
    fn rebind(
        &mut self,
        pin: &WithdrawnEntry,
        folder: &ConnectedFolder,
        identity: (u64, u64),
        stamp: &[u8],
    ) {
        let Some((_, plan)) = self.0.iter_mut().find(|(t, _)| *t == pin.token) else {
            return;
        };
        for step in &mut plan.steps {
            match (step, &pin.evidence) {
                (
                    Step::Move {
                        from,
                        identity: original,
                        ..
                    },
                    OriginalEvidence::Move(old),
                ) if from.path == pin.path && original == old => {
                    *original = identity;
                }
                (Step::History(f, guard), OriginalEvidence::History(old))
                    if f.id == folder.id && f.root == folder.root =>
                {
                    if let Ok(p) = f.relative_path(&pin.path) {
                        guard.replace_exact(p, old, stamp);
                    }
                }
                _ => {}
            }
        }
    }
    fn take(&mut self, id: Uuid) -> Option<Plan> {
        let i = self.0.iter().position(|r| r.0 == id)?;
        self.0.remove(i).map(|r| r.1)
    }
}
impl Server {
    fn history_step(&self, r: &Registry, owner: &str, id: &str) -> crate::HostResult<Step> {
        let f = r.select(owner)?;
        Ok(Step::History(
            f.clone(),
            core::checkpoint_guard(&self.root, f, id)?,
        ))
    }
    fn remove_step(&self, r: &Registry, path: &Path) -> crate::HostResult<Step> {
        let at = Place::new(self, r, path)?;
        let stamp = core::entry_tree_stamp(&at.path)?;
        Ok(Step::Remove { at, stamp })
    }
    fn move_step(&self, r: &Registry, current: &Path, previous: &Path) -> crate::HostResult<Step> {
        let from = Place::new(self, r, current)?;
        let to = MoveTarget::new(self, r, previous)?;
        let identity = Entry::open(&from.path)?.identity();
        Ok(Step::Move { from, to, identity })
    }
    fn issue(&self, p: Plan, out: &mut Value) {
        if p.steps.is_empty() {
            return;
        }
        if let Ok(mut tokens) = self.file_undo.lock() {
            let label = p.label.clone();
            out["fileUndo"] = json!({"token":tokens.save(p),"label":label});
        }
    }
    pub(super) fn record_window_change(&self, r: &Registry, a: &WindowAction, out: &mut Value) {
        match self.inverse_for(r, a, out) {
            Ok(Some(p)) => self.issue(p, out),
            Ok(None) => {}
            Err(e) => out["fileUndo"] = json!({"unavailable":e.to_string()}),
        }
    }
    fn inverse_for(
        &self,
        r: &Registry,
        a: &WindowAction,
        v: &Value,
    ) -> crate::HostResult<Option<Plan>> {
        let mut steps = vec![];
        let mut incomplete = None;
        let label = match a {
            WindowAction::RestoreHistory { folder, .. }
            | WindowAction::UndoWorkerChanges { folder, .. } => {
                steps.push(self.history_step(r, folder, text(v, "safetyCheckpointId")?)?);
                if matches!(a, WindowAction::UndoWorkerChanges { .. }) {
                    "Worker Changes".into()
                } else {
                    "Restore from History".into()
                }
            }
            WindowAction::Create { parent, name, .. } => {
                let path = parent.join(name);
                if let Some(cp) = v["safetyCheckpointId"].as_str() {
                    let f = r
                        .context(&path)
                        .ok_or_else(|| changed("The Connected Folder changed."))?;
                    steps.push(self.history_step(r, &f.id, cp)?);
                } else {
                    steps.push(self.remove_step(r, &path)?);
                }
                format!("Create {name}")
            }
            WindowAction::NewFolderWithSelection { .. } => {
                for row in items(v, "moves").rev() {
                    if !items(v, "partlyRemoved").any(|item| item["path"] == row["from"]) {
                        steps.push(self.move_step(
                            r,
                            Path::new(text(row, "to")?),
                            Path::new(text(row, "from")?),
                        )?);
                    }
                }
                let path = Path::new(text(v, "path")?);
                let identity = serde_json::from_value(v["folderIdentity"].clone())?;
                steps.push(Step::RemoveEmptyFolder {
                    at: Place::new(self, r, path)?,
                    identity,
                });
                "New Folder with Selection".into()
            }
            WindowAction::Rename { path, name } => {
                let parent = path
                    .parent()
                    .ok_or_else(|| changed("Missing rename parent."))?;
                if let Some(cp) = v["safetyCheckpointId"].as_str() {
                    let f = r
                        .context(&parent.join(name))
                        .ok_or_else(|| changed("The Connected Folder changed."))?;
                    steps.push(self.history_step(r, &f.id, cp)?);
                } else {
                    steps.push(self.move_step(r, &parent.join(name), path)?);
                }
                format!(
                    "Rename {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                )
            }
            WindowAction::Trash { .. } => {
                let mut recovery_roots = BTreeMap::<_, Vec<_>>::new();
                for row in
                    items(v, "recoveries").filter(|row| row["recovery"]["entryId"].is_string())
                {
                    let key = (
                        text(row, "connectedFolderId")?,
                        text(row, "safetyCheckpointId")?,
                    );
                    recovery_roots
                        .entry(key)
                        .or_default()
                        .push(text(row, "path")?.to_owned());
                }
                let mut checkpoints = BTreeSet::new();
                for row in items(v, "recoveries").rev() {
                    if let Some(id) = row["trashId"].as_str() {
                        steps.push(Step::PutBack {
                            at: Place::new(self, r, Path::new(text(row, "path")?))?,
                            id: id.into(),
                        });
                    } else {
                        let f = r.select(text(row, "connectedFolderId")?)?;
                        if let Some(id) = row["recovery"]["entryId"].as_str() {
                            steps.push(Step::Recover {
                                at: Place::new(self, r, &f.root.join(text(row, "path")?))?,
                                id: id.into(),
                            });
                        } else {
                            let id = text(row, "safetyCheckpointId")?;
                            let key = (f.id.as_str(), id);
                            if checkpoints.insert(key) {
                                let excluded = recovery_roots.remove(&key).unwrap_or_default();
                                let guard = core::checkpoint_guard_except_recovery(
                                    &self.root, f, id, excluded,
                                )?;
                                steps.push(Step::History(f.clone(), guard));
                            }
                        }
                    }
                }
                "Move to Trash".into()
            }
            WindowAction::PutBack { .. } => {
                if v["sourceRetained"] == true {
                    return Err(changed(
                        "The original is still in Trash. The restored copy remains in its folder.",
                    )
                    .into());
                }
                if let Some(row) = v["restorePoint"].as_object() {
                    let row = Value::Object(row.clone());
                    steps.push(self.history_step(
                        r,
                        text(&row, "connectedFolderId")?,
                        text(&row, "checkpointId")?,
                    )?);
                } else {
                    steps.push(self.remove_step(r, Path::new(text(v, "path")?))?);
                }
                "Put Back".into()
            }
            WindowAction::Compress { .. }
            | WindowAction::Extract { .. }
            | WindowAction::Paste { .. }
            | WindowAction::ResolveTransfer { .. } => {
                if v["cancelled"] == true {
                    return Ok(None);
                }
                if let Some(bad) = items(v, "replaced")
                    .find(|row| matches!(row["recovery"].as_str(), Some("trash" | "gone")))
                {
                    return Err(changed(&format!(
                        "The replacement at {} {}.",
                        text(bad, "path")?,
                        if bad["recovery"] == "trash" {
                            "can be put back from Trash"
                        } else {
                            "could not be kept in Trash"
                        }
                    ))
                    .into());
                }
                let incomplete_move = items(v, "partlyRemoved").next().is_some()
                    || items(v, "leftInTarget").next().is_some()
                    || items(v, "notRemoved").next().is_some();
                let completed_move =
                    |m: &Value| !items(v, "partlyRemoved").any(|p| p["path"] == m["from"]);
                let moving = items(v, "moves").any(completed_move);
                if incomplete_move {
                    let note = "Some sources were retained or only partly removed. Their copies remain in the destination.";
                    if !moving {
                        return Err(changed(note).into());
                    }
                    incomplete = Some(note.to_owned());
                }
                let physical_move = moving
                    && (incomplete_move
                        || items(v, "merged").next().is_some()
                        || items(v, "replaced").next().is_some()
                        || items(v, "moves").any(|m| {
                            let place = |k: &str| {
                                m[k].as_str()
                                    .and_then(|p| r.context(Path::new(p)))
                                    .map(|f| &f.id)
                            };
                            place("to").is_none() || place("from") != place("to")
                        }));
                if physical_move {
                    for row in items(v, "moves").filter(|a| completed_move(a)).rev() {
                        steps.push(self.move_step(
                            r,
                            Path::new(text(row, "to")?),
                            Path::new(text(row, "from")?),
                        )?);
                    }
                } else {
                    for point in items(v, "restorePoints").rev() {
                        if items(v, "replaced").any(|p| p["checkpointId"] == point["checkpointId"])
                        {
                            continue;
                        }
                        steps.push(self.history_step(
                            r,
                            text(point, "connectedFolderId")?,
                            text(point, "checkpointId")?,
                        )?);
                    }
                    for path in items(v, "written").filter_map(Value::as_str).map(Path::new) {
                        if r.context(path).is_none() {
                            if moving {
                                return Err(changed(
                                    "The move merged content across folders. Its completed items can be restored individually.",
                                ).into());
                            }
                            steps.push(self.remove_step(r, path)?);
                        }
                    }
                }
                for row in items(v, "replaced").rev() {
                    if let Some(id) = row["entryId"].as_str() {
                        steps.push(Step::Recover {
                            at: Place::new(self, r, Path::new(text(row, "path")?))?,
                            id: id.into(),
                        });
                    } else {
                        steps.push(self.history_step(
                            r,
                            text(row, "connectedFolderId")?,
                            text(row, "checkpointId")?,
                        )?);
                    }
                }
                match v["mode"].as_str() {
                    Some("compress") => "Compress",
                    Some("extract") => "Extract",
                    Some("move") => "Move",
                    _ => "Copy",
                }
                .into()
            }
            _ => return Ok(None),
        };
        Ok(Some(Plan {
            withdrawn_entries: Vec::new(),
            label,
            incomplete,
            steps: steps.into(),
        }))
    }
    pub(super) fn reverse_file_change(
        &self,
        r: &Registry,
        id: Uuid,
        receipt: Uuid,
    ) -> crate::HostResult<Value> {
        let mut plan = self
            .file_undo
            .lock()
            .map_err(|_| changed("File Undo is unavailable."))?
            .take(id)
            .ok_or_else(|| changed("This file change is no longer available to undo."))?;
        let mut folders = Vec::new();
        for step in &plan.steps {
            match step {
                Step::History(f, _) => folders.push(f.id.clone()),
                Step::Move { from, to, .. } => {
                    folders.extend(from.owner.iter().chain(&to.owner).cloned())
                }
                Step::Remove { at, .. }
                | Step::Recover { at, .. }
                | Step::PutBack { at, .. }
                | Step::RemoveEmptyFolder { at, .. }
                | Step::CreateEmptyFolder(at) => folders.extend(at.owner.clone()),
            }
        }
        folders.sort();
        folders.dedup();
        let mut reverse = VecDeque::new();
        let mut created_parents = std::collections::HashMap::new();
        let mut withdrawn_entries = Vec::new();
        let mut completed = 0usize;
        let moves_only = plan
            .steps
            .iter()
            .all(|step| matches!(step, Step::Move { .. }));
        let mut notes = vec![];
        let result = self.automations.while_folders_idle(&folders, || {
            for f in &folders {
                self.assert_settled(r.select(f)?)?;
            }
            while let Some(step) = plan.steps.front() {
                // A genuine History restoration can recreate an entry under a new
                // inode. Follow only older moves whose exact object this Undo
                // withdrew and whose return this very Redo can attest.
                let carry = if let Step::History(folder, g) = step {
                    self.file_undo
                        .lock()
                        .map_err(|_| changed("File Undo is unavailable."))?
                        .before_history(folder, g)
                } else {
                    Vec::new()
                };
                let next = match self.run_step(r, step, receipt, &mut created_parents) {
                    Ok(next) => next,
                    Err(e) if moves_only && e.kind() != io::ErrorKind::WouldBlock => {
                        if let Step::Move { from, .. } = step {
                            notes.push(format!("{}: {}", from.path.display(), e));
                        }
                        plan.steps.pop_front();
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                };
                let step = plan
                    .steps
                    .pop_front()
                    .expect("The current step was borrowed from the front of this plan");
                if let (Step::History(folder, before), Step::History(_, after)) = (&step, &next) {
                    withdrawn_entries.extend(carry.into_iter().filter(|pin| {
                        folder
                            .relative_path(&pin.path)
                            .ok()
                            .and_then(|p| after.observed(p))
                            == Some(None)
                    }));
                    for pin in &plan.withdrawn_entries {
                        let Ok(rel) = folder.relative_path(&pin.path) else {
                            continue;
                        };
                        if before.observed(rel) != Some(None) {
                            continue;
                        }
                        let Some(Some(actual)) = after.observed(rel) else {
                            continue;
                        };
                        let Ok(entry) = Entry::open(&pin.path) else {
                            continue;
                        };
                        if core::entry_tree_stamp(&pin.path).ok().as_deref() == Some(actual)
                            && Entry::open(&pin.path)
                                .is_ok_and(|now| now.identity() == entry.identity())
                        {
                            self.file_undo
                                .lock()
                                .map_err(|_| changed("File Undo is unavailable."))?
                                .rebind(pin, folder, entry.identity(), actual);
                        }
                    }
                }
                for other in &mut plan.steps {
                    if let Step::History(folder, guard) = other {
                        if let Step::History(_, actual) = &next {
                            guard.carry_result(actual);
                        }
                        let removed = match &step {
                            Step::Move { from, .. } => Some(from),
                            Step::Remove { at, .. } => Some(at),
                            _ => None,
                        };
                        if let Some(p) = removed
                            && p.owner.as_deref() == Some(&folder.id)
                            && let Ok(rel) = folder.relative_path(&p.path)
                        {
                            guard.mark_removed(rel);
                        }
                    }
                }
                reverse.push_front(next);
                completed += 1;
            }
            Ok(())
        });
        let mut out = json!({"completed":completed,"label":plan.label});
        if let Err(e) = result {
            if completed == 0 && e.kind() == io::ErrorKind::WouldBlock {
                self.issue(plan, &mut out);
                out["retry"] = json!(true);
                out["error"] = json!(e.to_string());
                return Ok(out);
            }
            if completed == 0 {
                return Err(e.into());
            }
            out["partial"] = json!(true);
            out["error"] = json!(e.to_string());
        }
        if let Some(note) = plan.incomplete.take() {
            notes.push(note);
        }
        if !notes.is_empty() {
            if let Some(previous) = out["error"].as_str() {
                notes.push(previous.to_string());
            }
            let message = notes.join(" ");
            if completed == 0 {
                return Err(changed(&message).into());
            }
            out["partial"] = json!(true);
            out["error"] = json!(message);
        }
        plan.steps = reverse;
        plan.withdrawn_entries = withdrawn_entries;
        self.issue(plan, &mut out);
        Ok(out)
    }
    fn run_step(
        &self,
        r: &Registry,
        step: &Step,
        receipt: Uuid,
        created_parents: &mut std::collections::HashMap<PathBuf, (u64, u64)>,
    ) -> crate::HostResult<Step> {
        match step {
            Step::History(f, guard) => {
                let result = core::restore_guarded_checkpoint(&self.root, f, guard)?;
                self.history_step(r, &f.id, &result.safety_checkpoint_id)
            }
            Step::Move { from, to, identity } => {
                let owner = from.owner.as_ref().or(to.owner.as_ref());
                let mut move_file = || -> io::Result<Value> {
                    from.check(self, r)?;
                    let mut parents = to.parents(self, r, created_parents)?;
                    to.scope(self, r, &to.path)?;
                    let moved = core::move_back(&self.root, &from.path, &to.path, *identity)?;
                    if !moved.original_removed || moved.partly_removed {
                        return Err(changed(&format!(
                            "A copy was placed at {}. {}",
                            moved.path.display(),
                            moved.note.unwrap_or_default()
                        )));
                    }
                    parents.keep();
                    created_parents.extend(parents.created.iter().cloned());
                    Ok(json!({
                        "connectedFolderId": owner,
                        "path": moved.path,
                        "safetyCheckpointId": moved.safety_checkpoint_id,
                    }))
                };
                if from.owner != to.owner {
                    let act = if from.owner.is_some() {
                        "files.delete"
                    } else {
                        "files.move"
                    };
                    self.perform(Uuid::new_v4(), act, Surface::MainWindow, move_file)
                        .into_result::<Value>()?;
                } else {
                    move_file()?;
                }
                self.move_step(r, &to.path, &from.path)
            }
            Step::Remove { at, stamp } => {
                at.check(self, r)?;
                let entry = Entry::open(&at.path)?;
                if &core::entry_tree_stamp(&at.path)? != stamp {
                    return Err(changed(
                        "The item changed after this operation and was left in place.",
                    )
                    .into());
                }
                entry.check()?;
                if let Some(o) = &at.owner {
                    let f = r.select(o)?;
                    let d = core::delete_entry(
                        &self.root,
                        f,
                        f.relative_path(&at.path)?,
                        &receipt.to_string(),
                    )?;
                    if let Some(id) = d.recovery["entryId"].as_str() {
                        Ok(Step::Recover {
                            at: at.clone(),
                            id: id.into(),
                        })
                    } else {
                        self.history_step(r, o, &d.safety_checkpoint_id)
                    }
                } else {
                    #[cfg(target_os = "linux")]
                    {
                        Ok(Step::PutBack {
                            at: at.clone(),
                            id: amplefile_platform::system_trash::put_with_id(&self.root, &entry)?,
                        })
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        Err(changed("Use Move to Trash for this file.").into())
                    }
                }
            }
            Step::RemoveEmptyFolder { at, identity } => {
                use rustix::fs::{AtFlags, statat, unlinkat};
                let (parent, name) = at.open_parent(self, r)?;
                let current = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
                if (current.st_dev as u64, current.st_ino as u64) != *identity {
                    return Err(changed("The new folder has changed and was left in place.").into());
                }
                unlinkat(&parent, name, AtFlags::REMOVEDIR)?;
                Ok(Step::CreateEmptyFolder(at.clone()))
            }
            Step::CreateEmptyFolder(at) => {
                use rustix::fs::{AtFlags, Mode, mkdirat, statat};
                let (parent, name) = at.open_parent(self, r)?;
                mkdirat(&parent, name, Mode::from_raw_mode(0o777))?;
                let folder = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
                let identity = (folder.st_dev as u64, folder.st_ino as u64);
                created_parents.insert(at.path.clone(), identity);
                Ok(Step::RemoveEmptyFolder {
                    at: at.clone(),
                    identity,
                })
            }
            Step::PutBack { at, id } => {
                at.check(self, r)?;
                let result = self.put_back_from_trash(r, id)?;
                self.remove_step(r, Path::new(text(&result, "path")?))
            }
            Step::Recover { at, id } => {
                at.check(self, r)?;
                let f = r.select(
                    at.owner
                        .as_deref()
                        .ok_or_else(|| changed("Missing Connected Folder."))?,
                )?;
                let result = core::restore_recently_deleted(&self.root, id)?;
                self.remove_step(r, &f.root.join(text(&result.restored, "path")?))
            }
        }
    }
}
