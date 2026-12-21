use super::*;
use crate::error::TransferProblem;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::{
    collections::BTreeMap,
    ffi::{CString, OsString},
};
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedPath {
    pub source: PathBuf,
    pub path: PathBuf,
    pub original_removed: bool,
    pub partly_removed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safety_checkpoint_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retained_original: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
pub(in super::super) struct Transfer {
    pub landed_stamp: Option<Vec<u8>>,
    pub original_removed: bool,
    pub partly_removed: bool,
    pub retained: Option<String>,
    pub note: Option<String>,
}
impl Transfer {
    fn moved() -> Self {
        Self {
            landed_stamp: None,
            original_removed: true,
            partly_removed: false,
            retained: None,
            note: None,
        }
    }
    fn kept(note: impl ToString) -> Self {
        Self {
            landed_stamp: None,
            original_removed: false,
            partly_removed: false,
            retained: None,
            note: Some(note.to_string()),
        }
    }
}
fn names(dir: &OwnedFd) -> crate::CoreResult<Vec<CString>> {
    let mut result = Vec::new();
    for entry in fs::Dir::read_from(dir)? {
        let e = entry?;
        let n = e.file_name();
        if !matches!(n.to_bytes(), b"." | b"..") {
            result.push(n.to_owned())
        }
    }
    result.sort();
    Ok(result)
}
fn attrs(dir: &OwnedFd, n: &CStr) -> crate::CoreResult<BTreeMap<OsString, Vec<u8>>> {
    #[cfg(target_os = "linux")]
    let base = PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()));
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(OsStr::from_bytes(fs::getpath(dir)?.as_bytes()));
    let path = base.join(OsStr::from_bytes(n.to_bytes()));
    let held = fs::statat(dir, n, AtFlags::SYMLINK_NOFOLLOW)?;
    let path_matches = || {
        std::fs::symlink_metadata(&path)
            .is_ok_and(|m| m.dev() == crate::portable::device(&held) && m.ino() == held.st_ino)
    };
    if !path_matches() {
        return Err(invalid("The metadata path changed during verification.").into());
    }
    let mut result = BTreeMap::new();
    match xattr::list(&path) {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
        Err(e) => return Err(e.into()),
        Ok(names) => {
            for n in names {
                let val = xattr::get(&path, &n)?
                    .ok_or_else(|| invalid("An extended attribute changed during transfer."))?;
                result.insert(n, val);
            }
        }
    }
    if !path_matches() {
        return Err(invalid("The metadata path changed during verification.").into());
    }
    Ok(result)
}
fn flags(dir: &OwnedFd, n: &CStr, s: &fs::Stat) -> crate::CoreResult<u64> {
    #[cfg(target_os = "macos")]
    {
        let _ = (dir, n);
        Ok(u64::from(s.st_flags))
    }
    #[cfg(not(target_os = "macos"))]
    {
        if DiskType::from_raw_mode(s.st_mode) == DiskType::Symlink {
            return Ok(0);
        }
        let f = fs::openat(
            dir,
            n,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )?;
        match fs::ioctl_getflags(&f) {
            Ok(bits) => Ok(u64::from(bits.bits())),
            Err(rustix::io::Errno::NOTTY | rustix::io::Errno::OPNOTSUPP) => Ok(0),
            Err(e) => Err(e.into()),
        }
    }
}
fn file_hash(dir: &OwnedFd, name: &CStr, expected: &EntryStamp) -> crate::CoreResult<String> {
    let mut f = File::from(fs::openat(
        dir,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let m = f.metadata()?;
    if !m.is_file() || *expected != EntryStamp::from(&fs::fstat(&f)?) {
        return Err(invalid("The transfer source changed.").into());
    }
    let hash = sha(&mut f)?;
    if !same(&m, &f.metadata()?) {
        return Err(invalid("File changed during transfer.").into());
    }
    Ok(hash)
}
struct Pair<'a> {
    src: &'a OwnedFd,
    s: &'a CStr,
    dst: &'a OwnedFd,
    d: &'a CStr,
}

pub(crate) struct VerifiedPair {
    source: EntryStamp,
    destination: EntryStamp,
    children: Vec<(CString, VerifiedPair)>,
}

// Keep only the identity fields removal checks. Both sides stay in memory
// for the whole tree, so the unused fields in stat add up on large transfers.
#[derive(PartialEq, Eq)]
struct EntryStamp {
    device: u64,
    inode: u64,
    mode: fs::RawMode,
    size: i64,
    modified: (i64, u64),
    changed: (i64, u64),
    uid: u32,
    gid: u32,
    links: u64,
}

#[cfg(all(test, target_arch = "x86_64", target_os = "linux"))]
#[test]
fn verified_entry_keeps_only_the_stat_fields_needed_at_removal() {
    assert!(std::mem::size_of::<(CString, VerifiedPair)>() <= 200);
}

impl From<&fs::Stat> for EntryStamp {
    #[allow(
        clippy::unnecessary_cast,
        reason = "Stat field widths vary between Unix targets."
    )]
    fn from(stat: &fs::Stat) -> Self {
        Self {
            device: crate::portable::device(stat),
            inode: stat.st_ino,
            mode: stat.st_mode,
            size: stat.st_size,
            modified: (stat.st_mtime as i64, stat.st_mtime_nsec as u64),
            changed: (stat.st_ctime as i64, stat.st_ctime_nsec as u64),
            uid: stat.st_uid,
            gid: stat.st_gid,
            links: stat.st_nlink as u64,
        }
    }
}

