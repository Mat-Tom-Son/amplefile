//! A read-only review followed by a pinned, no-clobber placement. Only the
//! interactive host supplies disposal of a plain destination through system Trash.
use super::{recovery::DeletionVerification, transfer::Endpoint};
use crate::DeletedEntry;
mod recovery_notes;
use super::*;
use crate::portable::directory_identity as dir_pin;
use recovery_notes::Note;
pub use recovery_notes::{InterruptedTransfer, recover_pending_transfers};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::CString,
};

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConflictChoice {
    #[default]
    KeepBoth,
    Skip,
    Replace,
    Merge,
}
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InsideChoice {
    #[default]
    KeepBoth,
    Skip,
    Replace,
}
impl From<InsideChoice> for ConflictChoice {
    fn from(v: InsideChoice) -> Self {
        match v {
            InsideChoice::KeepBoth => Self::KeepBoth,
            InsideChoice::Skip => Self::Skip,
            InsideChoice::Replace => Self::Replace,
        }
    }
}
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ConflictPolicy {
    pub apply: Option<ConflictChoice>,
    pub items: BTreeMap<String, ConflictChoice>,
    pub inside: Option<InsideChoice>,
    pub inside_items: BTreeMap<String, InsideChoice>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictItemSummary {
    pub kind: &'static str,
    pub size_bytes: Option<u64>,
    pub modified_at: String,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferConflict {
    pub key: String,
    pub name: String,
    pub source: ConflictItemSummary,
    pub existing: ConflictItemSummary,
    pub can_merge: bool,
    pub inside_clashes: Option<usize>,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferReview {
    pub token: String,
    pub conflicts: Vec<TransferConflict>,
    pub affected_folders: Vec<String>,
    pub sources: Vec<PathBuf>,
    pub destination: PathBuf,
    pub cut: bool,
}
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferAnswer {
    pub mode: String,
    pub copied_instead: bool,
    pub written: Vec<PathBuf>,
    pub restore_points: Vec<Value>,
    pub moves: Vec<Value>,
    pub copies: Vec<Value>,
    pub replaced: Vec<Value>,
    pub skipped: Vec<Value>,
    pub merged: Vec<PathBuf>,
    pub not_removed: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recently_deleted: Vec<Value>,
    pub partly_removed: Vec<Value>,
    pub left_in_target: Vec<PathBuf>,
    pub failed: Option<Value>,
    pub partial: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Value>,
}

impl TransferAnswer {
    fn warn_after_effect(&mut self, path: &Path, action: &str, error: io::Error) {
        self.warnings
            .push(json!({"path":path,"message":format!("{action}: {error}")}));
    }

    fn settle_departure(
        &mut self,
        journal: &mut Option<&mut dyn DepartureJournal>,
        receipt: Option<&str>,
        path: &Path,
        result: io::Result<Value>,
    ) -> crate::CoreResult<()> {
        if let (Some(journal), Some(receipt)) = (journal.as_deref_mut(), receipt) {
            let recorded = result
                .as_ref()
                .cloned()
                .map_err(|error| io::Error::new(error.kind(), error.to_string()));
            if let Err(error) = journal.finish(receipt, recorded) {
                self.warn_after_effect(path, "Could not finish the departure receipt", error);
            }
        }
        result.map(|_| ()).map_err(Into::into)
    }
}

fn sync_move(
    source: (&Path, &OwnedFd),
    destination: (&Path, &OwnedFd),
    answer: &mut TransferAnswer,
) {
    for (path, directory) in [source, destination] {
        if let Err(error) = fs::fsync(directory) {
            answer.warn_after_effect(
                path,
                "Could not sync the folder after moving the item",
                error.into(),
            );
        }
    }
}

/// The Host journals each original released across a place boundary.
pub trait DepartureJournal {
    fn begin(&mut self, source: &Path, from: Option<&str>, to: Option<&str>) -> io::Result<String>;
    fn finish(&mut self, receipt: &str, result: io::Result<Value>) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Pin {
    device: u64,
    inode: u64,
    mode: rustix::fs::RawMode,
    len: i64,
    mtime: i64,
    mtime_ns: i64,
    ctime: i64,
    ctime_ns: i64,
}
impl Pin {
    fn get(dir: &OwnedFd, name: &CStr) -> crate::CoreResult<Self> {
        Ok(Self::from(&fs::statat(
            dir,
            name,
            AtFlags::SYMLINK_NOFOLLOW,
        )?))
    }
    fn from(s: &fs::Stat) -> Self {
        Self {
            device: crate::portable::device(s),
            inode: s.st_ino,
            mode: s.st_mode,
            len: s.st_size,
            mtime: s.st_mtime,
            mtime_ns: s.st_mtime_nsec as i64,
            ctime: s.st_ctime,
            ctime_ns: s.st_ctime_nsec as i64,
        }
    }
    fn kind(self) -> &'static str {
        match DiskType::from_raw_mode(self.mode) {
            DiskType::Directory => "folder",
            DiskType::RegularFile => "file",
            DiskType::Symlink => "link",
            _ => "other",
        }
    }
    fn same(self, other: Self) -> bool {
        (self.device, self.inode) == (other.device, other.inode)
    }
    fn same_entry(self, dir: &OwnedFd, name: &CStr) -> crate::CoreResult<()> {
        if Self::get(dir, name)? != self {
            return Err(invalid("A selected item changed. Review the transfer again.").into());
        }
        Ok(())
    }
}
fn names(dir: &OwnedFd) -> crate::CoreResult<Vec<String>> {
    bounded_names(dir, 200_000)
}
fn bounded_names(dir: &OwnedFd, limit: usize) -> crate::CoreResult<Vec<String>> {
    let mut out = Vec::new();
    for e in fs::Dir::read_from(dir)? {
        let e = e?;
        let n = e.file_name().to_str().map_err(io::Error::other)?;
        if !matches!(n, "." | "..") {
            if out.len() >= limit {
                return Err(invalid("Too many entries to count in this folder.").into());
            }
            out.push(n.into());
        }
    }
    out.sort();
    Ok(out)
}
fn name(s: &str) -> crate::CoreResult<CString> {
    CString::new(s)
        .map_err(io::Error::other)
        .map_err(Into::into)
}
fn directory(parent: &OwnedFd, n: &CStr) -> crate::CoreResult<OwnedFd> {
    let d = real_child(parent, n)?;
    if !crate::portable::same_mount(parent, &d)? {
        return Err(invalid("A mounted subtree cannot be merged or replaced.").into());
    }
    Ok(d)
}
fn check_dir(dir: &OwnedFd, expected: (u64, u64)) -> crate::CoreResult<()> {
    if dir_pin(dir)? != expected {
        return Err(invalid("The transfer's parent folder changed.").into());
    }
    Ok(())
}
fn child_pin(dir: &OwnedFd, n: &CStr) -> crate::CoreResult<Option<Pin>> {
    optional(Pin::get(dir, n))
}
fn quick_bytes(dir: &OwnedFd, n: &CStr, budget: &mut usize, depth: usize) -> Option<u64> {
    if *budget == 0 || depth > 128 {
        return None;
    }
    *budget -= 1;
    let pin = Pin::get(dir, n).ok()?;
    match pin.kind() {
        "file" => Some(pin.len.max(0) as u64),
        "folder" => {
            let d = directory(dir, n).ok()?;
            let mut sum = 0u64;
            for x in fs::Dir::read_from(&d).ok()? {
                let x = x.ok()?;
                let child = x.file_name();
                if !matches!(child.to_bytes(), b"." | b"..") {
                    sum = sum.saturating_add(quick_bytes(&d, child, budget, depth + 1)?);
                }
            }
            Some(sum)
        }
        _ => Some(0),
    }
}
fn summary(dir: &OwnedFd, n: &CStr, pin: Pin) -> ConflictItemSummary {
    let size = match pin.kind() {
        "file" => Some(pin.len.max(0) as u64),
        "folder" => quick_bytes(dir, n, &mut 10_000, 0),
        _ => None,
    };
    let modified_at = DateTime::<Utc>::from_timestamp(pin.mtime, pin.mtime_ns as u32)
        .map(|d| d.to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_default();
    ConflictItemSummary {
        kind: pin.kind(),
        size_bytes: size,
        modified_at,
    }
}
fn inside(
    left: &OwnedFd,
    right: &OwnedFd,
    hash: &mut Sha256,
    budget: &mut usize,
    depth: usize,
) -> Option<usize> {
    if depth > 128 {
        return None;
    }
    let mut total = 0;
    for text in bounded_names(left, *budget).ok()? {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        if path_reserved(Path::new(&text)) {
            continue;
        }
        let n = name(&text).ok()?;
        let a = Pin::get(left, &n).ok()?;
        let b = child_pin(right, &n).ok()?;
        hash.update(n.as_bytes_with_nul());
        hash.update(serde_json::to_vec(&(a, b)).ok()?);
        if let Some(b) = b {
            if a.kind() == "folder" && b.kind() == "folder" {
                total += inside(
                    &directory(left, &n).ok()?,
                    &directory(right, &n).ok()?,
                    hash,
                    budget,
                    depth + 1,
                )?;
            } else {
                total += 1;
            }
        }
    }
    Some(total)
}
pub fn review_transfer(
    state: &Path,
    sources: &[PathBuf],
    destination: &Path,
    cut: bool,
) -> crate::CoreResult<TransferReview> {
    if sources.is_empty() || sources.len() > 5_000 {
        return Err(invalid("Choose items to copy or move.").into());
    }
    let lease = root_dir(state)?;
    fs::flock(&lease, FlockOperation::LockShared)?;
    let reg = Registry::load(state)?;
    let dest = destination.canonicalize()?;
    let target = crate::portable::root_dir_no_link(&dest)?;
    let st = fs::fstat(&target)?;
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&(
        sources,
        destination,
        &dest,
        cut,
        crate::portable::device(&st),
        st.st_ino,
    ))?);
    let mut conflicts = Vec::new();
    let mut folders = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for path in sources {
        let src = Endpoint::new(state, &reg, path, cut)?;
        src.check()?;
        let pin = Pin::get(&src.dir, &src.name)?;
        if pin.kind() == "folder" && dest.starts_with(&src.path) {
            return Err(invalid("Choose a destination outside the source.").into());
        }
        if !seen.insert(src.path.clone()) {
            return Err(invalid("Select each source only once.").into());
        }
        let file = src.name.to_str().map_err(io::Error::other)?;
        let written = destination.join(file);
        let to = Endpoint::new(state, &reg, &written, false);
        // A registered root may be an existing collision; its contents can never be replaced.
        let owned_root = reg.folders().iter().any(|f| f.root == dest.join(file));
        if !owned_root {
            to?.check()?
        }
        let dest_owner = reg.context(&dest);
        let src_id = src.scope.as_ref().map(|s| s.id.as_str());
        if let Some(f) = dest_owner {
            folders.insert(f.id.clone());
        }
        if cut && let Some(id) = src_id {
            folders.insert(id.into());
        }
        let existing = child_pin(&target, &src.name)?;
        hash.update(serde_json::to_vec(&(
            pin,
            dir_pin(&src.dir)?,
            existing,
            src_id,
            dest_owner.map(|f| &f.id),
        ))?);
        if src.path.parent() == Some(&dest) {
            continue;
        }
        if let Some(other) = existing
            && !pin.same(other)
        {
            let can_merge = !owned_root
                && !archive::package(file)
                && pin.kind() == "folder"
                && other.kind() == "folder";
            let clashes = if can_merge {
                inside(
                    &directory(&src.dir, &src.name)?,
                    &directory(&target, &src.name)?,
                    &mut hash,
                    &mut 10_000,
                    0,
                )
            } else {
                None
            };
            conflicts.push(TransferConflict {
                key: path_text(path)?.into(),
                name: file.into(),
                source: summary(&src.dir, &src.name, pin),
                existing: summary(&target, &src.name, other),
                can_merge,
                inside_clashes: clashes,
            });
        }
    }
    for path in &seen {
        if path
            .ancestors()
            .skip(1)
            .any(|ancestor| seen.contains(ancestor))
        {
            return Err(invalid("Select a folder or its contents, not both.").into());
        }
    }
    Ok(TransferReview {
        token: format!("{:x}", hash.finalize()),
        conflicts,
        affected_folders: folders.into_iter().collect(),
        sources: sources.into(),
        destination: destination.into(),
        cut,
    })
}

#[derive(Clone)]
struct Unit {
    source: PathBuf,
    physical_source: PathBuf,
    source_owner: Option<String>,
    target_owner: Option<String>,
    same_mount: bool,
    target: PathBuf,
    source_pin: Pin,
    source_parent: (u64, u64),
    target_parent: (u64, u64),
    existing: Option<Pin>,
    target_tree: Option<Vec<u8>>,
}
impl Unit {
    fn crosses_places(&self) -> bool {
        self.source_owner != self.target_owner
    }

    fn begin_departure(
        &self,
        journal: &mut Option<&mut dyn DepartureJournal>,
    ) -> crate::CoreResult<Option<String>> {
        if let Some(journal) = journal.as_deref_mut()
            && self.crosses_places()
        {
            return journal
                .begin(
                    &self.source,
                    self.source_owner.as_deref(),
                    self.target_owner.as_deref(),
                )
                .map(Some)
                .map_err(Into::into);
        }
        Ok(None)
    }

    fn departure_data(&self) -> Value {
        json!({
            "connectedFolderId": self.source_owner.as_ref().or(self.target_owner.as_ref()),
            "path": self.source,
        })
    }

    fn release_after_copy(&self) -> bool {
        !self.same_mount && self.source_owner.is_some() && self.source_owner != self.target_owner
    }
}
#[derive(Default)]
struct Placement {
    units: Vec<Unit>,
    merged: Vec<(PathBuf, PathBuf, Pin)>,
    skipped: Vec<Value>,
    reserved: BTreeMap<PathBuf, HashSet<String>>,
    count: usize,
}
struct Planner<'a> {
    registry: &'a Registry,
    state: &'a Path,
    cut: bool,
    plan: Placement,
}
impl Planner<'_> {
    fn item(
        &mut self,
        source: &Path,
        target: &Path,
        choice: ConflictChoice,
        inside: ConflictChoice,
        own: bool,
        depth: usize,
    ) -> crate::CoreResult<()> {
        self.plan.count += 1;
        if depth > 128 || self.plan.count > 200_000 {
            return Err(invalid("The transfer exceeds the folder walk limit.").into());
        }
        let src = Endpoint::new(self.state, self.registry, source, self.cut)?;
        src.check()?;
        let pin = Pin::get(&src.dir, &src.name)?;
        let parent = target
            .parent()
            .ok_or_else(|| invalid("Choose a target folder."))?;
        let to_dir = crate::portable::root_dir_no_link(&parent.canonicalize()?)?;
        let base = target
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid("Invalid destination name."))?;
        let n = name(base)?;
        let (existing, mut action) = (child_pin(&to_dir, &n)?, choice);
        let same = existing.is_some_and(|p| p.same(pin));
        let key = parent.canonicalize()?;
        let beside = src.path.parent() == Some(&key);
        if self.cut && beside {
            self.plan
                .skipped
                .push(json!({"path":source,"reason":"already-there"}));
            return Ok(());
        }
        if same || beside || src.path.starts_with(key.join(base)) {
            action = ConflictChoice::KeepBoth
        }
        let protected = self
            .registry
            .folders()
            .iter()
            .any(|f| f.occupies(&key.join(base), true));
        if protected && action != ConflictChoice::Skip {
            action = ConflictChoice::KeepBoth;
        }
        if let Some(old) = existing {
            if action == ConflictChoice::Skip {
                self.plan
                    .skipped
                    .push(json!({"path":source,"reason":"chosen"}));
                return Ok(());
            }
            if action == ConflictChoice::Merge
                && !archive::package(base)
                && pin.kind() == "folder"
                && old.kind() == "folder"
            {
                let dest = Endpoint::new(self.state, self.registry, target, true)?;
                dest.check()?;
                let a = directory(&src.dir, &src.name)?;
                let d = directory(&dest.dir, &dest.name)?;
                self.plan.merged.push((source.into(), target.into(), pin));
                for text in names(&a)? {
                    if path_reserved(Path::new(&text)) {
                        if self.cut {
                            self.plan
                                .skipped
                                .push(json!({"path":source.join(text),"reason":"identity"}));
                        }
                        continue;
                    }
                    let child = name(&text)?;
                    let nested = Pin::get(&a, &child)?.kind() == "folder"
                        && child_pin(&d, &child)?.is_some_and(|p| p.kind() == "folder");
                    self.item(
                        &source.join(&text),
                        &target.join(&text),
                        if nested {
                            ConflictChoice::Merge
                        } else {
                            inside
                        },
                        inside,
                        false,
                        depth + 1,
                    )?;
                }
                return Ok(());
            }
            if action == ConflictChoice::Merge
                || (old.kind() == "folder") != (pin.kind() == "folder") && !own
            {
                action = ConflictChoice::KeepBoth
            }
        }
        let reserved = self.plan.reserved.entry(key.clone()).or_default();
        let replacing =
            existing.is_some() && action == ConflictChoice::Replace && !reserved.contains(base);
        let actual = if replacing {
            base.to_owned()
        } else {
            fresh_name(&to_dir, reserved, base)?
        };
        reserved.insert(actual.clone());
        let dest = parent.join(&actual);
        let target = Endpoint::new(self.state, self.registry, &dest, replacing)?;
        target.check()?;
        self.plan.units.push(Unit {
            source: source.into(),
            physical_source: src.path.clone(),
            source_owner: src.scope.as_ref().map(|s| s.id.clone()),
            target_owner: target.scope.as_ref().map(|s| s.id.clone()),
            same_mount: crate::portable::same_mount(&src.dir, &to_dir)?,
            target: dest,
            source_pin: pin,
            source_parent: dir_pin(&src.dir)?,
            target_parent: dir_pin(&to_dir)?,
            target_tree: if replacing {
                Some(fingerprint(&to_dir, &n)?)
            } else {
                None
            },
            existing: if replacing { existing } else { None },
        });
        Ok(())
    }
}
struct Staged {
    unit: Unit,
    stage: Stage,
    path: PathBuf,
    stamp: Vec<u8>,
    moved: Option<transfer::Transfer>,
    deferred_departure: Option<Vec<u8>>,
    released: bool,
    departure_receipt: Option<String>,
    departure_result: Option<Value>,
    placed: bool,
    journal: Option<Note>,
    landed: Option<PathBuf>,
}
impl Staged {
    fn make(
        state: &Path,
        reg: &Registry,
        unit: Unit,
        cut: bool,
        receipt: &str,
        generated: bool,
        progress: Option<&FileOperation>,
    ) -> crate::CoreResult<Self> {
        let src = Endpoint::new(state, reg, &unit.source, cut)?;
        let dest = Endpoint::new(state, reg, &unit.target, unit.existing.is_some())?;
        let check = || {
            src.check()?;
            dest.check()?;
            check_dir(&src.dir, unit.source_parent)?;
            check_dir(&dest.dir, unit.target_parent)?;
            unit.source_pin
                .same_entry(&src.dir, &src.name)
                .map_err(io::Error::from)
        };
        check()?;
        let mut stage = if generated {
            archive::archive_stage(
                state,
                dest.path
                    .parent()
                    .ok_or_else(|| invalid("Invalid transfer destination parent."))?,
                &dest.dir,
            )?
        } else {
            Stage::new(&dest.dir)?
        };
        let path = dest
            .path
            .parent()
            .ok_or_else(|| invalid("Invalid transfer destination parent."))?
            .join(&stage.name)
            .join("item");
        let mut journal = if cut && !generated {
            Some(Note::begin(state, &unit, &src, &dest, &stage, receipt)?)
        } else {
            None
        };
        let mut deferred_departure = None;
        let moved = if cut && unit.release_after_copy() {
            let copy = transfer::prepare_verified_copy_with_progress(
                &src.dir, &src.name, &stage.dir, c"item", progress, false,
            );
            let (source_stamp, copy_stamp) = match copy {
                Ok(stamps) => stamps,
                Err(error) => {
                    if let Some(note) = &journal {
                        note.finish()?;
                    }
                    return Err(error);
                }
            };
            check()?;
            if let Some(note) = &mut journal {
                note.copied(&copy_stamp)?;
            }
            deferred_departure = Some(source_stamp);
            None
        } else if cut {
            stage.preserve = true;
            match transfer::move_witnessed(
                state,
                (&src.dir, &src.name),
                (&stage.dir, c"item"),
                check,
                || {
                    src.check()?;
                    dest.check().map_err(Into::into)
                },
                (progress, false, |side, stamp| match &mut journal {
                    Some(note) => note.cross(side, stamp).map_err(Into::into),
                    None => Err(invalid("The archive cannot be placed across a mount.")),
                }),
            ) {
                Ok(v) => Some(v),
                Err(err) => {
                    if child_pin(&stage.dir, c"item")?.is_some() {
                        return Err(crate::CoreError::failure(format!(
                            "{err}. The staged material was preserved at {}.",
                            path.display()
                        )));
                    }
                    stage.preserve = false;
                    if let Some(note) = &journal {
                        note.finish()?
                    }
                    return Err(err);
                }
            }
        } else {
            let pin = fs::fstat(&dest.dir)?;
            let policy = CopyPolicy {
                source_owner: src.scope.as_ref(),
                allow_top_link: true,
                preserve_whole_tree: false,
                preserve_attributes: false,
                destination: (crate::portable::device(&pin), pin.st_ino),
                progress,
            };
            copy_tree(&policy, &src.dir, &src.name, &stage.dir, c"item", 0)?;
            check()?;
            None
        };
        let stamp =
            fingerprint(&stage.dir, c"item").map_err(|e| crate::error::StagedItemError {
                source: e,
                path: path.clone(),
            })?;
        Ok(Self {
            unit,
            stage,
            path,
            stamp,
            moved,
            deferred_departure,
            released: false,
            departure_receipt: None,
            departure_result: None,
            placed: false,
            journal,
            landed: None,
        })
    }
    fn put_back(&mut self, state: &Path, reg: &Registry) -> crate::CoreResult<()> {
        if self.placed {
            return Ok(());
        }
        if fingerprint(&self.stage.dir, c"item")? != self.stamp {
            self.stage.preserve = true;
            return Err(invalid("A staged item changed during rollback.").into());
        }
        if let Some(e) = &self.moved {
            if !e.original_removed {
                // A partially removed original still needs the complete staged copy.
                if e.partly_removed {
                    self.stage.preserve = true;
                    return Err(
                        invalid("The staged copy preserves a partly removed source.").into(),
                    );
                }
                self.stage.preserve = false;
                if let Some(note) = &self.journal {
                    note.finish()?
                }
                return Ok(());
            }
            let src = Endpoint::new(state, reg, &self.unit.source, true)?;
            let dest = Endpoint::new(state, reg, &self.unit.target, false)?;
            let check = || {
                src.check()?;
                dest.check()?;
                check_dir(&src.dir, self.unit.source_parent)?;
                check_dir(&dest.dir, self.unit.target_parent)?;
                if fingerprint(&self.stage.dir, c"item")? != self.stamp {
                    return Err(invalid("The staged item changed."));
                }
                Ok(())
            };
            let back = move_checked(
                state,
                &self.stage.dir,
                c"item",
                &src.dir,
                &src.name,
                check,
                || {
                    src.check()?;
                    dest.check().map_err(Into::into)
                },
            )?;
            if !back.original_removed {
                return Err(invalid("The staged copy is still needed.").into());
            }
        }
        self.stage.preserve = false;
        if let Some(note) = &self.journal {
            note.finish()?;
        }
        Ok(())
    }
    fn commit(
        &mut self,
        state: &Path,
        reg: &Registry,
        receipt: &str,
        journal: &mut Option<&mut dyn DepartureJournal>,
        dispose: &mut impl FnMut(&Path, u64, u64) -> io::Result<String>,
        answer: &mut TransferAnswer,
    ) -> crate::CoreResult<()> {
        let dest = Endpoint::new(state, reg, &self.unit.target, self.unit.existing.is_some())?;
        dest.check()?;
        if fingerprint(&self.stage.dir, c"item")? != self.stamp {
            return Err(invalid("A staged item changed before it could be placed.").into());
        }
        check_dir(&dest.dir, self.unit.target_parent)?;
        if let Some(pin) = self.unit.existing {
            if self.unit.target_tree.as_ref() != Some(&fingerprint(&dest.dir, &dest.name)?) {
                return Err(invalid("The item being replaced changed during staging.").into());
            }
            pin.same_entry(&dest.dir, &dest.name)?;
            let record = if let Some(scope) = &dest.scope {
                let folder = reg.select(&scope.id)?;
                let relative = scope.physical_relative(&dest.path)?;
                let replacement = journal
                    .as_deref_mut()
                    .map(|journal| journal.begin(&dest.path, Some(&scope.id), None))
                    .transpose()?;
                let deleted = super::super::recovery::delete_pinned(
                    state,
                    folder,
                    relative,
                    replacement.as_deref().unwrap_or(receipt),
                    DeletionVerification {
                        pin: Some((pin.device, pin.inode, pin.ctime, pin.ctime_ns)),
                        ..Default::default()
                    },
                    || Ok(()),
                );
                let settlement = match &deleted {
                    Ok(row) if row.deleted => Ok(json!({
                        "connectedFolderId": scope.id,
                        "path": row.path,
                        "safetyCheckpointId": row.safety_checkpoint_id,
                        "recovery": row.recovery,
                    })),
                    Ok(_) => Err(invalid(
                        "The prior item was only partly moved to Recently Deleted.",
                    )),
                    Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
                };
                let settled = answer.settle_departure(
                    journal,
                    replacement.as_deref(),
                    &dest.path,
                    settlement,
                );
                let r = deleted?;
                let mut record = r.recovery;
                record["recovery"] = record["kind"].take();
                record["path"] = json!(&dest.path);
                record["checkpointId"] = json!(&r.safety_checkpoint_id);
                record["connectedFolderId"] = json!(&scope.id);
                if let Some(replacement) = replacement {
                    record["receiptId"] = json!(replacement);
                }
                answer.restore_points.push(
                    json!({"connectedFolderId":scope.id,"checkpointId":r.safety_checkpoint_id}),
                );
                if !r.deleted {
                    answer.replaced.push(record);
                    return Err(invalid(
                        "The prior item was only partly moved to Recently Deleted.",
                    )
                    .into());
                }
                settled?;
                record
            } else {
                let recovery = dispose(&dest.path, pin.device, pin.inode)?;
                if !matches!(recovery.as_str(), "trash" | "gone") {
                    return Err(
                        invalid("The system Trash returned an unknown disposal outcome.").into(),
                    );
                }
                json!({"path":dest.path,"recovery":recovery})
            };
            answer.replaced.push(record);
            dest.check()?;
        }
        let folder = dest
            .path
            .parent()
            .ok_or_else(|| invalid("Invalid transfer destination parent."))?;
        let original = dest.name.to_str().map_err(io::Error::other)?;
        let mut written = None;
        for _ in 0..128 {
            let available = fresh_name(&dest.dir, &HashSet::new(), original)?;
            let leaf = CString::new(available.as_str())?;
            match rename_exclusive(state, &self.stage.dir, c"item", &dest.dir, &leaf, || {
                dest.check()?;
                if fingerprint(&self.stage.dir, c"item")? != self.stamp {
                    return Err(invalid("A staged item changed before it could be placed."));
                }
                Ok(())
            }) {
                Ok(()) => {
                    written = Some(folder.join(available));
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        let written = written.ok_or_else(|| invalid("The destination kept changing."))?;
        self.placed = true;
        self.landed = Some(written.clone());
        self.stage.preserve = false;
        answer.written.push(written.clone());
        if let Some(result) = &self.moved {
            let movement = json!({"from":self.unit.source,"to":written});
            if result.original_removed {
                answer.moves.push(movement);
                if let Some(note) = &result.note {
                    answer
                        .warnings
                        .push(json!({"path":self.unit.source,"message":note}));
                }
            } else {
                answer.partial = true;
                if result.partly_removed {
                    answer.moves.push(movement);
                    answer.partly_removed.push(json!({
                        "path": self.unit.source,
                        "error": result.note,
                        "retained": result.retained
                    }));
                } else {
                    answer.copies.push(movement);
                    answer.not_removed.push(self.unit.source.clone());
                }
            }
        }
        if let Err(error) = fs::fsync(&dest.dir) {
            if self.deferred_departure.is_some() {
                answer
                    .copies
                    .push(json!({"from":self.unit.source,"to":written}));
                answer.not_removed.push(self.unit.source.clone());
                return Err(error.into());
            }
            answer.warn_after_effect(
                &written,
                "Could not sync the destination after placement",
                error.into(),
            );
        }
        if let Some(source_stamp) = &self.deferred_departure {
            let departure = self.release_connected_source(
                state,
                reg,
                self.departure_receipt.as_deref().unwrap_or(receipt),
                &written,
                source_stamp,
            );
            let movement = json!({"from": self.unit.source, "to": written});
            match departure {
                Ok(removed) => {
                    answer.restore_points.push(json!({
                        "connectedFolderId": self.unit.source_owner,
                        "checkpointId": removed.safety_checkpoint_id,
                    }));
                    let recovery = &removed.recovery;
                    if recovery["kind"] == "recently-deleted" {
                        answer.recently_deleted.push(json!({
                            "path": removed.path,
                            "entryId": recovery["entryId"],
                            "restoreBy": recovery["restoreBy"],
                        }));
                    }
                    if removed.deleted {
                        self.released = true;
                        let mut data = self.unit.departure_data();
                        data["safetyCheckpointId"] = json!(removed.safety_checkpoint_id);
                        data["recovery"] = removed.recovery;
                        self.departure_result = Some(data);
                        answer.moves.push(movement);
                    } else if recovery["sourceRemoval"] == "partial" {
                        answer.partial = true;
                        answer.moves.push(movement);
                        answer.partly_removed.push(json!({
                            "path": self.unit.source,
                            "error": recovery["note"],
                            "retained": recovery["retainedOriginal"],
                        }));
                    } else {
                        answer.partial = true;
                        answer.copies.push(movement);
                        answer.not_removed.push(self.unit.source.clone());
                    }
                }
                Err(error) => {
                    answer.copies.push(movement);
                    answer.not_removed.push(self.unit.source.clone());
                    if let Some(note) = &self.journal
                        && let Err(error) = note.finish()
                    {
                        answer.warn_after_effect(
                            &written,
                            "Could not finish the transfer record",
                            error.into(),
                        );
                    }
                    return Err(error);
                }
            }
        }
        if let Some(note) = &self.journal
            && let Err(error) = note.finish()
        {
            answer.warn_after_effect(
                &written,
                "Could not finish the transfer record",
                error.into(),
            );
        }
        Ok(())
    }

    fn release_connected_source(
        &self,
        state: &Path,
        reg: &Registry,
        receipt: &str,
        landed: &Path,
        source_stamp: &[u8],
    ) -> crate::CoreResult<DeletedEntry> {
        let source = Endpoint::new(state, reg, &self.unit.source, true)?;
        let destination = Endpoint::new(state, reg, landed, false)?;
        source.check()?;
        check_dir(&source.dir, self.unit.source_parent)?;
        let copy_pin = Pin::get(&destination.dir, &destination.name)?;
        let check_copy = || {
            destination.check()?;
            check_dir(&destination.dir, self.unit.target_parent)?;
            copy_pin.same_entry(&destination.dir, &destination.name)?;
            if fingerprint(&destination.dir, &destination.name)? != self.stamp {
                return Err(invalid(
                    "The destination copy changed. The original stays where it was.",
                ));
            }
            Ok(())
        };
        check_copy()?;
        let verify_attributes = || {
            transfer::verify_complete_copy(
                (&source.dir, &source.name),
                (&destination.dir, &destination.name),
            )
            .map_err(io::Error::from)
        };
        let owner = source
            .scope
            .as_ref()
            .ok_or_else(|| invalid("The source Connected Folder changed."))?;
        if self.unit.source_owner.as_deref() != Some(&owner.id) {
            return Err(invalid("The source Connected Folder changed.").into());
        }
        let path = owner.physical_relative(&source.path)?;
        let pin = self.unit.source_pin;
        super::super::recovery::delete_pinned(
            state,
            reg.select(&owner.id)?,
            path,
            receipt,
            DeletionVerification {
                pin: Some((pin.device, pin.inode, pin.ctime, pin.ctime_ns)),
                tree: Some(source_stamp),
                before_erasing: Some(&verify_attributes),
            },
            check_copy,
        )
    }
}
fn plan_transfer(
    state: &Path,
    reg: &Registry,
    live: &TransferReview,
    policy: &ConflictPolicy,
) -> crate::CoreResult<(Placement, bool)> {
    let mut origins = BTreeSet::new();
    for p in &live.sources {
        let parent = p
            .parent()
            .ok_or_else(|| invalid("Choose a source."))?
            .canonicalize()?;
        origins.insert(reg.context(&parent).map(|f| f.id.clone()));
    }
    let cut = live.cut && origins.len() <= 1;
    let mut planner = Planner {
        registry: reg,
        state,
        cut,
        plan: Placement::default(),
    };
    for source in &live.sources {
        let key = path_text(source)?;
        let own = policy.items.get(key);
        let choice = own.or(policy.apply.as_ref()).copied().unwrap_or_default();
        let inside = policy
            .inside_items
            .get(key)
            .copied()
            .or(policy.inside)
            .map(ConflictChoice::from)
            .unwrap_or_else(|| match policy.apply {
                Some(ConflictChoice::Replace) => ConflictChoice::Replace,
                Some(ConflictChoice::Skip) => ConflictChoice::Skip,
                _ => ConflictChoice::KeepBoth,
            });
        planner.item(
            source,
            &live.destination.join(
                source
                    .file_name()
                    .ok_or_else(|| invalid("Invalid transfer source filename."))?,
            ),
            choice,
            inside,
            own.is_some(),
            0,
        )?;
    }
    Ok((planner.plan, cut))
}
/// Includes only scopes with an original to release or a prior occupant to replace.
pub fn transfer_settled_folders(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
) -> crate::CoreResult<Vec<String>> {
    let reg = Registry::load(state)?;
    let (plan, cut) = plan_transfer(state, &reg, review, policy)?;
    let mut ids = BTreeSet::new();
    for unit in plan.units {
        if cut && unit.source_owner != unit.target_owner {
            ids.extend(unit.source_owner);
        }
        if unit.existing.is_some() {
            ids.extend(unit.target_owner);
        }
    }
    if cut {
        for (src, dst, _) in plan.merged {
            let source = Endpoint::new(state, &reg, &src, true)?;
            let target = Endpoint::new(state, &reg, &dst, true)?;
            let source_owner = source.scope.as_ref().map(|f| &f.id);
            if source_owner != target.scope.as_ref().map(|f| &f.id) {
                ids.extend(source_owner.cloned());
            }
        }
    }
    Ok(ids.into_iter().collect())
}
fn capture_departures<'a>(
    state: &Path,
    reg: &Registry,
    units: impl IntoIterator<Item = &'a Unit>,
    answer: &mut TransferAnswer,
) -> crate::CoreResult<()> {
    let mut leaving: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for unit in units {
        let source = Endpoint::new(state, reg, &unit.source, true)?;
        let target = Endpoint::new(state, reg, &unit.target, unit.existing.is_some())?;
        if let Some(scope) = &source.scope
            && target.scope.as_ref().is_none_or(|f| f.id != scope.id)
        {
            let rel = scope.physical_relative(&source.path)?;
            leaving
                .entry(scope.id.clone())
                .or_default()
                .push(relative(rel)?.into());
        }
    }
    for (id, roots) in leaving {
        let scope = Scope::new(state, reg.select(&id)?, true)?;
        let history = scope.write_history()?;
        fs::flock(&history, FlockOperation::LockExclusive)?;
        let mut capture = Capture::default();
        for path in &roots {
            super::super::restore::targeted(&scope, &history, path, &mut capture)?;
        }
        let cp = persist(
            &scope,
            &history,
            capture,
            Plan {
                kind: "targeted",
                reason: "pre_move",
                label: Some("Before moving items out"),
                roots,
                delete: vec![],
                moves: vec![],
            },
        )?;
        answer
            .restore_points
            .push(json!({"connectedFolderId":id,"checkpointId":cp.checkpoint.checkpoint_id}));
    }
    Ok(())
}
struct Arrival {
    source: PathBuf,
    owner: Option<String>,
    landed: PathBuf,
    moved: bool,
}
impl Arrival {
    fn from_unit(unit: &Unit, landed: &Path, moved: bool) -> Self {
        Self {
            source: unit.physical_source.clone(),
            owner: unit.source_owner.clone(),
            landed: landed.into(),
            moved,
        }
    }
}
fn staged_arrivals(staged: &[Staged]) -> Vec<Arrival> {
    staged
        .iter()
        .filter_map(|s| {
            Some(Arrival::from_unit(
                &s.unit,
                s.landed.as_ref()?,
                s.released || s.moved.as_ref().is_some_and(|m| m.original_removed),
            ))
        })
        .collect()
}
fn finish_arrivals(
    state: &Path,
    reg: &Registry,
    arrivals: &[Arrival],
    answer: &mut TransferAnswer,
) {
    let result = (|| -> io::Result<()> {
        let mut affected: BTreeMap<String, (Vec<String>, Vec<Value>)> = BTreeMap::new();
        for item in arrivals {
            let landed = &item.landed;
            let Some(owner) = reg.context(
                landed
                    .parent()
                    .ok_or_else(|| invalid("Invalid published item parent."))?,
            ) else {
                continue;
            };
            let to = relative(owner.relative_path(landed)?)?;
            let (delete, moves) = affected.entry(owner.id.clone()).or_default();
            if item.moved && item.owner.as_deref() == Some(&owner.id) {
                let path = owner.relative_path(&item.source)?;
                moves.push(json!({"fromPath":to,"toPath":relative(path)?}));
            } else {
                delete.push(to.into());
            }
        }
        for (id, (delete, moves)) in affected {
            let scope = Scope::new(state, reg.select(&id)?, true)?;
            let history = scope.write_history()?;
            fs::flock(&history, FlockOperation::LockExclusive)?;
            let (reason, label) = match answer.mode.as_str() {
                "move" => ("pre_move", "Before moving items"),
                "extract" => ("pre_extract", "Before extracting an archive"),
                "compress" => ("pre_compress", "Before compressing items"),
                _ => ("pre_copy", "Before copying items"),
            };
            let cp = persist(
                &scope,
                &history,
                Capture::default(),
                Plan {
                    kind: "targeted",
                    reason,
                    label: Some(label),
                    roots: vec![],
                    delete,
                    moves,
                },
            )?;
            answer
                .restore_points
                .push(json!({"connectedFolderId":id,"checkpointId":cp.checkpoint.checkpoint_id}));
        }
        Ok(())
    })();
    if let Err(e) = result {
        answer.partial = true;
        answer.failed.get_or_insert_with(||json!({
            "error": format!("The transfer landed, but its History record could not be saved: {e}")
        }));
    }
}
pub fn execute_transfer(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    receipt: &str,
    dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    execute(state, review, policy, receipt, None, None, dispose_plain)
}

pub fn execute_transfer_with_progress(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    receipt: &str,
    progress: &FileOperation,
    dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    execute(
        state,
        review,
        policy,
        receipt,
        None,
        Some(progress),
        dispose_plain,
    )
}
fn execute(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    receipt: &str,
    generated: Option<&str>,
    progress: Option<&FileOperation>,
    dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    execute_transfer_plan(
        state,
        review,
        policy,
        Execution {
            receipt,
            generated,
            progress,
            departures: None,
        },
        dispose_plain,
    )
}

pub fn execute_receipted_transfer(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    receipt: &str,
    progress: &FileOperation,
    departures: &mut dyn DepartureJournal,
    dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    execute_transfer_plan(
        state,
        review,
        policy,
        Execution {
            receipt,
            generated: None,
            progress: Some(progress),
            departures: Some(departures),
        },
        dispose_plain,
    )
}

struct Execution<'a> {
    receipt: &'a str,
    generated: Option<&'a str>,
    progress: Option<&'a FileOperation>,
    departures: Option<&'a mut dyn DepartureJournal>,
}

fn execute_transfer_plan(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    Execution {
        receipt,
        generated,
        progress,
        mut departures,
    }: Execution<'_>,
    mut dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    let lease = root_dir(state)?;
    fs::flock(&lease, FlockOperation::LockShared)?;
    let live = review_transfer(state, &review.sources, &review.destination, review.cut)?;
    if live.token != review.token {
        return Err(invalid(
            "The selected files or destination changed. Review the transfer again.",
        )
        .into());
    }
    let reg = Registry::load(state)?;
    let (plan, cut) = plan_transfer(state, &reg, &live, policy)?;
    let Placement {
        mut units,
        merged,
        skipped,
        ..
    } = plan;
    if generated.is_some() {
        for unit in &mut units {
            unit.source_owner = None;
        }
    }
    if generated.is_some() && units.iter().any(|u| !u.same_mount) {
        return Err(invalid("A mounted folder prevents safe archive placement.").into());
    }
    let mut answer = TransferAnswer {
        mode: generated
            .unwrap_or(if cut { "move" } else { "copy" })
            .into(),
        copied_instead: generated.is_none() && live.cut && !cut,
        skipped,
        ..Default::default()
    };
    if units.is_empty() && merged.is_empty() {
        return Ok(answer);
    }
    if let Some(progress) = progress {
        let total_bytes = units.iter().try_fold(0u64, |total, unit| {
            if cut && unit.same_mount || unit.source_pin.kind() == "link" {
                Some(total)
            } else if unit.source_pin.kind() == "file" {
                total.checked_add(unit.source_pin.len as u64)
            } else {
                None
            }
        });
        progress.update(|status| {
            status.stage = if cut { "moving" } else { "copying" }.into();
            status.total_items = Some(units.len() as u64);
            status.total_bytes = total_bytes;
            status.current = units.first().map(|unit| transfer_name(&unit.source));
        })?;
    }
    if cut && generated.is_none() {
        capture_departures(
            state,
            &reg,
            units.iter().filter(|unit| !unit.release_after_copy()),
            &mut answer,
        )?;
    }
    // Most desktop moves are a rename on one mount. Preserve the original
    // inode atomically, with no staging, byte walk or recovery journal.
    if cut && units.iter().all(|u| u.existing.is_none() && u.same_mount) {
        let mut arrivals = Vec::new();
        for (index, u) in units.iter().enumerate() {
            let mut child = None;
            let result = (|| -> io::Result<PathBuf> {
                begin_unit(progress, index, &u.source)?;
                child = u.begin_departure(&mut departures)?;
                let source = Endpoint::new(state, &reg, &u.source, true)?;
                let to = Endpoint::new(state, &reg, &u.target, false)?;
                source.check()?;
                to.check()?;
                check_dir(&source.dir, u.source_parent)?;
                check_dir(&to.dir, u.target_parent)?;
                u.source_pin.same_entry(&source.dir, &source.name)?;
                let base = to.name.to_str().map_err(io::Error::other)?;
                for _ in 0..128 {
                    let available = fresh_name(&to.dir, &HashSet::new(), base)?;
                    source.check()?;
                    to.check()?;
                    u.source_pin.same_entry(&source.dir, &source.name)?;
                    let name = CString::new(available.as_str())?;
                    match rename_exclusive(state, &source.dir, &source.name, &to.dir, &name, || {
                        source.check()?;
                        to.check()?;
                        u.source_pin
                            .same_entry(&source.dir, &source.name)
                            .map_err(Into::into)
                    }) {
                        Ok(()) => {
                            let path = to
                                .path
                                .parent()
                                .ok_or_else(|| invalid("Invalid transfer destination parent."))?
                                .join(available);
                            arrivals.push(Arrival::from_unit(u, &path, true));
                            answer.written.push(path.clone());
                            answer.moves.push(json!({"from":u.source,"to":path}));
                            sync_move((&u.source, &source.dir), (&path, &to.dir), &mut answer);
                            return Ok(path);
                        }
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                        Err(e) => return Err(e.into()),
                    }
                }
                Err(invalid("The destination kept changing."))
            })();
            let result =
                result.map(|_| {
                    let mut data = u.departure_data();
                    if let Some(point) = answer.restore_points.iter().find(|point| {
                        point["connectedFolderId"].as_str() == u.source_owner.as_deref()
                    }) {
                        data["safetyCheckpointId"] = point["checkpointId"].clone();
                    }
                    data
                });
            if let Err(e) =
                answer.settle_departure(&mut departures, child.as_deref(), &u.source, result)
            {
                answer.partial = true;
                answer
                    .failed
                    .get_or_insert_with(|| json!({"path":u.source,"error":e.to_string()}));
                if child.is_none() || progress.is_some_and(|progress| progress.status().stopping) {
                    break;
                }
            }
        }
        finish_direct_move(state, &reg, &arrivals, merged, progress, &mut answer);
        return Ok(answer);
    }
    let mut staged = Vec::new();
    for (index, unit) in units.into_iter().enumerate() {
        let path = unit.source.clone();
        let mut child = None;
        let ready = begin_unit(progress, index, &path).and_then(|()| {
            if cut {
                child = unit.begin_departure(&mut departures)?;
            }
            Staged::make(
                state,
                &reg,
                unit,
                cut,
                child.as_deref().unwrap_or(receipt),
                generated.is_some(),
                progress,
            )
        });
        match ready {
            Ok(mut v) => {
                v.departure_receipt = child;
                staged.push(v);
            }
            Err(e) => {
                let result = answer.settle_departure(
                    &mut departures,
                    child.as_deref(),
                    &path,
                    Err(e.into()),
                );
                if let Err(e) = result {
                    answer.failed = Some(json!({"path":path,"error":e.to_string()}));
                }
                break;
            }
        }
    }
    if publish_staged(
        state,
        &reg,
        (receipt, &mut departures),
        progress,
        &mut staged,
        &mut dispose_plain,
        &mut answer,
    ) && let Err(e) = finish_merges(state, &reg, merged, cut, &mut answer)
    {
        answer.partial = true;
        answer.failed = Some(json!({"error":e.to_string()}));
    }
    for item in &mut staged {
        let Some(child) = &item.departure_receipt else {
            continue;
        };
        let result = if let Some(data) = item.departure_result.take() {
            Ok(data)
        } else if item.placed && item.moved.as_ref().is_some_and(|m| m.original_removed) {
            Ok(item.unit.departure_data())
        } else {
            let reason = answer
                .failed
                .as_ref()
                .and_then(|failed| failed["error"].as_str())
                .or_else(|| item.moved.as_ref().and_then(|m| m.note.as_deref()))
                .unwrap_or("The original could not be moved.");
            Err(io::Error::other(reason))
        };
        if let Err(error) =
            answer.settle_departure(&mut departures, Some(child), &item.unit.source, result)
        {
            answer.partial = true;
            answer
                .failed
                .get_or_insert_with(|| json!({"path":item.unit.source,"error":error.to_string()}));
        }
    }
    finish_arrivals(state, &reg, &staged_arrivals(&staged), &mut answer);
    Ok(answer)
}

fn finish_direct_move(
    state: &Path,
    registry: &Registry,
    arrivals: &[Arrival],
    merged: Vec<(PathBuf, PathBuf, Pin)>,
    progress: Option<&FileOperation>,
    answer: &mut TransferAnswer,
) {
    if answer.failed.is_none() {
        // The last rename has landed. A late Stop cannot undo those effects
        // or bypass cleanup of the merged source folders.
        if let Some(progress) = progress {
            progress.finish_completed_items(arrivals.len());
        }
        if let Err(error) = finish_merges(state, registry, merged, true, answer) {
            answer.partial = true;
            answer.failed = Some(json!({"error":error.to_string()}));
        }
    }
    finish_arrivals(state, registry, arrivals, answer);
}

fn publish_staged(
    state: &Path,
    reg: &Registry,
    (receipt, journal): (&str, &mut Option<&mut dyn DepartureJournal>),
    progress: Option<&FileOperation>,
    staged: &mut [Staged],
    dispose_plain: &mut impl FnMut(&Path, u64, u64) -> io::Result<String>,
    answer: &mut TransferAnswer,
) -> bool {
    if answer.failed.is_none() {
        // Complete every copy and verify every prior occupant before disposing of any replacement.
        for s in staged.iter() {
            if let Some(pin) = s.unit.existing {
                let result = Endpoint::new(state, reg, &s.unit.target, true).and_then(|e| {
                    e.check()?;
                    check_dir(&e.dir, s.unit.target_parent)?;
                    if s.unit.target_tree.as_ref() != Some(&fingerprint(&e.dir, &e.name)?) {
                        return Err(
                            invalid("The item being replaced changed during staging.").into()
                        );
                    }
                    pin.same_entry(&e.dir, &e.name)
                });
                if let Err(e) = result {
                    answer.failed = Some(json!({"path":s.unit.target,"error":e.to_string()}));
                    break;
                }
            }
        }
    }
    if answer.failed.is_none()
        && let Some(progress) = progress
        && let Err(error) = progress.update(|status| {
            status.stage = "finishing".into();
            status.items_done = staged.len() as u64;
        })
    {
        answer.failed = Some(json!({"error":error.to_string()}));
    }
    if answer.failed.is_none() {
        staged.sort_by_key(|s| s.unit.existing.is_some());
        for s in staged.iter_mut() {
            if let Err(e) = s.commit(state, reg, receipt, journal, dispose_plain, answer) {
                answer.failed = Some(json!({"path":s.unit.target,"error":e.to_string()}));
                break;
            }
        }
    }
    if answer.failed.is_some() {
        for s in staged.iter_mut().rev().filter(|s| !s.placed) {
            if s.put_back(state, reg).is_err() {
                s.stage.preserve = true;
                answer.left_in_target.push(s.path.clone());
            }
        }
        answer.partial = true;
        return false;
    }
    true
}

fn transfer_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn begin_unit(progress: Option<&FileOperation>, done: usize, path: &Path) -> crate::CoreResult<()> {
    if let Some(progress) = progress {
        progress.update(|status| {
            status.items_done = done as u64;
            status.current = Some(transfer_name(path));
        })?;
    }
    Ok(())
}

/// A file-window inverse has one exact destination. Keep the same departure
/// and arrival History as a forward transfer, including cross-volume moves.
pub fn move_back(
    state: &Path,
    source: &Path,
    target: &Path,
    identity: (u64, u64),
) -> crate::CoreResult<MovedPath> {
    let reg = Registry::load(state)?;
    if reg.context(source).is_none() && reg.context(target).is_none() {
        return move_path(state, source, target, identity.0, identity.1);
    }
    let mut planner = Planner {
        state,
        registry: &reg,
        cut: source.parent() != target.parent(),
        plan: Placement::default(),
    };
    planner.item(
        source,
        target,
        ConflictChoice::Skip,
        ConflictChoice::Skip,
        false,
        0,
    )?;
    let u = planner
        .plan
        .units
        .pop()
        .ok_or_else(|| invalid("The original location is occupied."))?;
    if u.target != target
        || u.existing.is_some()
        || (u.source_pin.device, u.source_pin.inode) != identity
    {
        return Err(invalid("The moved item or its destination changed.").into());
    }
    let mut answer = TransferAnswer {
        mode: "move".into(),
        ..Default::default()
    };
    capture_departures(state, &reg, std::slice::from_ref(&u), &mut answer)?;
    let mut moved = move_path(state, source, target, identity.0, identity.1)?;
    let arrival = Arrival::from_unit(&u, &moved.path, moved.original_removed);
    finish_arrivals(state, &reg, &[arrival], &mut answer);
    moved.safety_checkpoint_id = answer
        .restore_points
        .iter()
        .find(|point| {
            point["connectedFolderId"].as_str()
                == u.source_owner.as_deref().or(u.target_owner.as_deref())
        })
        .and_then(|point| point["checkpointId"].as_str())
        .map(str::to_owned);
    if let Some(error) = answer.failed {
        moved.note = Some(format!(
            "The item was placed, but History could not save its restore point. {}",
            error["error"].as_str().unwrap_or("")
        ));
    }
    Ok(moved)
}

fn finish_merges(
    state: &Path,
    reg: &Registry,
    merged: Vec<(PathBuf, PathBuf, Pin)>,
    cut: bool,
    answer: &mut TransferAnswer,
) -> crate::CoreResult<()> {
    for (source, target, pin) in merged.into_iter().rev() {
        if cut {
            let ep = Endpoint::new(state, reg, &source, true)?;
            ep.check()?;
            if let Ok(now) = Pin::get(&ep.dir, &ep.name)
                && now.same(pin)
            {
                match fs::unlinkat(&ep.dir, ep.name.as_c_str(), AtFlags::REMOVEDIR) {
                    Ok(()) => {}
                    Err(rustix::io::Errno::NOTEMPTY) | Err(rustix::io::Errno::EXIST) => {}
                    Err(e) => {
                        answer.partial = true;
                        answer.failed = Some(json!({"path":source,"error":e.to_string()}));
                    }
                }
            }
        }
        answer.merged.push(target);
    }

    Ok(())
}

mod archive;
pub use archive::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs as disk;

