//! Recover a private, unpublished copy after its destination went offline.
//!
//! Only ordinary copies on a different local APFS filesystem are eligible.
//! A random marker on the private directory survives a remount, unlike the
//! device number. Never put a marker on user items or on a published copy.
//! We keep the inventory in memory and persist a digest only on failure. A
//! live copy, a successful one and a later rollback can never have a record.
use super::*;
use crate::portable::{device, local_apfs, root_dir_no_link, same_mount};
use std::{
    cell::{Cell, RefCell},
    time::UNIX_EPOCH,
};

const STORE: &str = "native-interrupted-copies";
const MARKER: &str = "com.amplefile.private-copy";
type Stamp = (u64, u64);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    parent: PathBuf,
    parent_id: u64,
    stage_id: u64,
    marker: [u8; 16],
    stopped: u64,
    partial: Option<u64>,
    count: usize,
    digest: [u8; 32],
}

fn changed(stat: &fs::Stat) -> u64 {
    (stat.st_ctime as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(stat.st_ctime_nsec as u64)
}

fn digest(entries: &mut [Stamp]) -> [u8; 32] {
    entries.sort_unstable();
    let mut hash = Sha256::new();
    for &(id, time) in entries.iter() {
        hash.update(id.to_le_bytes());
        hash.update(time.to_le_bytes());
    }
    hash.finalize().into()
}

#[derive(Default)]
pub(super) struct Witness {
    entries: RefCell<Vec<Stamp>>,
    // copy_tree opens at most one output file at a time. A disconnect
    // can interrupt that file before we observe its final ctime.
    writing: Cell<Option<u64>>,
}

impl Witness {
    pub(super) fn directory(&self, dir: &OwnedFd) {
        if let Ok(info) = fs::fstat(dir) {
            // A directory's ctime can change until the last child is added.
            self.entries.borrow_mut().push((info.st_ino, 0));
        }
    }
    pub(super) fn writing(&self, file: &File) {
        // An exclusive create is not enough to identify a file after a
        // disconnect. If both observations fail, the inventory will differ
        // and recovery will leave the directory intact.
        self.writing.set(fs::fstat(file).ok().map(|s| s.st_ino));
    }
    pub(super) fn complete(&self, info: &fs::Stat) {
        self.entries.borrow_mut().push((info.st_ino, changed(info)));
        self.writing.set(None);
    }
    pub(super) fn link(&self, dir: &OwnedFd, name: &CStr) {
        if let Ok(info) = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            self.entries
                .borrow_mut()
                .push((info.st_ino, changed(&info)));
        }
    }
}

/// Keep a private stage locked through cleanup. A child between fork and
/// exec shares the open file description, so closing our last descriptor
/// alone cannot reliably release the lock.
pub(super) struct CopyLock(File);

impl CopyLock {
    fn acquire(dir: &OwnedFd) -> crate::CoreResult<Self> {
        let file = File::from(dir.try_clone()?);
        fs::flock(&file, FlockOperation::NonBlockingLockExclusive)?;
        Ok(Self(file))
    }
}

impl Drop for CopyLock {
    fn drop(&mut self) {
        let _ = rustix::io::retry_on_intr(|| fs::flock(&self.0, FlockOperation::Unlock));
    }
}

pub(super) struct Watch<'a> {
    state: &'a Path,
    note: Note,
    pub(super) witness: Witness,
}

impl<'a> Watch<'a> {
    pub(super) fn start(
        state: &'a Path,
        path: &Path,
        stage: &mut Stage,
    ) -> crate::CoreResult<Option<Self>> {
        if !local_apfs(&stage.dir) || !path.is_absolute() {
            return Ok(None);
        }
        let parent = fs::fstat(&stage.parent)?;
        if parent.st_dev == fs::fstat(root_dir(state)?)?.st_dev
            || !same_mount(&stage.parent, &stage.dir)?
        {
            return Ok(None);
        }
        let _ = recover(state, Some(path));
        Self::mark(state, path, stage).map(Some)
    }

    fn mark(state: &'a Path, path: &Path, stage: &mut Stage) -> crate::CoreResult<Self> {
        let lock = CopyLock::acquire(&stage.dir)?;
        stage.verify_location()?;
        let marker = *uuid::Uuid::new_v4().as_bytes();
        lock.0.set_xattr(MARKER, &marker)?;
        stage.copy_lock = Some(lock);
        Ok(Self {
            state,
            witness: Witness::default(),
            note: Note {
                parent: path.into(),
                parent_id: fs::fstat(&stage.parent)?.st_ino,
                stage_id: fs::fstat(&stage.dir)?.st_ino,
                marker,
                stopped: 0,
                partial: None,
                count: 0,
                digest: [0; 32],
            },
        })
    }

    pub(super) fn interrupted(
        self,
        stage: &mut Stage,
        disconnected: bool,
    ) -> crate::CoreResult<()> {
        // A drive can still answer stat and unlink while it is detaching.
        // Do not start erasing the inventory in that case. Once a note
        // exists, Drop must leave the staging directory exactly as recorded.
        stage.preserve = true;
        if !disconnected && stage.discard().is_ok() {
            return Ok(());
        }
        self.record(stage, SystemTime::now())
    }