impl EntryStamp {
    fn same_inode(&self, current: &fs::Stat) -> bool {
        self.device == crate::portable::device(current)
            && self.inode == current.st_ino
            && self.mode == current.st_mode
    }
}

impl Pair<'_> {
    fn verify(&self, depth: usize, require_attributes: bool) -> crate::CoreResult<VerifiedPair> {
        if depth > 256 {
            return Err(invalid("This tree is too deep to verify a cross-disk move.").into());
        }
        let a = fs::statat(self.src, self.s, AtFlags::SYMLINK_NOFOLLOW)?;
        let b = fs::statat(self.dst, self.d, AtFlags::SYMLINK_NOFOLLOW)?;
        let ty = DiskType::from_raw_mode(a.st_mode);
        if a.st_mode != b.st_mode
            || a.st_uid != b.st_uid
            || a.st_gid != b.st_gid
            || a.st_mtime != b.st_mtime
            || a.st_mtime_nsec != b.st_mtime_nsec
            || (ty == DiskType::RegularFile
                && (a.st_size != b.st_size || a.st_nlink != 1 || b.st_nlink != 1))
        {
            return Err(invalid(
                "The copy does not preserve the source's ownership, permissions, modification time, or link identity.",
            ).into());
        }
        if require_attributes {
            #[cfg(target_os = "macos")]
            {
                // O_SYMLINK opens the link itself when this entry is a link.
                let original = fs::openat(
                    self.src,
                    self.s,
                    OFlags::RDONLY | OFlags::SYMLINK | OFlags::CLOEXEC | OFlags::NONBLOCK,
                    Mode::empty(),
                )?;
                if EntryStamp::from(&a) != EntryStamp::from(&fs::fstat(&original)?) {
                    return Err(invalid("The source changed during access verification.").into());
                }
                if crate::portable::has_mac_acl(&original)? {
                    return Err(invalid(
                        "The original has a Mac access control list that the copy cannot verify.",
                    )
                    .into());
                }
            }
            let source_attrs = attrs(self.src, self.s)?;
            let dest_attrs = attrs(self.dst, self.d)?;
            if source_attrs
                .iter()
                .any(|(k, v)| dest_attrs.get(k) != Some(v))
                || flags(self.src, self.s, &a)? & !flags(self.dst, self.d, &b)? != 0
            {
                return Err(invalid(
                    "The copy does not preserve every original attribute and flag.",
                )
                .into());
            }
        }
        let mut verified = VerifiedPair {
            source: EntryStamp::from(&a),
            destination: EntryStamp::from(&b),
            children: Vec::new(),
        };
        match ty {
            DiskType::RegularFile => {
                if file_hash(self.src, self.s, &verified.source)?
                    != file_hash(self.dst, self.d, &verified.destination)?
                {
                    return Err(
                        invalid("The original and the copy contain different bytes.").into(),
                    );
                }
            }
            DiskType::Symlink => {
                if fs::readlinkat(self.src, self.s, Vec::new())?
                    != fs::readlinkat(self.dst, self.d, Vec::new())?
                {
                    return Err(invalid("A symbolic link target changed.").into());
                }
            }
            DiskType::Directory => {
                let left = real_child(self.src, self.s)?;
                let right = real_child(self.dst, self.d)?;
                if verified.source != EntryStamp::from(&fs::fstat(&left)?)
                    || verified.destination != EntryStamp::from(&fs::fstat(&right)?)
                {
                    return Err(invalid("A folder changed during verification.").into());
                }
                if !crate::portable::same_mount(self.src, &left)?
                    || !crate::portable::same_mount(self.dst, &right)?
                {
                    return Err(invalid(
                        "A nested mount prevents a complete cross-volume transfer.",
                    )
                    .into());
                }
                let children = names(&left)?;
                if children != names(&right)? {
                    return Err(
                        invalid("The source and destination have different children.").into(),
                    );
                }
                for name in children {
                    let child = Pair {
                        src: &left,
                        s: &name,
                        dst: &right,
                        d: &name,
                    }
                    .verify(depth + 1, require_attributes)?;
                    verified.children.push((name, child));
                }
            }
            _ => {
                return Err(
                    invalid("The source contains an unsupported filesystem object.").into(),
                );
            }
        }
        self.check_stamps(&verified)?;
        Ok(verified)
    }

    fn check_stamps(&self, verified: &VerifiedPair) -> crate::CoreResult<()> {
        let destination = fs::statat(self.dst, self.d, AtFlags::SYMLINK_NOFOLLOW)?;
        let source = fs::statat(self.src, self.s, AtFlags::SYMLINK_NOFOLLOW)?;
        if verified.destination != EntryStamp::from(&destination)
            || verified.source != EntryStamp::from(&source)
        {
            return Err(invalid("The source or destination changed after verification.").into());
        }
        Ok(())
    }

    fn remove_checked(
        &self,
        verified: &VerifiedPair,
        removed: &mut usize,
        after_unlink: &impl Fn(usize) -> io::Result<()>,
    ) -> crate::CoreResult<()> {
        self.check_stamps(verified)?;
        let folder = DiskType::from_raw_mode(verified.source.mode) == DiskType::Directory;
        if folder {
            let dir = real_child(self.src, self.s)?;
            let right = real_child(self.dst, self.d)?;
            if verified.source != EntryStamp::from(&fs::fstat(&dir)?)
                || verified.destination != EntryStamp::from(&fs::fstat(&right)?)
                || !crate::portable::same_mount(self.src, &dir)?
                || !crate::portable::same_mount(self.dst, &right)?
            {
                return Err(invalid("A new mount prevented source removal.").into());
            }
            for (name, child) in &verified.children {
                Pair {
                    src: &dir,
                    s: name,
                    dst: &right,
                    d: name,
                }
                .remove_checked(child, removed, after_unlink)?;
            }
            // Unlinking children changes the source directory's timestamps.
            // Keep checking its identity and the unchanged destination.
            let destination = fs::statat(self.dst, self.d, AtFlags::SYMLINK_NOFOLLOW)?;
            let source = fs::statat(self.src, self.s, AtFlags::SYMLINK_NOFOLLOW)?;
            if !verified.source.same_inode(&source)
                || verified.destination != EntryStamp::from(&destination)
            {
                return Err(
                    invalid("The source or destination folder changed during removal.").into(),
                );
            }
        }
        fs::unlinkat(
            self.src,
            self.s,
            if folder {
                AtFlags::REMOVEDIR
            } else {
                AtFlags::empty()
            },
        )?;
        *removed += 1;
        after_unlink(*removed).map_err(Into::into)
    }
}
pub(crate) fn prepare_verified_copy(
    src: &OwnedFd,
    s: &CStr,
    dst: &OwnedFd,
    d: &CStr,
) -> crate::CoreResult<(Vec<u8>, Vec<u8>)> {
    prepare_verified_copy_with_progress(src, s, dst, d, None, true)
}