    #[test]
    fn stop_before_publication_rolls_back_the_staged_move() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = temp.path().join("state");
        let source_dir = temp.path().join("source");
        let target_dir = temp.path().join("target");
        for folder in [&state, &source_dir, &target_dir] {
            disk::create_dir(folder)?;
        }
        let source = source_dir.join("notes");
        let target = target_dir.join("notes");
        disk::write(&source, "incoming")?;
        disk::write(&target, "original")?;

        let receipt = uuid::Uuid::new_v4().to_string();
        let registry = Registry::load(&state)?;
        let review = review_transfer(&state, std::slice::from_ref(&source), &target_dir, true)?;
        let policy = ConflictPolicy {
            apply: Some(ConflictChoice::Replace),
            ..Default::default()
        };
        let (plan, cut) = plan_transfer(&state, &registry, &review, &policy)?;
        let progress = FileOperation::default();
        let mut staged = plan
            .units
            .into_iter()
            .map(|unit| {
                Staged::make(
                    &state,
                    &registry,
                    unit,
                    cut,
                    &receipt,
                    false,
                    Some(&progress),
                )
            })
            .collect::<crate::CoreResult<Vec<_>>>()?;
        assert_eq!(staged.len(), 1);
        assert!(!source.exists());
        assert_eq!(disk::read_to_string(&staged[0].path)?, "incoming");
        assert_eq!(disk::read_to_string(&target)?, "original");
        let journals = state.join("native-transfer-recovery");
        let notes = disk::read_dir(&journals)?.collect::<io::Result<Vec<_>>>()?;
        assert_eq!(notes.len(), 1);
        let record: Value = serde_json::from_reader(disk::File::open(notes[0].path())?)?;
        assert_eq!(record["receipt"], receipt);
        assert_eq!(record["source"], json!(&source));
        assert_eq!(record["target"], json!(&target));