    fn record(mut self, stage: &Stage, stopped: SystemTime) -> crate::CoreResult<()> {
        self.note.stopped = stopped
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        let mut entries = self.witness.entries.into_inner();
        self.note.partial = self.witness.writing.get();
        if let Some(id) = self.note.partial {
            entries.push((id, 0));
        }
        self.note.count = entries.len();
        self.note.digest = digest(&mut entries);
        let store = ensure_dir_at(&root_dir(self.state)?, STORE)?;
        atomic_json(&store, &format!("{}.json", stage.name), &self.note, false)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests;

// Same names are insufficient evidence. Check every file ID, change time,
// and mount before deleting anything, then recheck each entry at removal.
fn changed_stage() -> crate::CoreError {
    invalid("The interrupted copy changed and was kept.").into()
}

// Removing an item needs write and search access to its parent. A copy
// can contain read-only directories, so preflight the entire tree before
// starting a cleanup. Never relax a copied directory's permissions.
fn can_remove_children(dir: &OwnedFd) -> crate::CoreResult<()> {
    use rustix::fs::Access;
    Ok(fs::accessat(
        dir,
        c".",
        Access::WRITE_OK | Access::EXEC_OK,
        AtFlags::EACCESS,
    )?)
}

impl Note {
    fn stamp(&self, info: &fs::Stat) -> crate::CoreResult<Stamp> {
        let time = changed(info);
        if time == 0 || time > self.stopped {
            return Err(changed_stage());
        }
        let saved = match DiskType::from_raw_mode(info.st_mode) {
            DiskType::Directory => 0,
            DiskType::RegularFile if Some(info.st_ino) == self.partial => 0,
            DiskType::RegularFile | DiskType::Symlink => time,
            _ => return Err(changed_stage()),
        };
        Ok((info.st_ino, saved))
    }

    fn walk(
        &self,
        dir: &OwnedFd,
        depth: usize,
        seen: &mut Vec<Stamp>,
        remove: bool,
    ) -> crate::CoreResult<()> {
        if depth > 257 {
            return Err(changed_stage());
        }
        if !remove {
            can_remove_children(dir)?;
        }
        let device_id = device(&fs::fstat(dir)?);
        for entry in fs::Dir::read_from(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            let stat = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
            let stamp = self.stamp(&stat)?;
            if device(&stat) != device_id {
                return Err(changed_stage());
            }
            if remove {
                if seen.binary_search(&stamp).is_err() {
                    return Err(changed_stage());
                }
            } else {
                if seen.len() >= self.count {
                    return Err(changed_stage());
                }
                seen.push(stamp);
            }
            let flags = if DiskType::from_raw_mode(stat.st_mode) == DiskType::Directory {
                let child = real_child(dir, name)?;
                if !same_mount(dir, &child)? || fs::fstat(&child)?.st_ino != stat.st_ino {
                    return Err(changed_stage());
                }
                self.walk(&child, depth + 1, seen, remove)?;
                if remove && fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?.st_ino != stat.st_ino
                {
                    return Err(changed_stage());
                }
                AtFlags::REMOVEDIR
            } else {
                AtFlags::empty()
            };
            if remove {
                fs::unlinkat(dir, name, flags)?;
            }
        }
        Ok(())
    }

    fn reclaim(&self, name: &str) -> crate::CoreResult<()> {
        if !self.parent.is_absolute()
            || self.stopped == 0
            || self.stopped as u128
                > SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
        {
            return Err(changed_stage());
        }
        let parent = root_dir_no_link(&self.parent)?;
        if !local_apfs(&parent) || fs::fstat(&parent)?.st_ino != self.parent_id {
            return Err(changed_stage());
        }
        can_remove_children(&parent)?;
        let dir = child_dir(&parent, name)?;
        if !same_mount(&parent, &dir)? {
            return Err(changed_stage());
        }
        let lock = CopyLock::acquire(&dir)?;
        let verify = || -> crate::CoreResult<()> {
            let held = fs::fstat(&dir)?;
            let named = fs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
            if held.st_ino != self.stage_id
                || held.st_dev != named.st_dev
                || held.st_ino != named.st_ino
                || lock.0.get_xattr(MARKER)?.as_deref() != Some(&self.marker[..])
            {
                return Err(changed_stage());
            }
            Ok(())
        };
        verify()?;
        self.stamp(&fs::fstat(&dir)?)?;
        let mut seen = Vec::new();
        self.walk(&dir, 0, &mut seen, false)?;
        if seen.len() != self.count || digest(&mut seen) != self.digest {
            return Err(changed_stage());
        }
        verify()?;
        self.stamp(&fs::fstat(&dir)?)?;
        self.walk(&dir, 0, &mut seen, true)?;
        verify()?;
        fs::unlinkat(&parent, name, AtFlags::REMOVEDIR)?;
        fs::fsync(parent)?;
        Ok(())
    }
}

fn recover(state: &Path, only: Option<&Path>) -> crate::CoreResult<usize> {
    let Some(store) = optional(child_dir(&root_dir(state)?, STORE))? else {
        return Ok(0);
    };
    let mut removed = 0;
    for record in filenames(&store)? {
        let Some(name) = record.strip_suffix(".json") else {
            continue;
        };
        if name
            .strip_prefix(".amplefile-copy-")
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .is_none()
        {
            continue;
        }
        let Ok(note) = json_at::<Note>(&store, &record, 64 * 1024) else {
            continue;
        };
        if only.is_some_and(|p| p != note.parent) || note.reclaim(name).is_err() {
            continue;
        }
        fs::unlinkat(&store, record.as_str(), AtFlags::empty())?;
        removed += 1;
    }
    if removed > 0 {
        fs::fsync(&store)?;
    }
    Ok(removed)
}

/// Inspect only app-recorded private stages. Missing disks and modified
/// contents stay untouched. The original action is never retried.
#[cfg(target_os = "macos")]
pub fn recover_interrupted_copies(state: &Path) -> crate::CoreResult<usize> {
    recover(state, None)
}