pub(super) fn prepare_verified_copy_with_progress(
    src: &OwnedFd,
    s: &CStr,
    dst: &OwnedFd,
    d: &CStr,
    progress: Option<&FileOperation>,
    preserve_attributes: bool,
) -> crate::CoreResult<(Vec<u8>, Vec<u8>)> {
    let original = fingerprint(src, s)?;
    let outroot = fs::fstat(dst)?;
    let policy = CopyPolicy {
        witness: None,
        sync: &FileSync::EACH_ENTRY,
        source_owner: None,
        allow_top_link: true,
        preserve_whole_tree: true,
        preserve_attributes,
        destination: (crate::portable::device(&outroot), outroot.st_ino),
        progress,
    };
    copy_tree(&policy, src, s, dst, d, 0).map_err(super::copy_sync::copy_error)?;
    Pair { src, s, dst, d }.verify(0, preserve_attributes)?;
    if fingerprint(src, s)? != original {
        return Err(invalid("The source changed before publication.").into());
    }
    let destination_stamp = fingerprint(dst, d)?;
    Ok((original, destination_stamp))
}

pub(super) fn verify_complete_copy(
    (src, s): (&OwnedFd, &CStr),
    (dst, d): (&OwnedFd, &CStr),
) -> crate::CoreResult<()> {
    Pair { src, s, dst, d }.verify(0, true)?;
    Ok(())
}

