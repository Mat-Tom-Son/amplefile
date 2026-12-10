use super::entries::{Stage, check_parent, fingerprint};
use super::*;
use rustix::fs::Mode;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{CStr, CString},
    io::Write,
};
use xattr::FileExt;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoredCheckpoint {
    pub restored: bool,
    pub checkpoint_id: String,
    pub safety_checkpoint_id: String,
    pub restored_files: Vec<String>,
    pub deleted_files: Vec<String>,
    pub moved_entries: Vec<Value>,
    pub unchanged_files: u64,
    pub skipped_large_files: Vec<String>,
}

fn covers(root: &str, p: &str) -> bool {
    Path::new(p).starts_with(root)
}
fn collapsed(paths: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut sorted: Vec<_> = paths.into_iter().collect();
    sorted.sort();
    let mut result: Vec<String> = vec![];
    for path in sorted {
        if !result.iter().any(|p| covers(p, &path)) {
            result.push(path);
        }
    }
    result
}
fn file_kind(scope: &Scope, path: &Path) -> crate::CoreResult<Option<DiskType>> {
    let Some((dir, name)) = optional(scope.parent(path))? else {
        return Ok(None);
    };
    match fs::statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
        Ok(s) => Ok(Some(DiskType::from_raw_mode(s.st_mode))),
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn current_stamp(scope: &Scope, path: &str) -> crate::CoreResult<Vec<u8>> {
    let (dir, name) = scope.parent(Path::new(path))?;
    fingerprint(&dir, &CString::new(name)?)
}
fn check_ownership(scope: &Scope, path: &str, whole: bool) -> crate::CoreResult<()> {
    let path = Path::new(path);
    relative(path)?;
    if scope
        .nested
        .iter()
        .any(|nested| path.starts_with(nested) || whole && nested.starts_with(path))
    {
        return Err(invalid(&format!(
            "Restore refused: {} belongs to or contains another registered Connected Folder. No files were changed.",
            path.display()
        )).into());
    }
    scope.check_read_path(path)?;
    if file_kind(scope, path)? == Some(DiskType::Directory) {
        let (dir, name) = scope.parent(path)?;
        scope.assert_own_dir(&child_dir(&dir, &name)?)?;
    }
    Ok(())
}

pub(super) fn targeted(
    scope: &Scope,
    history: &OwnedFd,
    path: &str,
    capture: &mut Capture,
) -> crate::CoreResult<()> {
    capture_target(scope, Some(history), path, capture, false)
}

pub(super) fn capture_deletion(
    scope: &Scope,
    history: &OwnedFd,
    path: &str,
    capture: &mut Capture,
) -> crate::CoreResult<()> {
    capture_target(scope, Some(history), path, capture, true)
}

/// A byte-only checkpoint cannot replace a file's access policy or its links.
pub(super) fn deletion_metadata_is_plain(
    scope: &Scope,
    item: &File,
    mode: u32,
) -> crate::CoreResult<bool> {
    let info = item.metadata()?;
    if info.mode() & 0o7777 != mode
        || info.uid() != rustix::process::geteuid().as_raw()
        || info.gid() != rustix::process::getegid().as_raw()
        || info.is_file() && info.nlink() != 1
    {
        return Ok(false);
    }
    let attributes = match item.list_xattr() {
        Ok(attributes) => attributes,
        Err(error) if error.kind() == io::ErrorKind::Unsupported => return Ok(true),
        Err(error) => return Err(error.into()),
    };
    for name in attributes {
        // The ordinary inherited label is recreated by the filesystem.
        if name != "security.selinux" {
            return Ok(false);
        }
        let root = File::from(rustix::io::dup(&scope.root)?);
        if item.get_xattr(&name)? != root.get_xattr(&name)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn capture_target(
    scope: &Scope,
    history: Option<&OwnedFd>,
    path: &str,
    capture: &mut Capture,
    deleting: bool,
) -> crate::CoreResult<()> {
    let absolute = Path::new(path);
    if absolute
        .components()
        .any(|c| c.as_os_str().to_str().is_some_and(excluded))
        || scope.contains(absolute).is_err()
        || absolute
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(office_lock)
    {
        capture.skip(path, 0, "excluded");
        return Ok(());
    }
    let (dir, name) = scope.parent(absolute)?;
    let info = fs::statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
    match DiskType::from_raw_mode(info.st_mode) {
        DiskType::Symlink => capture.skip(path, 0, "symbolic_link"),
        DiskType::RegularFile => {
            if info.st_size as u64 > limit() {
                capture.skip(path, info.st_size as u64, "too_large");
                return Ok(());
            }
            #[cfg(target_os = "macos")]
            if info.st_flags & 0x40000000 != 0 {
                capture.skip(path, info.st_size as u64, "not_downloaded");
                return Ok(());
            }
            if deleting {
                match file_at(&dir, &name)
                    .and_then(|file| deletion_metadata_is_plain(scope, &file, 0o644))
                {
                    Ok(true) => {}
                    Ok(false) => {
                        capture.skip(path, info.st_size as u64, "excluded");
                        return Ok(());
                    }
                    Err(_) => {
                        capture.skip(path, info.st_size as u64, "unreadable");
                        return Ok(());
                    }
                }
            }
            let captured = if let Some(history) = history {
                capture_file(history, &dir, &name, path).map(|(record, _)| record)
            } else {
                inspect_file(&dir, &name, path)
            };
            match captured {
                Ok(f) => capture.files.push(f),
                Err(_) => capture.skip(path, info.st_size as u64, "unreadable"),
            }
        }
        DiskType::Directory => {
            let child = match child_dir(&dir, &name) {
                Ok(child) => child,
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    capture.skip_unreadable_subtree(path);
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            if !crate::portable::same_mount(&scope.root, &child)? {
                return Err(invalid("A mounted folder cannot be withdrawn by a restore.").into());
            }
            scope.assert_own_dir(&child)?;
            if deleting {
                let item = File::from(rustix::io::dup(&child)?);
                match deletion_metadata_is_plain(scope, &item, 0o755) {
                    Ok(true) => {}
                    Ok(false) => {
                        capture.skip(path, 0, "excluded");
                        return Ok(());
                    }
                    Err(_) => {
                        capture.skip_unreadable_subtree(path);
                        return Ok(());
                    }
                }
            }
            capture.dirs.push(path.into());
            if absolute.components().count() > 256 {
                return Err(invalid("A directory is too deep to restore safely.").into());
            }
            for e in fs::Dir::read_from(&child)? {
                let e = e?;
                let raw_name = e.file_name();
                let Some(n) = raw_name.to_str().ok().filter(|name| !name.contains('\\')) else {
                    let display = absolute.join(raw_name.to_string_lossy().as_ref());
                    capture.skip_unreadable_subtree(&display.to_string_lossy());
                    continue;
                };
                if matches!(n, "." | "..") {
                    continue;
                }
                let sub = absolute.join(n);
                capture_target(scope, history, path_text(&sub)?, capture, deleting)?;
            }
        }
        _ => capture.skip(path, 0, "excluded"),
    }
    Ok(())
}

struct Affected {
    capture: Capture,
    roots: Vec<String>,
    delete: Vec<String>,
    inverse: Vec<Value>,
}
fn safety(
    scope: &Scope,
    history: Option<&OwnedFd>,
    cp: &Checkpoint,
) -> crate::CoreResult<Affected> {
    let mut capture = Capture::default();
    let mut roots = vec![];
    let mut delete = vec![];
    if cp.summary.scope == "full" {
        let mut walker = Walker {
            scope,
            history,
            configured: IgnoreRules::new(&read_patterns(
                scope
                    .folder_state
                    .as_ref()
                    .ok_or_else(|| invalid("History is unavailable for this Connected Folder."))?,
                false,
            )?)?,
            git: vec![],
            capture,
            cache: None,
        };
        walker.visit(&scope.root, Path::new(""))?;
        capture = walker.capture;
    } else {
        for path in collapsed(
            cp.capture_roots
                .iter()
                .chain(&cp.delete_on_restore)
                .cloned()
                .chain(cp.files.iter().map(|f| f.path.clone()))
                .chain(cp.directories.iter().cloned()),
        ) {
            if file_kind(scope, Path::new(&path))?.is_some() {
                capture_target(scope, history, &path, &mut capture, false)?;
                roots.push(path);
            } else {
                delete.push(path);
            }
        }
    }
    let mut inverse = vec![];
    for m in cp.moves_on_restore.iter().rev() {
        inverse.push(json!({"fromPath":m["toPath"],"toPath":m["fromPath"]}));
    }
    Ok(Affected {
        capture,
        roots,
        delete,
        inverse,
    })
}

fn scoped_move(
    state: &Path,
    scope: &Scope,
    from: &str,
    to: &str,
) -> crate::CoreResult<Option<Vec<u8>>> {
    let (a, old) = scope.parent(Path::new(from))?;
    let (b, new) = scope.parent(Path::new(to))?;
    let locations = || {
        check_parent(scope, &a, Path::new(from), &scope.id)?;
        check_parent(scope, &b, Path::new(to), &scope.id).map_err(io::Error::from)
    };
    let first = fs::statat(&a, old.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
    let old = CString::new(old).map_err(io::Error::other)?;
    let new = CString::new(new).map_err(io::Error::other)?;
    let result = entries::move_checked(
        state,
        &a,
        &old,
        &b,
        &new,
        || {
            locations()?;
            let seen = fs::statat(&a, old.as_c_str(), AtFlags::SYMLINK_NOFOLLOW)?;
            if (seen.st_dev, seen.st_ino) != (first.st_dev, first.st_ino) {
                return Err(invalid("The source changed before restore."));
            }
            Ok(())
        },
        locations,
    )?;
    if !result.original_removed {
        return Err(crate::CoreError::failure(format!(
            "The copy is in place. A complete source removal could not be verified. {}",
            result.note.unwrap_or_default()
        )));
    }
    Ok(result.landed_stamp)
}

enum Effect {
    Moved {
        from: String,
        to: String,
        stamp: Vec<u8>,
    },
    Withdrawn {
        path: String,
        slot: String,
        stamp: Vec<u8>,
    },
    Created {
        path: String,
        dev: u64,
        ino: u64,
        folder: bool,
        stamp: Option<Vec<u8>>,
    },
}
struct Changes<'a> {
    state: &'a Path,
    scope: &'a Scope,
    stage: Stage,
    effects: Vec<Effect>,
    new_directory_mode: Mode,
}
impl Changes<'_> {
    fn mkdirs(&mut self, path: &Path) -> crate::CoreResult<()> {
        let mut accumulated = PathBuf::new();
        for component in path.components() {
            accumulated.push(component);
            let text = path_text(&accumulated)?;
            match file_kind(self.scope, &accumulated)? {
                Some(DiskType::Directory) => {
                    check_ownership(self.scope, text, false)?;
                }
                None => {
                    let (dir, name) = self.scope.parent(&accumulated)?;
                    check_parent(self.scope, &dir, &accumulated, &self.scope.id)?;
                    fs::mkdirat(&dir, name.as_str(), self.new_directory_mode)?;
                    self.record_created(text, &dir, &name, true)?;
                }
                _ => {
                    return Err(
                        invalid("A restore folder path is occupied by another item.").into(),
                    );
                }
            }
        }
        Ok(())
    }
    fn record_created(
        &mut self,
        path: &str,
        dir: &OwnedFd,
        name: &str,
        folder: bool,
    ) -> crate::CoreResult<()> {
        let info = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        self.effects.push(Effect::Created {
            path: path.into(),
            dev: crate::portable::device(&info),
            ino: info.st_ino,
            folder,
            stamp: if folder {
                None
            } else {
                Some(current_stamp(self.scope, path)?)
            },
        });
        fs::fsync(dir)?;
        Ok(())
    }
    fn withdraw(&mut self, path: &str, stamp: &[u8]) -> crate::CoreResult<()> {
        let (dir, name) = self.scope.parent(Path::new(path))?;
        let slot = format!("withdrawn-{}", self.effects.len());
        atomic_json(
            &self.stage.dir,
            &format!("{slot}.json"),
            &json!({"originalPath": path}),
            false,
        )?;
        self.rename_into_stage(
            &dir,
            path,
            &CString::new(name)?,
            &CString::new(slot.as_str())?,
            stamp,
        )?;
        self.effects.push(Effect::Withdrawn {
            path: path.into(),
            slot: slot.clone(),
            stamp: stamp.to_vec(),
        });
        self.stage.preserve = true;
        if fingerprint(&self.stage.dir, &CString::new(slot)?)? != stamp {
            return Err(invalid("An item changed during restore.").into());
        }
        fs::fsync(&dir)?;
        fs::fsync(&self.stage.dir)?;
        #[cfg(test)]
        super::restore_recovery::crash_after_withdrawal();
        Ok(())
    }
    fn rename_into_stage(
        &self,
        dir: &OwnedFd,
        path: &str,
        name: &CStr,
        slot: &CStr,
        stamp: &[u8],
    ) -> crate::CoreResult<()> {
        let check = || {
            check_parent(self.scope, dir, Path::new(path), &self.scope.id)?;
            if fingerprint(dir, name)? != stamp {
                return Err(invalid(
                    "An item changed after the safety checkpoint was prepared.",
                ));
            }
            Ok(())
        };
        check()?;
        rename_exclusive(self.state, dir, name, &self.stage.dir, slot, || {
            self.stage.verify_location()?;
            check()
        })
    }

    fn rename_from_stage(
        &self,
        dir: &OwnedFd,
        path: &str,
        name: &CStr,
        slot: &CStr,
        stamp: &[u8],
    ) -> crate::CoreResult<()> {
        let check = || {
            check_parent(self.scope, dir, Path::new(path), &self.scope.id)?;
            if fingerprint(&self.stage.dir, slot)? != stamp {
                return Err(invalid("A staged item changed during restore."));
            }
            Ok(())
        };
        check()?;
        rename_exclusive(self.state, &self.stage.dir, slot, dir, name, || {
            self.stage.verify_location()?;
            check()
        })
    }

    fn publish(&mut self, path: &str, slot: &str) -> crate::CoreResult<()> {
        let (dir, name) = self.scope.parent(Path::new(path))?;
        let slot = CString::new(slot)?;
        let stamp = fingerprint(&self.stage.dir, &slot)?;
        self.rename_from_stage(&dir, path, &CString::new(name.as_str())?, &slot, &stamp)?;
        self.record_created(path, &dir, &name, false)
    }
    fn moved(&mut self, from: &str, to: &str, stamp: &[u8]) -> crate::CoreResult<()> {
        if current_stamp(self.scope, from)? != stamp {
            return Err(invalid("An item changed before its move.").into());
        }
        self.mkdirs(
            Path::new(to)
                .parent()
                .ok_or_else(|| invalid("Invalid restore destination."))?,
        )?;
        let expected =
            scoped_move(self.state, self.scope, from, to)?.unwrap_or_else(|| stamp.to_vec());
        self.effects.push(Effect::Moved {
            from: from.into(),
            to: to.into(),
            stamp: expected.clone(),
        });
        if current_stamp(self.scope, to)? != expected {
            return Err(invalid("An item changed during its move.").into());
        }
        let (a, _) = self.scope.parent(Path::new(from))?;
        let (b, _) = self.scope.parent(Path::new(to))?;
        fs::fsync(a)?;
        fs::fsync(b)?;
        Ok(())
    }
    fn rollback(&mut self) -> crate::CoreResult<()> {
        self.stage.preserve = true;
        for effect in self.effects.iter().rev() {
            match effect {
                Effect::Moved { from, to, stamp } => {
                    if current_stamp(self.scope, to)? != *stamp {
                        return Err(invalid("A moved item changed during rollback.").into());
                    }
                    scoped_move(self.state, self.scope, to, from)?;
                }
                Effect::Withdrawn { path, slot, stamp } => {
                    let (dir, name) = self.scope.parent(Path::new(path))?;
                    self.rename_from_stage(
                        &dir,
                        path,
                        &CString::new(name)?,
                        &CString::new(slot.as_str())?,
                        stamp,
                    )?;
                    fs::fsync(dir)?;
                }
                Effect::Created {
                    path,
                    dev,
                    ino,
                    folder,
                    stamp,
                } => {
                    let (dir, name) = self.scope.parent(Path::new(path))?;
                    let info = fs::statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
                    if crate::portable::device(&info) != *dev || info.st_ino != *ino {
                        return Err(invalid("A restored item changed during rollback.").into());
                    }
                    if let Some(stamp) = stamp
                        && current_stamp(self.scope, path)? != *stamp
                    {
                        return Err(invalid("A restored file was edited during rollback.").into());
                    }
                    // Keep a changed file intact; moving to private staging
                    // also avoids removing a replacement at this name.
                    if *folder {
                        fs::unlinkat(&dir, name.as_str(), AtFlags::REMOVEDIR)?;
                    } else {
                        let slot = CString::new(format!("rollback-{}", uuid::Uuid::new_v4()))?;
                        let stamp = stamp.as_deref().ok_or_else(|| {
                            invalid("The restored file has no record for rollback.")
                        })?;
                        self.rename_into_stage(&dir, path, &CString::new(name)?, &slot, stamp)?;
                    }
                    fs::fsync(dir)?;
                }
            }
        }
        self.stage.preserve = false;
        Ok(())
    }
}

pub(super) fn prepare_file(
    history: &OwnedFd,
    stage: &OwnedFd,
    slot: &str,
    f: &RecordedFile,
    mode: u32,
) -> crate::CoreResult<()> {
    if !valid_hash(&f.hash_sha256) {
        return Err(invalid("Invalid History object digest.").into());
    }
    let mut file = object(history, &f.hash_sha256)?;
    if file.metadata()?.len() != f.size_bytes {
        return Err(invalid("Invalid History object size.").into());
    }
    let mut output = File::from(fs::openat(
        stage,
        slot,
        fs::OFlags::CREATE | fs::OFlags::EXCL | fs::OFlags::CLOEXEC | fs::OFlags::WRONLY,
        Mode::from_raw_mode(0o600),
    )?);
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    let mut bytes = 0u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > f.size_bytes {
            return Err(invalid("History object changed while opening it.").into());
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
    }
    if bytes != f.size_bytes || format!("{:x}", hash.finalize()) != f.hash_sha256 {
        return Err(invalid("History object failed its integrity check.").into());
    }
    output.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))?;
    output.sync_all()?;
    Ok(())
}

/// A window inverse is bound to the on-disk results of that particular action.
/// Multi-point operations refresh later pins after each successful component.
#[derive(Clone, Debug)]
pub struct CheckpointGuard {
    id: String,
    folder_root: (u64, u64),
    full: Option<([u8; 32], usize)>,
    roots: BTreeMap<String, Option<Vec<u8>>>,
    recovery_roots: Vec<String>,
}
impl CheckpointGuard {
    /// Exact path evidence from a targeted restore. Full-folder checkpoints
    /// do not authorize rebinding a previously observed filesystem identity.
    pub fn observed(&self, relative: &Path) -> Option<Option<&[u8]>> {
        self.roots.get(relative.to_str()?).map(|s| s.as_deref())
    }
    pub fn present_roots(&self) -> impl Iterator<Item = (&Path, &[u8])> {
        self.roots
            .iter()
            .filter_map(|(p, stamp)| Some((Path::new(p), stamp.as_deref()?)))
    }
    pub fn replace_exact(&mut self, relative: &Path, before: &[u8], after: &[u8]) {
        if let Some(Some(pin)) = relative.to_str().and_then(|p| self.roots.get_mut(p))
            && pin.as_slice() == before
        {
            *pin = after.to_vec();
        }
    }
    pub fn carry_result(&mut self, actual: &Self) {
        if self.folder_root == actual.folder_root {
            for (path, stamp) in &actual.roots {
                if let Some(current) = self.roots.get_mut(path) {
                    current.clone_from(stamp);
                }
            }
        }
    }
    pub fn mark_removed(&mut self, relative: &Path) {
        if let Some(stamp) = relative.to_str().and_then(|key| self.roots.get_mut(key)) {
            *stamp = None;
        }
    }
}
fn full_digest(capture: &Capture) -> ([u8; 32], usize) {
    let mut files: Vec<_> = capture
        .files
        .iter()
        .map(|f| (&f.path, &f.hash_sha256))
        .collect();
    files.sort_unstable();
    let mut hash = Sha256::new();
    for (path, digest) in &files {
        hash.update(path.as_bytes());
        hash.update([0]);
        hash.update(digest.as_bytes());
    }
    let mut dirs: Vec<_> = capture.dirs.iter().collect();
    dirs.sort();
    for d in dirs {
        hash.update([1]);
        hash.update(d.as_bytes());
        hash.update([0]);
    }
    (hash.finalize().into(), files.len())
}
fn pins(scope: &Scope, cp: &Checkpoint) -> crate::CoreResult<BTreeMap<String, Option<Vec<u8>>>> {
    if cp.summary.scope != "targeted" {
        return Err(invalid("A window change needs a targeted restore point.").into());
    }
    let mut roots: Vec<String> = cp
        .capture_roots
        .iter()
        .chain(&cp.delete_on_restore)
        .chain(&cp.directories)
        .cloned()
        .collect();
    roots.extend(cp.files.iter().map(|f| f.path.clone()));
    for m in &cp.moves_on_restore {
        for key in ["fromPath", "toPath"] {
            roots.push(
                m[key]
                    .as_str()
                    .ok_or_else(|| invalid("Invalid checkpoint move."))?
                    .to_owned(),
            );
        }
    }
    let mut result = BTreeMap::new();
    for path in collapsed(roots) {
        check_ownership(scope, &path, true)?;
        let stamp = if file_kind(scope, Path::new(&path))?.is_some() {
            let (dir, name) = scope.parent(Path::new(&path))?;
            Some(super::entries::bounded_fingerprint(
                &dir,
                &CString::new(name)?,
                200_000,
            )?)
        } else {
            None
        };
        result.insert(path, stamp);
    }
    Ok(result)
}
pub fn checkpoint_guard(
    state: &Path,
    f: &ConnectedFolder,
    id: &str,
) -> crate::CoreResult<CheckpointGuard> {
    checkpoint_guard_except_recovery(state, f, id, Vec::new())
}

/// Window Undo restores these rows separately from Recently Deleted. Limit
/// the History inverse to rows whose contents History alone can restore.
pub fn checkpoint_guard_except_recovery(
    state: &Path,
    f: &ConnectedFolder,
    id: &str,
    recovery_roots: Vec<String>,
) -> crate::CoreResult<CheckpointGuard> {
    let scope = Scope::new(state, f, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    fs::flock(&history, FlockOperation::LockShared)?;
    let mut cp = checkpoints(&history)?
        .into_iter()
        .find(|c| c.summary.checkpoint_id == id)
        .ok_or_else(|| invalid("Restore point not found."))?;
    exclude_recovery_roots(&mut cp, &recovery_roots)?;
    let st = fs::fstat(&scope.root)?;
    let (roots, full) = if cp.summary.scope == "full" {
        (
            BTreeMap::new(),
            Some(full_digest(&safety(&scope, None, &cp)?.capture)),
        )
    } else {
        (pins(&scope, &cp)?, None)
    };
    Ok(CheckpointGuard {
        id: id.into(),
        folder_root: (crate::portable::device(&st), st.st_ino),
        roots,
        full,
        recovery_roots,
    })
}
pub fn restore_guarded_checkpoint(
    state: &Path,
    f: &ConnectedFolder,
    guard: &CheckpointGuard,
) -> crate::CoreResult<RestoredCheckpoint> {
    let scope = Scope::new(state, f, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let mut cp = checkpoints(&history)?
        .into_iter()
        .find(|c| c.summary.checkpoint_id == guard.id)
        .ok_or_else(|| invalid("Restore point not found."))?;
    exclude_recovery_roots(&mut cp, &guard.recovery_roots)?;
    apply_checkpoint(state, &scope, &history, &cp, None, Some(guard))
}

fn exclude_recovery_roots(cp: &mut Checkpoint, roots: &[String]) -> crate::CoreResult<()> {
    if roots.is_empty() {
        return Ok(());
    }
    if cp.summary.reason != "pre_delete"
        || cp.summary.scope != "targeted"
        || roots.iter().any(|path| !cp.capture_roots.contains(path))
    {
        return Err(
            invalid("The Recently Deleted rows do not belong to this restore point.").into(),
        );
    }
    let retained = |path: &str| !roots.iter().any(|root| covers(root, path));
    cp.capture_roots.retain(|path| retained(path));
    cp.files.retain(|file| retained(&file.path));
    cp.directories.retain(|path| retained(path));
    cp.skipped_files.retain(|file| retained(&file.path));
    Ok(())
}

/// Restore under a caller-held active-work reservation. Verify every source
/// blob and capture recoverable current content before publishing any change.
pub fn restore_checkpoint(
    state: &Path,
    folder: &ConnectedFolder,
    id: &str,
) -> crate::CoreResult<RestoredCheckpoint> {
    let scope = Scope::new(state, folder, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let cp = checkpoints(&history)?
        .into_iter()
        .find(|cp| cp.summary.checkpoint_id == id)
        .ok_or_else(|| invalid("Checkpoint not found."))?;
    apply_checkpoint(state, &scope, &history, &cp, None, None)
}

fn validate_restore_paths<'a>(
    scope: &Scope,
    cp: &'a Checkpoint,
) -> crate::CoreResult<BTreeSet<&'a str>> {
    if !matches!(cp.summary.scope.as_str(), "full" | "targeted") {
        return Err(invalid("Invalid checkpoint scope.").into());
    }
    let mut files = BTreeSet::new();
    for f in &cp.files {
        check_ownership(scope, &f.path, false)?;
        if !files.insert(f.path.as_str()) || !valid_hash(&f.hash_sha256) {
            return Err(invalid("Damaged checkpoint file table.").into());
        }
    }
    for d in &cp.directories {
        check_ownership(scope, d, false)?;
    }
    for p in cp.delete_on_restore.iter().chain(&cp.capture_roots) {
        check_ownership(scope, p, true)?;
    }
    for m in &cp.moves_on_restore {
        let from = m["fromPath"]
            .as_str()
            .ok_or_else(|| invalid("Invalid checkpoint move."))?;
        let to = m["toPath"]
            .as_str()
            .ok_or_else(|| invalid("Invalid checkpoint move."))?;
        check_ownership(scope, from, true)?;
        check_ownership(scope, to, true)?;
        if file_kind(scope, Path::new(to))?.is_some() {
            return Err(crate::CoreError::with_kind(
                io::ErrorKind::AlreadyExists,
                "The undo destination already exists.",
            ));
        }
        if file_kind(scope, Path::new(from))?.is_none() {
            return Err(invalid(&format!(
                "Cannot undo move because {from} no longer exists."
            ))
            .into());
        }
    }
    Ok(files)
}

fn assert_restore_coverage(cp: &Checkpoint, capture: &Capture) -> crate::CoreResult<()> {
    let uncovered = capture
        .skipped
        .iter()
        .filter(|skip| {
            cp.files.iter().any(|f| covers(&skip.path, &f.path))
                || cp
                    .delete_on_restore
                    .iter()
                    .any(|p| covers(p, &skip.path) || covers(&skip.path, p))
        })
        .take(5)
        .map(|skip| format!("{} ({})", skip.path, skip.reason))
        .collect::<Vec<_>>();
    if !uncovered.is_empty() {
        return Err(invalid(&format!(
            "Restore refused: current content cannot be recovered: {}. No files were changed.",
            uncovered.join(", ")
        ))
        .into());
    }
    Ok(())
}

fn restore_removals(
    scope: &Scope,
    cp: &Checkpoint,
    files: &BTreeSet<&str>,
    current: &mut BTreeMap<String, String>,
) -> crate::CoreResult<Vec<String>> {
    let full = cp.summary.scope == "full";
    // A case-insensitive volume can spell a saved file differently now. If
    // the saved spelling still opens the same inode, both names refer to the
    // one entry. An actual extra hardlink on a case-sensitive disk stays distinct.
    let mut aliases = HashSet::new();
    if full {
        let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for name in current.keys() {
            by_name.entry(folded(name)).or_default().push(name.clone());
        }
        let physical = |path: &str| -> Option<(u64, u64)> {
            let (dir, n) = scope.parent(Path::new(path)).ok()?;
            let s = fs::statat(&dir, n.as_str(), AtFlags::SYMLINK_NOFOLLOW).ok()?;
            Some((crate::portable::device(&s), s.st_ino))
        };
        for f in &cp.files {
            if !current.contains_key(&f.path)
                && let Some(candidates) = by_name.get(&folded(&f.path))
                && let Some(saved) = physical(&f.path)
                && let Some(name) = candidates.iter().find(|p| physical(p) == Some(saved))
            {
                aliases.insert(name.clone());
                current.insert(f.path.clone(), current[name].clone());
            }
        }
    }
    let mut deletes = cp.delete_on_restore.clone();
    if full {
        for p in current.keys() {
            if !aliases.contains(p)
                && !files.contains(p.as_str())
                && !cp.skipped_files.iter().any(|s| covers(&s.path, p))
            {
                check_ownership(scope, p, true)?;
                deletes.push(p.clone());
            }
        }
    }
    Ok(collapsed(deletes))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreview {
    pub checkpoint_id: String,
    pub scope: String,
    pub restore_files: Vec<String>,
    pub remove_paths: Vec<String>,
    pub moves: Vec<Value>,
    pub excluded_paths: Vec<String>,
    pub uncovered_paths: Vec<String>,
    pub conflicts: Vec<String>,
}

/// Read the same saved and live file sets used by restore. Preview never
/// publishes History objects or stages any change to the folder.
pub fn preview_checkpoint_restore(
    state: &Path,
    folder: &ConnectedFolder,
    id: &str,
) -> crate::CoreResult<RestorePreview> {
    let scope = Scope::open(state, folder, false, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    fs::flock(&history, FlockOperation::LockShared)?;
    let cp = checkpoints(&history)?
        .into_iter()
        .find(|checkpoint| checkpoint.summary.checkpoint_id == id)
        .ok_or_else(|| invalid("Restore point not found."))?;
    let mut result = RestorePreview {
        checkpoint_id: id.into(),
        scope: cp.summary.scope.clone(),
        restore_files: vec![],
        remove_paths: vec![],
        moves: vec![],
        excluded_paths: vec![],
        uncovered_paths: vec![],
        conflicts: vec![],
    };
    let preflight = (|| {
        let files = validate_restore_paths(&scope, &cp)?;
        for file in &cp.files {
            if !cp
                .delete_on_restore
                .iter()
                .any(|path| covers(path, &file.path))
                && file_kind(&scope, Path::new(&file.path))? == Some(DiskType::Directory)
            {
                return Err(invalid(&format!(
                    "Cannot restore file over folder: {}",
                    file.path
                )));
            }
        }
        Ok(files)
    })();
    let files = match preflight {
        Ok(files) => files,
        Err(error) => {
            result.conflicts.push(error.to_string());
            return Ok(result);
        }
    };
    let capture = safety(&scope, None, &cp)?.capture;
    if let Err(error) = assert_restore_coverage(&cp, &capture) {
        result.conflicts.push(error.to_string());
    }
    let mut current = capture
        .files
        .into_iter()
        .map(|file| (file.path, file.hash_sha256))
        .collect();
    let removes = restore_removals(&scope, &cp, &files, &mut current)?;
    for path in removes {
        if file_kind(&scope, Path::new(&path))?.is_some() {
            result.remove_paths.push(path);
        }
    }
    for file in &cp.files {
        if current.get(&file.path) != Some(&file.hash_sha256)
            || result
                .remove_paths
                .iter()
                .any(|path| covers(path, &file.path))
        {
            result.restore_files.push(file.path.clone());
        }
    }
    result.moves = cp.moves_on_restore;
    result.excluded_paths = cp.skipped_files.into_iter().map(|file| file.path).collect();
    result.uncovered_paths = capture.skipped.into_iter().map(|file| file.path).collect();
    Ok(result)
}

fn apply_checkpoint(
    state: &Path,
    scope: &Scope,
    history: &OwnedFd,
    cp: &Checkpoint,
    expected: Option<&BTreeMap<String, Option<String>>>,
    window_guard: Option<&CheckpointGuard>,
) -> crate::CoreResult<RestoredCheckpoint> {
    let files = validate_restore_paths(scope, cp)?;
    let full = cp.summary.scope == "full";
    let id = cp.summary.checkpoint_id.as_str();
    let mut stamps = BTreeMap::new();
    for m in &cp.moves_on_restore {
        let from = m["fromPath"]
            .as_str()
            .ok_or_else(|| invalid("Invalid checkpoint move."))?;
        stamps.insert(from.to_owned(), current_stamp(scope, from)?);
    }
    for p in cp
        .files
        .iter()
        .map(|f| &f.path)
        .chain(&cp.delete_on_restore)
    {
        if file_kind(scope, Path::new(p))?.is_some() {
            stamps.insert(p.clone(), current_stamp(scope, p)?);
        }
    }
    let root = fs::fstat(&scope.root)?;
    if let Some(guard) = window_guard
        && (guard.folder_root != (crate::portable::device(&root), root.st_ino)
            || (guard.full.is_none() && pins(scope, cp)? != guard.roots))
    {
        return Err(
            invalid("The items changed after this operation. They were left in place.").into(),
        );
    }
    let affected = safety(scope, Some(history), cp)?;
    if let Some(expected) = window_guard.and_then(|g| g.full)
        && expected != full_digest(&affected.capture)
    {
        return Err(invalid(
            "The folder changed after this restore. Its newer contents were left in place.",
        )
        .into());
    }
    assert_restore_coverage(cp, &affected.capture)?;
    let mut current: BTreeMap<_, _> = affected
        .capture
        .files
        .iter()
        .map(|f| (f.path.clone(), f.hash_sha256.clone()))
        .collect();
    if let Some(expected) = expected {
        for (path, hash) in expected {
            let kind = file_kind(scope, Path::new(path))?;
            let matches = match hash {
                Some(hash) => {
                    kind == Some(DiskType::RegularFile) && current.get(path) == Some(hash)
                }
                None => kind.is_none(),
            };
            if !matches {
                return Err(crate::CoreError::failure(format!(
                    "{} changed again before undo.",
                    path
                )));
            }
        }
    }
    let deletes = restore_removals(scope, cp, &files, &mut current)?;
    for path in &deletes {
        if !stamps.contains_key(path) && file_kind(scope, Path::new(path))?.is_some() {
            stamps.insert(path.clone(), current_stamp(scope, path)?);
        }
    }
    // Rollback relies on renaming the live inode back into place. Use
    // machine-local staging when it shares the content mount, and keep the
    // rollback on that mount when History is on another filesystem.
    let (stage, stage_parent) = if full && crate::portable::same_mount(&scope.root, history)? {
        let parent = ensure_dir_at(history, "restore-staging")?;
        let path = state
            .join("state/connected-folders")
            .join(state_key(&scope.path))
            .join("history/restore-staging");
        if crate::portable::same_mount(&scope.root, &parent)? {
            (Stage::new(&parent)?, path)
        } else {
            (Stage::new(&scope.root)?, scope.path.clone())
        }
    } else {
        (Stage::new(&scope.root)?, scope.path.clone())
    };
    super::restore_recovery::mark(&stage, &scope.id)?;
    let mut changes = Changes {
        state,
        scope,
        stage,
        effects: vec![],
        new_directory_mode: Mode::from_raw_mode(if cp.summary.reason == "pre_delete" {
            0o700
        } else {
            0o777
        }),
    };
    let mut writes = Vec::new();
    let mut unchanged = 0;
    for (index, f) in cp.files.iter().enumerate() {
        let will_remove = deletes.iter().any(|p| covers(p, &f.path));
        if !will_remove && current.get(&f.path) == Some(&f.hash_sha256) {
            unchanged += 1;
            continue;
        }
        let kind = file_kind(scope, Path::new(&f.path))?;
        if !will_remove && kind.is_some_and(|k| k != DiskType::RegularFile) {
            let message = if kind == Some(DiskType::Directory) {
                format!("Cannot restore file over folder: {}", f.path)
            } else {
                format!(
                    "Cannot restore file over a non-regular item: {}. No files were changed.",
                    f.path
                )
            };
            return Err(invalid(&message).into());
        }
        let mode = if cp.summary.reason == "pre_delete" {
            // A previous preview may have deleted a private file with only
            // its bytes recorded. Its original permissions are unknowable.
            0o600
        } else if kind == Some(DiskType::RegularFile) {
            let (p, name) = scope.parent(Path::new(&f.path))?;
            file_at(&p, &name)?.metadata()?.mode()
        } else {
            0o644
        };
        let slot = format!("file-{index}");
        prepare_file(history, &changes.stage.dir, &slot, f, mode)?;
        writes.push((&f.path, slot));
    }
    let safety_label = if expected.is_some() {
        "Before undoing the Worker’s changes".into()
    } else {
        format!("Before restoring {id}")
    };
    let safe = persist(
        scope,
        history,
        affected.capture,
        Plan {
            kind: &cp.summary.scope,
            reason: "pre_restore",
            label: Some(&safety_label),
            roots: affected.roots,
            delete: affected.delete,
            moves: affected.inverse,
        },
    )?;
    let mut result = RestoredCheckpoint {
        restored: true,
        checkpoint_id: id.into(),
        safety_checkpoint_id: safe.checkpoint.checkpoint_id,
        restored_files: vec![],
        deleted_files: vec![],
        moved_entries: vec![],
        unchanged_files: unchanged,
        skipped_large_files: cp.skipped_large_files.clone(),
    };
    let apply = (|| -> io::Result<()> {
        for m in &cp.moves_on_restore {
            let from = m["fromPath"]
                .as_str()
                .ok_or_else(|| invalid("Invalid restore move source."))?;
            let to = m["toPath"]
                .as_str()
                .ok_or_else(|| invalid("Invalid restore move destination."))?;
            changes.moved(from, to, &stamps[from])?;
            result.moved_entries.push(m.clone());
        }
        for path in &deletes {
            if let Some(stamp) = stamps.get(path) {
                changes.withdraw(path, stamp)?;
                result.deleted_files.push(path.clone());
            } else if file_kind(scope, Path::new(path))?.is_some() {
                return Err(invalid("A new item appeared before restore."));
            }
        }
        for directory in &cp.directories {
            changes.mkdirs(Path::new(directory))?;
        }
        for (path, slot) in &writes {
            changes.mkdirs(
                Path::new(path)
                    .parent()
                    .ok_or_else(|| invalid("Invalid restore path."))?,
            )?;
            if !deletes.iter().any(|p| covers(p, path))
                && let Some(stamp) = stamps.get(*path)
            {
                changes.withdraw(path, stamp)?;
            }
            changes.publish(path, slot)?;
            result.restored_files.push((*path).clone());
        }
        for e in &changes.effects {
            if let Effect::Withdrawn { path, slot, stamp } = e {
                if fingerprint(&changes.stage.dir, &CString::new(slot.as_str())?)? != *stamp {
                    return Err(invalid("An original changed while restore was publishing."));
                }
                if let Some(expected) = current.get(path)
                    && sha(&mut file_at(&changes.stage.dir, slot)?)? != *expected
                {
                    return Err(invalid(
                        "The safety checkpoint and the original no longer agree.",
                    ));
                }
            }
        }
        Ok(())
    })();
    if let Err(error) = apply {
        if let Err(rollback) = changes.rollback() {
            return Err(crate::CoreError::failure(format!(
                "{error}. Rollback needs attention: {rollback}. Original files were retained in {}.",
                stage_parent.join(&changes.stage.name).display()
            )));
        }
        return Err(error.into());
    }
    changes.stage.preserve = false;
    Ok(result)
}

mod turn_undo;
pub use turn_undo::{undo_worker_changes, worker_changes};

#[cfg(all(test, target_os = "linux"))]
#[path = "../../tests/support/noreplace_mount.rs"]
mod noreplace_mount;

#[cfg(all(test, target_os = "linux"))]
mod staging_tests {
    use super::*;

    #[test]
    fn filesystem_without_noreplace_rolls_back_history_without_replacing_a_new_occupant()
    -> io::Result<()> {
        let Some(volume) = noreplace_mount::NoReplaceMount::open()? else {
            return Ok(());
        };
        let profile = tempfile::tempdir()?;
        let folder = tempfile::tempdir_in(volume.path())?;
        let root = folder.path();
        let registered = Registry::connect(profile.path(), root)?;
        let scope = Scope::new(profile.path(), &registered, false)?;
        let stage = Stage::new(&scope.root)?;
        let stage_path = root.join(&stage.name);
        let mut changes = Changes {
            state: profile.path(),
            scope: &scope,
            stage,
            effects: Vec::new(),
            new_directory_mode: Mode::from_raw_mode(0o755),
        };
        std::fs::write(root.join("original"), b"original before restore")?;
        std::fs::write(stage_path.join("stored-a"), b"first saved file")?;
        std::fs::write(stage_path.join("stored-b"), b"second saved file")?;

        let stamp = current_stamp(&scope, "original")?;
        changes.withdraw("original", &stamp)?;
        changes.publish("restored", "stored-a")?;
        assert!(!root.join("original").exists());
        assert_eq!(std::fs::read(root.join("restored"))?, b"first saved file");

        std::fs::write(root.join("late-arrival"), b"keep this")?;
        let conflict = changes.publish("late-arrival", "stored-b").unwrap_err();
        assert_eq!(conflict.kind(), io::ErrorKind::AlreadyExists);
        changes.rollback()?;
        drop(changes);

        assert_eq!(
            std::fs::read(root.join("original"))?,
            b"original before restore"
        );
        assert_eq!(std::fs::read(root.join("late-arrival"))?, b"keep this");
        assert!(!root.join("restored").exists());
        assert!(!stage_path.exists());
        Ok(())
    }
}