        assert!(progress.stop());
        let mut answer = TransferAnswer::default();
        assert!(!publish_staged(
            &state,
            &registry,
            (&receipt, &mut None),
            Some(&progress),
            &mut staged,
            &mut |_, _, _| panic!("a stopped transfer cannot dispose of the original target"),
            &mut answer,
        ));
        drop(staged);
        assert!(answer.partial);
        assert_eq!(
            answer.failed.expect("stop reported")["error"],
            "File operation stopped."
        );
        assert!(answer.written.is_empty() && answer.moves.is_empty());
        assert!(answer.left_in_target.is_empty());
        assert!(progress.status().stopping);
        assert_eq!(disk::read_to_string(source)?, "incoming");
        assert_eq!(disk::read_to_string(target)?, "original");
        assert_eq!(disk::read_dir(target_dir)?.count(), 1);
        assert!(disk::read_dir(journals)?.next().is_none());
        Ok(())
    }

    #[test]
    fn stop_after_the_last_direct_move_preserves_the_answer_and_finishes_the_merge()
    -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = temp.path().join("state");
        let source = temp.path().join("source/Project");
        let destination = temp.path().join("target");
        let target = destination.join("Project");
        for folder in [&state, &source, &target] {
            disk::create_dir_all(folder)?;
        }
        disk::write(source.join("notes"), "incoming")?;
        disk::write(target.join("existing"), "original")?;
        let registry = Registry::load(&state)?;
        let review = review_transfer(&state, std::slice::from_ref(&source), &destination, true)?;
        let policy = ConflictPolicy {
            apply: Some(ConflictChoice::Merge),
            ..Default::default()
        };
        let (plan, cut) = plan_transfer(&state, &registry, &review, &policy)?;
        assert!(cut);
        assert_eq!(plan.units.len(), 1);
        let unit = &plan.units[0];
        assert!(unit.same_mount && unit.existing.is_none());
        let progress = FileOperation::default();
        begin_unit(Some(&progress), 0, &unit.source)?;
        disk::rename(&unit.source, &unit.target)?;
        let arrivals = [Arrival::from_unit(unit, &unit.target, true)];
        let mut answer = TransferAnswer {
            written: vec![unit.target.clone()],
            moves: vec![json!({"from":unit.source,"to":unit.target})],
            ..Default::default()
        };

        assert!(progress.stop());
        finish_direct_move(
            &state,
            &registry,
            &arrivals,
            plan.merged,
            Some(&progress),
            &mut answer,
        );

        assert!(!source.exists());
        assert_eq!(disk::read_to_string(target.join("notes"))?, "incoming");
        assert_eq!(disk::read_to_string(target.join("existing"))?, "original");
        assert_eq!(answer.written, [target.join("notes")]);
        assert_eq!(
            answer.moves,
            [json!({"from":source.join("notes"),"to":target.join("notes")})]
        );
        assert_eq!(answer.merged, [target]);
        assert!(!answer.partial && answer.failed.is_none());
        let status = progress.status();
        assert_eq!(
            (status.stage.as_str(), status.items_done, status.stopping),
            ("finishing", 1, false)
        );
        assert!(!progress.stop());
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod settlement_tests {
    use super::*;

    #[test]
    fn final_directory_sync_reports_a_warning_after_the_rename_landed() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let source = scratch.path().join("before");
        let destination = scratch.path().join("after");
        std::fs::write(&source, b"moved")?;
        std::fs::rename(&source, &destination)?;
        let dir = crate::portable::root_dir(scratch.path())?;
        // An O_PATH descriptor gives the real fsync call an EBADF after
        // placement, without changing the filesystem or invoking a mock.
        let unsyncable = fs::openat(&dir, c".", OFlags::PATH | OFlags::CLOEXEC, Mode::empty())?;
        let mut answer = TransferAnswer {
            written: vec![destination.clone()],
            ..Default::default()
        };
        sync_move((&source, &unsyncable), (&destination, &dir), &mut answer);
        assert_eq!(
            answer.written.as_slice(),
            std::slice::from_ref(&destination)
        );
        assert_eq!(std::fs::read(destination)?, b"moved");
        assert!(!source.exists());
        assert!(answer.failed.is_none());
        assert_eq!(answer.warnings.len(), 1);
        assert_eq!(answer.warnings[0]["path"], json!(source));
        Ok(())
    }
}