/// File manager and Recently Deleted share the same verified cross-volume fallback.
pub(in super::super) fn move_checked(
    state: &Path,
    src: &OwnedFd,
    s: &CStr,
    dst: &OwnedFd,
    d: &CStr,
    check: impl Fn() -> io::Result<()>,
    check_locations: impl Fn() -> io::Result<()>,
) -> crate::CoreResult<Transfer> {
    move_witnessed(
        state,
        (src, s),
        (dst, d),
        check,
        check_locations,
        (None, true, |_, _| Ok(())),
    )
}
pub(super) fn move_witnessed(
    state: &Path,
    (src, s): (&OwnedFd, &CStr),
    (dst, d): (&OwnedFd, &CStr),
    check: impl Fn() -> io::Result<()>,
    check_locations: impl Fn() -> io::Result<()>,
    (progress, preserve_attributes, cross_verified): (
        Option<&FileOperation>,
        bool,
        impl FnOnce(&Stage, &[u8]) -> io::Result<()>,
    ),
) -> crate::CoreResult<Transfer> {
    check()?;
    if let Some(progress) = progress {
        progress.update(|_| {})?;
    }
    match rename_exclusive(state, src, s, dst, d, &check) {
        Ok(()) => {
            let sync_dst = fs::fsync(dst);
            let sync_src = fs::fsync(src);
            let mut result = Transfer::moved();
            if let Err(error) = sync_dst.and(sync_src) {
                result.note = Some(format!(
                    "Could not sync the folders after moving the item: {error}"
                ));
            }
            return Ok(result);
        }
        Err(e) if e.raw_os_error() == Some(rustix::io::Errno::XDEV.raw_os_error()) => {}
        Err(e) => return Err(e),
    }
    let dest_stage = Stage::for_copy(dst)?;
    let (original, destination_stamp) = prepare_verified_copy_with_progress(
        src,
        s,
        &dest_stage.dir,
        d,
        progress,
        preserve_attributes,
    )?;
    if let Some(progress) = progress {
        progress.update(|_| {})?;
    }
    let mut source_stage = Stage::new(src)?;
    cross_verified(&source_stage, &destination_stamp)?;
    check()?;
    rename_exclusive(state, &dest_stage.dir, d, dst, d, &check)?;
    if let Err(e) = fs::fsync(dst)
        .map_err(io::Error::from)
        .and_then(|_| check())
    {
        return Ok(Transfer::kept(e));
    }
    if let Err(e) = rename_exclusive(state, src, s, &source_stage.dir, s, &check) {
        return Ok(Transfer::kept(e));
    }
    source_stage.preserve = true;
    let mut removed = 0;
    let mut cross = || -> io::Result<()> {
        if fingerprint(&source_stage.dir, s)? != original {
            return Err(invalid("The source changed before removal."));
        }
        let pair = Pair {
            src: &source_stage.dir,
            s,
            dst,
            d,
        };
        let verified = pair.verify(0, true)?;
        check_locations()?;
        pair.remove_checked(&verified, &mut removed, &|_| Ok(()))?;
        Ok(())
    };
    let mut result = match cross() {
        Ok(()) => Transfer {
            landed_stamp: Some(destination_stamp),
            ..Transfer::moved()
        },
        Err(e) => {
            let mut result = Transfer::kept(e);
            result.partly_removed = removed > 0;
            if rename_exclusive(state, &source_stage.dir, s, src, s, &check_locations).is_err() {
                result.retained = Some(source_stage.name.clone());
                return Ok(result);
            }
            result
        }
    };
    source_stage.preserve = false;
    if let Err(error) = fs::fsync(src)
        && result.original_removed
    {
        result.note = Some(format!(
            "Could not sync the source after moving the item: {error}"
        ));
    }
    Ok(result)
}
pub(super) struct Endpoint<'a> {
    state: &'a Path,
    written: &'a Path,
    dir_path: PathBuf,
    pub(super) path: PathBuf,
    pub(super) dir: OwnedFd,
    pub(super) name: CString,
    pub(super) scope: Option<Scope>,
    whole: bool,
}
impl<'a> Endpoint<'a> {
    pub(super) fn new(
        state: &'a Path,
        registry: &Registry,
        written: &'a Path,
        whole: bool,
    ) -> crate::CoreResult<Self> {
        if !written.is_absolute()
            || path_reserved(written)
            || written.components().any(|p| p == Component::ParentDir)
        {
            return Err(invalid("Choose an absolute content path.").into());
        }
        let parent = written
            .parent()
            .ok_or_else(|| invalid("A drive root cannot be moved."))?;
        let dir_path = parent.canonicalize()?;
        let name = written
            .file_name()
            .ok_or_else(|| invalid("Choose an item."))?;
        let path = dir_path.join(name);
        let owner = registry.context(&dir_path);
        if let Some(written_owner) = registry
            .folders()
            .iter()
            .filter(|f| written.starts_with(&f.root))
            .max_by_key(|f| f.root.components().count())
            && owner.is_none_or(|f| f.id != written_owner.id)
        {
            return Err(invalid(
                "The item has different written and resolved Connected Folder ownership.",
            )
            .into());
        }
        if registry.folders().iter().any(|f| f.occupies(&path, whole)) {
            return Err(
                invalid("Disconnect the contained Connected Folder before moving it.").into(),
            );
        }
        let scope = owner.map(|f| Scope::new(state, f, false)).transpose()?;
        let dir = crate::portable::root_dir_no_link(&dir_path)?;
        let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        Ok(Self {
            state,
            written,
            dir_path,
            path,
            dir,
            name,
            scope,
            whole,
        })
    }
    pub(super) fn check(&self) -> crate::CoreResult<()> {
        let named = self
            .written
            .parent()
            .ok_or_else(|| invalid("Invalid moved item parent."))?
            .canonicalize()?;
        let live = fs::fstat(crate::portable::root_dir_no_link(&named)?)?;
        let held = fs::fstat(&self.dir)?;
        if named != self.dir_path || held.st_dev != live.st_dev || held.st_ino != live.st_ino {
            return Err(invalid("A transfer's parent folder changed.").into());
        }
        if let Some(scope) = &self.scope {
            let rel = scope.physical_relative(&self.path)?;
            check_parent(scope, &self.dir, rel, &scope.id)?;
            scope.contains(rel)
        } else {
            crate::assert_plain_path(self.state, self.written, self.whole)
        }
    }
}
pub fn move_path(
    state: &Path,
    source: &Path,
    target: &Path,
    expected_device: u64,
    expected_inode: u64,
) -> crate::CoreResult<MovedPath> {
    let lease = root_dir(state)?;
    fs::flock(&lease, FlockOperation::LockShared)?;
    let registry = Registry::load(state)?;
    let source = Endpoint::new(state, &registry, source, true)?;
    let target = Endpoint::new(state, &registry, target, false)?;
    if target.path.starts_with(&source.path) {
        return Err(TransferProblem::DestinationInsideSource.into());
    }
    let source_name = source
        .path
        .file_name()
        .ok_or(TransferProblem::InvalidSourceName)?;
    let check = || -> io::Result<()> {
        source.check()?;
        target.check()?;
        let st = fs::statat(
            &source.dir,
            source.name.as_c_str(),
            AtFlags::SYMLINK_NOFOLLOW,
        )?;
        if crate::portable::device(&st) != expected_device || st.st_ino != expected_inode {
            return Err(invalid(
                "A different filesystem item now occupies the source path.",
            ));
        }
        Ok(())
    };
    let r = move_witnessed(
        state,
        (&source.dir, &source.name),
        (&target.dir, &target.name),
        check,
        || {
            source.check()?;
            target.check().map_err(Into::into)
        },
        (None, false, |_, _| Ok(())),
    )?;
    Ok(MovedPath {
        source: source.path.clone(),
        path: target.path,
        original_removed: r.original_removed,
        partly_removed: r.partly_removed,
        safety_checkpoint_id: None,
        retained_original: r
            .retained
            .map(|stage| source.dir_path.join(stage).join(source_name)),
        note: r.note,
    })
}

/// Release an interrupted cross-volume duplicate only after byte, inode,
/// permission, xattr and flag verification still matches its restored original.
pub(crate) fn discard_duplicate(
    copy: &OwnedFd,
    name: &CStr,
    original: &OwnedFd,
    original_name: &CStr,
    check: impl Fn() -> io::Result<()>,
    after_unlink: impl Fn(usize) -> io::Result<()>,
) -> crate::CoreResult<()> {
    discard_duplicate_with_verification(
        copy,
        name,
        original,
        original_name,
        |verify| verify(),
        check,
        after_unlink,
    )
}

pub(crate) fn discard_duplicate_with_verification(
    copy: &OwnedFd,
    name: &CStr,
    original: &OwnedFd,
    original_name: &CStr,
    verify_tree: impl FnOnce(&dyn Fn() -> io::Result<VerifiedPair>) -> io::Result<VerifiedPair>,
    check: impl Fn() -> io::Result<()>,
    after_unlink: impl Fn(usize) -> io::Result<()>,
) -> crate::CoreResult<()> {
    let pair = Pair {
        src: copy,
        s: name,
        dst: original,
        d: original_name,
    };
    let verified = verify_tree(&|| pair.verify(0, true).map_err(Into::into))?;
    check()?;
    pair.remove_checked(&verified, &mut 0, &after_unlink)?;
    fs::fsync(copy)?;
    Ok(())
}
