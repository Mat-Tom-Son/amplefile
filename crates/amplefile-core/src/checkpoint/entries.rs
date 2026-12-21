use super::*;
use crate::error::EntryProblem;
use crate::{CheckpointHandoff, EntryKind};
use rustix::fs::{Mode, OFlags, RenameFlags};
use std::{
    ffi::{CStr, OsStr},
    fs::FileTimes,
    os::unix::ffi::OsStrExt,
};
use xattr::FileExt;

mod copy_sync;
mod interrupted;
#[cfg(target_os = "macos")]
pub use interrupted::recover_interrupted_copies;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedEntry {
    pub created: bool,
    pub path: String,
    pub kind: &'static str,
    pub safety_checkpoint_id: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedFiles {
    #[serde(skip)]
    pub counts: CopyCounts,
    pub copied: Vec<String>,
    pub checkpoint_id: String,
}

pub fn safe_name(name: &str) -> crate::CoreResult<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let windows_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if name.trim().is_empty()
        || matches!(name, "." | "..")
        || name.chars().any(|c| c < ' ' || "\\/:*?\"<>|".contains(c))
    {
        return Err(EntryProblem::NameNotAllowed.into());
    }
    if name.ends_with('.') || windows_device {
        return Err(EntryProblem::NameReservedByWindows.into());
    }
    let length = name.encode_utf16().count();
    if length > 240 {
        return Err(EntryProblem::NameLength(length).into());
    }
    if path_reserved(Path::new(name)) {
        return Err(
            invalid("Path selects reserved .amplefile, .work-fold, or .pi metadata.").into(),
        );
    }
    Ok(())
}
fn exists(dir: &OwnedFd, name: &str) -> crate::CoreResult<bool> {
    match fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => Ok(true),
        Err(rustix::io::Errno::NOENT) => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn fresh_name(dir: &OwnedFd, reserved: &HashSet<String>, name: &str) -> crate::CoreResult<String> {
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(OsStr::to_str)
        .ok_or_else(|| invalid("Invalid destination filename."))?;
    let extension = &name[stem.len()..];
    for n in 0..10000 {
        let candidate = match n {
            0 => name.to_owned(),
            1 => format!("{stem} copy{extension}"),
            n => format!("{stem} copy {n}{extension}"),
        };
        if !reserved.contains(&candidate) && !exists(dir, &candidate)? {
            return Ok(candidate);
        }
    }
    Err(invalid("Too many copies of this name in the destination.").into())
}
pub(super) fn check_parent(
    scope: &Scope,
    parent: &OwnedFd,
    path: &Path,
    expected_id: &str,
) -> crate::CoreResult<()> {
    let (now, _) = scope.parent(path)?;
    let original = fs::fstat(parent)?;
    let current = fs::fstat(&now)?;
    let current_root = root_dir(&scope.path)?;
    let root = fs::fstat(&scope.root)?;
    let live = fs::fstat(&current_root)?;
    let identity = identity_from(json_at(
        &child_dir(&current_root, ".amplefile")?,
        MANIFEST,
        1024 * 1024,
    )?)?;
    if root.st_dev != live.st_dev
        || root.st_ino != live.st_ino
        || original.st_dev != current.st_dev
        || original.st_ino != current.st_ino
        || identity.id != expected_id
    {
        return Err(invalid("The destination changed during this file operation.").into());
    }
    Ok(())
}
pub(super) fn discard_checkpoint(history: &OwnedFd, id: &str) -> crate::CoreResult<()> {
    let dir = child_dir(history, "checkpoints")?;
    fs::unlinkat(&dir, format!("{id}.json").as_str(), AtFlags::empty())?;
    fs::fsync(&dir)?;
    Ok(())
}
pub fn create_entry(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    kind: EntryKind,
) -> crate::CoreResult<CreatedEntry> {
    let label = match kind {
        EntryKind::File => "file",
        EntryKind::Folder => "folder",
        _ => return Err(invalid("Choose file or folder.").into()),
    };
    let scope = Scope::new(state, folder, true)?;
    let text = relative(path)?;
    let (parent, name) = scope.parent(path)?;
    safe_name(&name)?;
    let history = scope.write_history()?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    if exists(&parent, &name)? {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::AlreadyExists,
            "That name already exists.",
        ));
    }
    let safety = persist(
        &scope,
        &history,
        Capture::default(),
        Plan {
            moves: vec![],
            kind: "targeted",
            reason: "pre_create",
            label: Some(&format!("Before creating {name}")),
            roots: vec![],
            delete: vec![text.to_owned()],
        },
    )?;
    let id = safety.checkpoint.checkpoint_id;
    let create = || -> io::Result<()> {
        check_parent(&scope, &parent, path, &folder.id)?;
        if kind == EntryKind::Folder {
            fs::mkdirat(&parent, name.as_str(), Mode::from_raw_mode(0o777))?;
        } else {
            let fd = fs::openat(
                &parent,
                name.as_str(),
                OFlags::WRONLY | OFlags::CLOEXEC | OFlags::EXCL | OFlags::CREATE,
                Mode::from_raw_mode(0o666),
            )?;
            drop(fd);
        }
        Ok(())
    };
    if let Err(error) = create() {
        discard_checkpoint(&history, &id)?;
        return Err(error.into());
    }
    fs::fsync(&parent)?;
    Ok(CreatedEntry {
        created: true,
        path: text.into(),
        kind: label,
        safety_checkpoint_id: id,
    })
}

// A staging directory lives on the destination volume. All names, including
// symlinks and non-UTF-8 names inside a copied folder, are handled by fd.
pub(crate) struct Stage {
    cleanup_note: Option<(OwnedFd, String)>,
    copy_lock: Option<interrupted::CopyLock>,
    pub(crate) preserve: bool,
    parent: OwnedFd,
    pub(crate) name: String,
    pub(crate) dir: OwnedFd,
}
impl Stage {
    pub(crate) fn new(parent: &OwnedFd) -> crate::CoreResult<Self> {
        let name = format!(".amplefile-copy-{}", uuid::Uuid::new_v4());
        fs::mkdirat(parent, name.as_str(), Mode::from_raw_mode(0o700))?;
        Ok(Self {
            cleanup_note: None,
            copy_lock: None,
            preserve: false,
            parent: rustix::io::dup(parent)?,
            dir: child_dir(parent, &name)?,
            name,
        })
    }
    pub(crate) fn track_cleanup(&mut self, records: OwnedFd) {
        self.cleanup_note = Some((records, self.name.clone()));
    }

    pub(super) fn verify_location(&self) -> crate::CoreResult<()> {
        let named = fs::statat(&self.parent, self.name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
        let held = fs::fstat(&self.dir)?;
        if (named.st_dev, named.st_ino) != (held.st_dev, held.st_ino) {
            return Err(invalid("The staging folder changed during this file operation.").into());
        }
        Ok(())
    }

    fn discard(&self) -> crate::CoreResult<()> {
        self.verify_location()?;
        clear_stage(&self.dir)?;
        self.verify_location()?;
        fs::unlinkat(&self.parent, self.name.as_str(), AtFlags::REMOVEDIR)?;
        Ok(())
    }

    pub(crate) fn sync_parent(&self) -> crate::CoreResult<()> {
        fs::fsync(&self.parent)?;
        Ok(())
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if !self.preserve
            && self.discard().is_ok()
            && let Some((store, record)) = &self.cleanup_note
            && fs::fsync(&self.parent).is_ok()
        {
            let _ = fs::unlinkat(store, record.as_str(), AtFlags::empty());
            let _ = fs::fsync(store);
        }
    }
}

fn real_child(dir: &OwnedFd, name: &CStr) -> crate::CoreResult<OwnedFd> {
    Ok(fs::openat(
        dir,
        name,
        OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::RDONLY | OFlags::NOFOLLOW,
        Mode::empty(),
    )?)
}
pub(crate) fn clear_stage(dir: &OwnedFd) -> crate::CoreResult<()> {
    fs::fchmod(dir, Mode::from_raw_mode(0o700))?;
    for entry in fs::Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let info = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let flags = if DiskType::from_raw_mode(info.st_mode) == DiskType::Directory {
            let child = real_child(dir, name)?;
            if !crate::portable::same_mount(dir, &child)? {
                return Err(invalid("A mount inside the staging folder was preserved.").into());
            }
            clear_stage(&child)?;
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        fs::unlinkat(dir, name, flags)?;
    }
    Ok(())
}

fn copy_metadata(source: &File, dest: &File, policy: &CopyPolicy<'_>) -> crate::CoreResult<()> {
    let info = source.metadata()?;
    if policy.preserve_attributes {
        match source.list_xattr() {
            Ok(attrs) => {
                for name in attrs {
                    #[cfg(target_os = "linux")]
                    if (name.as_bytes().starts_with(b"security.")
                        || name.as_bytes().starts_with(b"trusted."))
                        && name != "security.selinux"
                    {
                        continue;
                    }
                    if let Some(data) = source.get_xattr(&name)?
                        && dest.get_xattr(&name)?.as_ref() != Some(&data)
                    {
                        dest.set_xattr(&name, &data)?;
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
            Err(e) => return Err(e.into()),
        }
    }
    dest.set_permissions(std::fs::Permissions::from_mode(info.mode() & 0o777))?;
    dest.set_times(
        FileTimes::new()
            .set_accessed(info.accessed()?)
            .set_modified(info.modified()?),
    )?;
    Ok(policy.sync.observe_entry(dest, |info| {
        if let Some(witness) = policy.witness
            && DiskType::from_raw_mode(info.st_mode) == DiskType::RegularFile
        {
            witness.complete(info);
        }
    })?)
}
struct CopyPolicy<'a> {
    witness: Option<&'a interrupted::Witness>,
    sync: &'a FileSync,
    source_owner: Option<&'a Scope>,
    allow_top_link: bool,
    preserve_whole_tree: bool,
    preserve_attributes: bool,
    destination: (u64, u64),
    progress: Option<&'a FileOperation>,
}

#[derive(Debug, Copy, Clone, Default)]
pub struct CopyCounts {
    pub files: u64,
    pub bytes: u64,
}
impl CopyCounts {
    fn add(&mut self, other: Self) {
        self.files += other.files;
        self.bytes += other.bytes;
    }
}

fn copy_tree(
    policy: &CopyPolicy<'_>,
    source: &OwnedFd,
    src: &CStr,
    dest: &OwnedFd,
    name: &CStr,
    depth: usize,
) -> crate::CoreResult<CopyCounts> {
    if depth > 256 {
        return Err(invalid("This tree is too deep to copy.").into());
    }
    let mut counts = CopyCounts::default();
    let top = depth == 0;
    let info = fs::statat(source, src, AtFlags::SYMLINK_NOFOLLOW)?;
    if let Some(progress) = policy.progress {
        progress.current(&src.to_string_lossy())?;
    }
    match DiskType::from_raw_mode(info.st_mode) {
        DiskType::Symlink if !top || policy.allow_top_link => {
            let target = fs::readlinkat(source, src, Vec::new())?;
            fs::symlinkat(target.as_c_str(), dest, name)?;
            if let Some(witness) = policy.witness {
                witness.link(dest, name);
            }
            if policy.preserve_whole_tree {
                #[cfg(target_os = "linux")]
                {
                    use std::os::fd::AsRawFd;
                    let held = |dir: &OwnedFd, name: &CStr| {
                        PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
                            .join(OsStr::from_bytes(name.to_bytes()))
                    };
                    let src_path = held(source, src);
                    let dst_path = held(dest, name);
                    if let Some(label) = match xattr::get(src_path, "security.selinux") {
                        Ok(label) => label,
                        Err(e) if e.kind() == io::ErrorKind::Unsupported => None,
                        Err(e) => return Err(e.into()),
                    } && xattr::get(&dst_path, "security.selinux")?.as_ref() != Some(&label)
                    {
                        xattr::set(&dst_path, "security.selinux", &label)?;
                    }
                }
                fs::utimensat(
                    dest,
                    name,
                    &fs::Timestamps {
                        last_access: fs::Timespec {
                            tv_sec: info.st_atime,
                            tv_nsec: info.st_atime_nsec as _,
                        },
                        last_modification: fs::Timespec {
                            tv_sec: info.st_mtime,
                            tv_nsec: info.st_mtime_nsec as _,
                        },
                    },
                    AtFlags::SYMLINK_NOFOLLOW,
                )?;
            }
        }
        DiskType::RegularFile => {
            let mut input = File::from(fs::openat(
                source,
                src,
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )?);
            let before = input.metadata()?;
            if !before.is_file()
                || before.dev() != crate::portable::device(&info)
                || before.ino() != info.st_ino
            {
                return Err(invalid("Source changed before copying.").into());
            }
            let mut output = File::from(fs::openat(
                dest,
                name,
                OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            )?);
            if let Some(witness) = policy.witness {
                witness.writing(&output);
            }
            let mut input_bytes = (&mut input).take(before.len().saturating_add(1));
            let count = if let Some(progress) = policy.progress {
                let mut count = 0;
                while input_bytes.limit() > 0 {
                    let copied =
                        io::copy(&mut (&mut input_bytes).take(8 * 1024 * 1024), &mut output)?;
                    progress.bytes(copied)?;
                    count += copied;
                    if copied == 0 {
                        break;
                    }
                }
                count
            } else {
                io::copy(&mut input_bytes, &mut output)?
            };
            if count != before.len() || !same(&before, &input.metadata()?) {
                return Err(invalid("Source changed during copying.").into());
            }
            copy_metadata(&input, &output, policy)?;
            counts.files = 1;
            counts.bytes = count;
        }
        DiskType::Directory => {
            if policy.destination == (crate::portable::device(&info), info.st_ino) {
                return Err(invalid("A folder cannot be copied into itself.").into());
            }
            let input = real_child(source, src)?;
            if !crate::portable::same_mount(source, &input)? {
                return Err(invalid(
                    "A mounted subtree cannot be copied as part of this operation.",
                )
                .into());
            }
            if let Some(scope) = policy.source_owner {
                scope.assert_own_dir(&input)?;
            }
            let before = File::from(rustix::io::dup(&input)?).metadata()?;
            if before.dev() != crate::portable::device(&info) || before.ino() != info.st_ino {
                return Err(invalid("Source folder changed before copying.").into());
            }
            fs::mkdirat(dest, name, Mode::from_raw_mode(0o700))?;
            let output = real_child(dest, name)?;
            if let Some(witness) = policy.witness {
                witness.directory(&output);
            }
            for entry in fs::Dir::read_from(&input)? {
                let entry = entry?;
                let child = entry.file_name();
                if matches!(child.to_bytes(), b"." | b"..") {
                    continue;
                }
                if !policy.preserve_whole_tree
                    && child.to_str().is_ok_and(|s| folded(s) == ".amplefile")
                {
                    continue;
                }
                counts.add(copy_tree(policy, &input, child, &output, child, depth + 1)?);
            }
            let input = File::from(input);
            if !same(&before, &input.metadata()?) {
                return Err(invalid("Source folder changed during copying.").into());
            }
            copy_metadata(&input, &File::from(output), policy)?;
        }
        _ => return Err(invalid("Choose a regular file or folder to add.").into()),
    }
    Ok(counts)
}

// A published item is withdrawn only if the entire copy still has the same
// identities and times recorded before publication. Never erase later edits.
pub(crate) fn fingerprint(parent: &OwnedFd, name: &CStr) -> crate::CoreResult<Vec<u8>> {
    bounded_fingerprint(parent, name, usize::MAX)
}
pub(super) fn bounded_fingerprint(
    parent: &OwnedFd,
    name: &CStr,
    mut remaining: usize,
) -> crate::CoreResult<Vec<u8>> {
    fn walk(
        dir: &OwnedFd,
        name: &CStr,
        depth: usize,
        hash: &mut Sha256,
        remaining: &mut usize,
    ) -> crate::CoreResult<()> {
        *remaining = remaining
            .checked_sub(1)
            .ok_or_else(|| invalid("The folder exceeds the verification limit."))?;
        if depth > 256 {
            return Err(invalid("This tree is too deep to verify.").into());
        }
        let top = depth == 0;
        let s = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        for v in [
            s.st_dev as i128,
            s.st_ino as i128,
            s.st_mode as i128,
            s.st_size as i128,
            s.st_mtime as i128,
            s.st_mtime_nsec as i128,
        ] {
            hash.update(v.to_le_bytes());
        }
        if !top {
            hash.update((s.st_ctime as i128).to_le_bytes());
            hash.update((s.st_ctime_nsec as i128).to_le_bytes());
        }
        if DiskType::from_raw_mode(s.st_mode) == DiskType::Directory {
            let child = real_child(dir, name)?;
            if !crate::portable::same_mount(dir, &child)? {
                return Err(
                    invalid("A mounted subtree cannot be changed by this operation.").into(),
                );
            }
            let mut names = Vec::new();
            for e in fs::Dir::read_from(&child)? {
                let e = e?;
                if !matches!(e.file_name().to_bytes(), b"." | b"..") {
                    if names.len() >= *remaining {
                        return Err(invalid("The folder exceeds the verification limit.").into());
                    }
                    names.push(e.file_name().to_owned())
                }
            }
            names.sort();
            for entry in names {
                hash.update(entry.as_bytes_with_nul());
                walk(&child, &entry, depth + 1, hash, remaining)?;
            }
        }
        Ok(())
    }
    let mut hash = Sha256::new();
    walk(parent, name, 0, &mut hash, &mut remaining)?;
    Ok(hash.finalize().to_vec())
}

pub(super) struct NewParents {
    created: Vec<(OwnedFd, String, u64, u64)>,
    keep: bool,
}
#[cfg(target_os = "linux")]
impl NewParents {
    pub(super) fn keep(&mut self) {
        self.keep = true;
    }
}
impl Drop for NewParents {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        for (dir, name, dev, ino) in self.created.iter().rev() {
            if fs::statat(dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|s| crate::portable::device(&s) == *dev && s.st_ino == *ino)
            {
                // User-created content keeps a newly created parent in place.
                let _ = fs::unlinkat(dir, name.as_str(), AtFlags::REMOVEDIR);
            }
        }
    }
}
pub(super) fn target_folder(scope: &Scope, to: &Path) -> crate::CoreResult<(OwnedFd, NewParents)> {
    scope.contains(to)?;
    let mut new = NewParents {
        created: vec![],
        keep: false,
    };
    let mut dir = rustix::io::dup(&scope.root)?;
    for component in to.components() {
        let Component::Normal(name) = component else {
            return Err(invalid("Invalid destination folder.").into());
        };
        let name = name
            .to_str()
            .ok_or_else(|| invalid("Invalid destination folder."))?;
        let next = if let Some(fd) = optional(child_dir(&dir, name))? {
            fd
        } else {
            let made = match fs::mkdirat(&dir, name, Mode::from_raw_mode(0o777)) {
                Ok(()) => true,
                Err(rustix::io::Errno::EXIST) => false,
                Err(e) => return Err(e.into()),
            };
            let fd = child_dir(&dir, name)?;
            if made {
                let info = fs::fstat(&fd)?;
                new.created.push((
                    rustix::io::dup(&dir)?,
                    name.into(),
                    crate::portable::device(&info),
                    info.st_ino,
                ));
                fs::fsync(&dir)?;
            }
            fd
        };
        scope.assert_own_dir(&next)?;
        dir = next;
    }
    Ok((dir, new))
}

pub fn add_files(
    state: &Path,
    folder: &ConnectedFolder,
    sources: &[PathBuf],
    to: &Path,
) -> crate::CoreResult<AddedFiles> {
    add_scoped(
        state,
        folder,
        CopySources::Paths {
            paths: sources,
            owner: None,
        },
        to,
    )
}
pub fn copy_from_connected_folder(
    state: &Path,
    source: &ConnectedFolder,
    paths: &[PathBuf],
    dest: &ConnectedFolder,
    to: &Path,
) -> crate::CoreResult<AddedFiles> {
    if source.id == dest.id {
        return Err(invalid("Choose two distinct Connected Folders.").into());
    }
    let source = Scope::new(state, source, false)?;
    add_scoped(
        state,
        dest,
        CopySources::Paths {
            paths,
            owner: Some(&source),
        },
        to,
    )
}
pub fn copy_from_checkpoint(
    state: &Path,
    source: &CheckpointHandoff,
    dest: &ConnectedFolder,
    to: &Path,
) -> crate::CoreResult<AddedFiles> {
    if source.scope.id == dest.id {
        return Err(invalid("Choose two distinct Connected Folders.").into());
    }
    add_scoped(state, dest, CopySources::History(source), to)
}

#[derive(Clone, Copy)]
enum CopySources<'a> {
    Paths {
        paths: &'a [PathBuf],
        owner: Option<&'a Scope>,
    },
    History(&'a CheckpointHandoff),
}
impl<'a> CopySources<'a> {
    fn owner(self) -> Option<&'a Scope> {
        match self {
            Self::Paths { owner, .. } => owner,
            Self::History(source) => Some(&source.scope),
        }
    }
}

fn add_scoped(
    state: &Path,
    folder: &ConnectedFolder,
    sources: CopySources<'_>,
    to: &Path,
) -> crate::CoreResult<AddedFiles> {
    if matches!(sources, CopySources::Paths { paths: [], .. })
        || matches!(sources, CopySources::History(source) if source.files.is_empty())
    {
        return Err(invalid("Choose at least one file or folder to add.").into());
    }
    let scope = Scope::new(state, folder, true)?;
    let destination = if to.as_os_str().is_empty() || to == Path::new(".") {
        Path::new("")
    } else {
        relative(to)?;
        to
    };
    let history = scope.write_history()?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let (parent, mut parents) = target_folder(&scope, destination)?;
    let result = copy_batch(
        &parent,
        &scope.path.join(destination),
        sources,
        CopyTarget::Connected { state },
        |source| {
            if source.starts_with(&scope.path)
                || scope.path.starts_with(source)
                || source.starts_with(state)
                || state.starts_with(source)
            {
                return Err(invalid(
                    "Choose material outside this Connected Folder and application data.",
                ));
            }
            Ok(())
        },
        |name| {
            if let Some(owner) = sources.owner() {
                owner.verify_root()?;
            }
            check_parent(&scope, &parent, &destination.join(name), &folder.id).map_err(Into::into)
        },
        |names, counts| {
            let copied = names
                .iter()
                .map(|n| path_text(&destination.join(n)).map(str::to_owned))
                .collect::<crate::CoreResult<Vec<_>>>()?;
            let label = format!(
                "Before adding {} item{}",
                copied.len(),
                if copied.len() == 1 { "" } else { "s" }
            );
            let cp = persist(
                &scope,
                &history,
                Capture::default(),
                Plan {
                    moves: vec![],
                    kind: "targeted",
                    reason: "pre_add",
                    label: Some(&label),
                    roots: vec![],
                    delete: copied.clone(),
                },
            )?;
            Ok(AddedFiles {
                counts,
                copied,
                checkpoint_id: cp.checkpoint.checkpoint_id,
            })
        },
    )?;
    parents.keep = true;
    Ok(result)
}

/// Host callers hold their plain-folder ownership reservation through this
/// call. Re-resolve the directory identity at each no-replace publication.
pub fn copy_to_plain(destination: &Path, sources: &[PathBuf]) -> crate::CoreResult<Vec<PathBuf>> {
    let path = std::fs::canonicalize(destination)?;
    if path_reserved(&path) || path_reserved(destination) {
        return Err(invalid("Choose a content folder.").into());
    }
    let dir = crate::portable::root_dir_no_link(destination)?;
    let pinned = fs::fstat(&dir)?;
    copy_batch(
        &dir,
        &path,
        CopySources::Paths {
            paths: sources,
            owner: None,
        },
        CopyTarget::Plain,
        |_| Ok(()),
        |_| {
            let live = fs::fstat(crate::portable::root_dir_no_link(destination)?)?;
            if live.st_dev != pinned.st_dev || live.st_ino != pinned.st_ino {
                return Err(invalid("The destination folder changed."));
            }
            Ok(())
        },
        |names, _| Ok(names.iter().map(|n| path.join(n)).collect()),
    )
}

enum CopyTarget<'a> {
    Connected { state: &'a Path },
    Plain,
}

fn copy_batch<T>(
    parent: &OwnedFd,
    target: &Path,
    sources: CopySources<'_>,
    destination: CopyTarget<'_>,
    allow: impl Fn(&Path) -> io::Result<()>,
    verify: impl Fn(&OsStr) -> io::Result<()>,
    commit: impl FnOnce(&[String], CopyCounts) -> io::Result<T>,
) -> crate::CoreResult<T> {
    use std::ffi::CString;
    if matches!(sources, CopySources::Paths { paths: [], .. }) {
        return Err(invalid("Choose at least one source to copy.").into());
    }
    let pinned = fs::fstat(parent)?;
    let mut stage = Stage::for_copy(parent)?;

    let mut copied = vec![];
    let mut counts = CopyCounts::default();
    let mut reserved = HashSet::new();
    let mut plans = Vec::new();
    let mut add_staged = |stage: &Stage,
                          dest: String,
                          entry: CopyCounts,
                          reserved: &mut HashSet<String>|
     -> io::Result<()> {
        let name = CString::new(dest.as_str())?;
        counts.add(entry);
        plans.push((name.clone(), fingerprint(&stage.dir, &name)?));
        reserved.insert(dest.clone());
        copied.push(dest);
        Ok(())
    };
    if let CopySources::History(source) = sources {
        for version in &source.files {
            let name = Path::new(&version.path)
                .file_name()
                .and_then(OsStr::to_str)
                .ok_or_else(|| invalid("Invalid source filename."))?;
            safe_name(name)?;
            let dest = fresh_name(parent, &reserved, name)?;
            super::restore::prepare_file(&source.history, &stage.dir, &dest, version, 0o644)?;
            add_staged(
                &stage,
                dest,
                CopyCounts {
                    files: 1,
                    bytes: version.size_bytes,
                },
                &mut reserved,
            )?;
        }
    }
    if let CopySources::Paths { paths, owner } = sources {
        let (plain, recovery) = match destination {
            CopyTarget::Connected { state } => (false, Some((state, target))),
            CopyTarget::Plain => (true, None),
        };
        stage.copy_and_sync(recovery, |stage, sync, witness| {
            let policy = CopyPolicy {
                witness,
                sync,
                source_owner: owner,
                allow_top_link: plain,
                preserve_whole_tree: false,
                preserve_attributes: false,
                destination: (crate::portable::device(&pinned), pinned.st_ino),
                progress: None,
            };
            for source in paths {
                // Keep the relative selection in the error, including when an
                // intermediate folder disappeared. Never expose the owning root.
                let source_error = |error: crate::CoreError| {
                    if owner.is_some() && error.kind() == io::ErrorKind::NotFound {
                        crate::CoreError::with_kind(
                            error.kind(),
                            format!(
                                "Could not copy “{}” from the source Connected Folder. A file or folder was not found.",
                                source.display()
                            ),
                        )
                    } else {
                        error
                    }
                };
                let (physical, source_dir) = if let Some(owner) = owner {
                    owner.check_nested(source, true)?;
                    let (dir, _) = owner.parent(source).map_err(source_error)?;
                    (owner.path.join(source), dir)
                } else {
                    let source = std::path::absolute(source)?;
                    let base = source
                        .file_name()
                        .ok_or_else(|| invalid("Invalid source filename."))?;
                    let base_dir = std::fs::canonicalize(
                        source
                            .parent()
                            .ok_or_else(|| invalid("Invalid source parent."))?,
                    )?;
                    (base_dir.join(base), root_dir(&base_dir)?)
                };
                if path_reserved(source) || path_reserved(&physical) || target.starts_with(&physical) {
                    return Err(invalid(
                        "Select material outside the destination folder's ancestors and metadata.",
                    )
                    .into());
                }
                allow(&physical)?;
                let name = physical
                    .file_name()
                    .and_then(OsStr::to_str)
                    .ok_or_else(|| invalid("Invalid source filename."))?;
                if !plain {
                    safe_name(name)?;
                }
                let dest = fresh_name(parent, &reserved, name)?;
                let source_name = CString::new(name)?;
                let dest_name = CString::new(dest.as_str())?;

                let entry = copy_tree(
                    &policy,
                    &source_dir,
                    &source_name,
                    &stage.dir,
                    &dest_name,
                    0,
                )
                .map_err(source_error)?;
                add_staged(stage, dest, entry, &mut reserved)?;
            }
            Ok(())
        })?;
    }
    let mut published = 0;
    let result = (|| -> io::Result<T> {
        for (name, _) in &plans {
            verify(OsStr::from_bytes(name.as_bytes()))?;
            fs::renameat_with(
                &stage.dir,
                name.as_c_str(),
                parent,
                name.as_c_str(),
                RenameFlags::NOREPLACE,
            )?;
            published += 1;
        }
        fs::fsync(parent)?;
        commit(&copied, counts)
    })();
    match result {
        Ok(result) => Ok(result),
        Err(error) => {
            for (name, stamp) in plans[..published].iter().rev() {
                if fingerprint(parent, name)? != *stamp {
                    return Err(EntryProblem::RolledBackCopyChanged(error).into());
                }
                fs::renameat_with(
                    parent,
                    name.as_c_str(),
                    &stage.dir,
                    name.as_c_str(),
                    RenameFlags::NOREPLACE,
                )?;
                if fingerprint(&stage.dir, name)? != *stamp {
                    // If another app has already created a new item at the old
                    // name, keep both entries, including the changed copy.
                    let restore = fs::renameat_with(
                        &stage.dir,
                        name.as_c_str(),
                        parent,
                        name.as_c_str(),
                        RenameFlags::NOREPLACE,
                    );
                    if restore.is_err() {
                        stage.preserve = true;
                    }
                    return Err(EntryProblem::RolledBackEditPreserved(error).into());
                }
            }
            fs::fsync(parent)?;
            Err(error.into())
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamedEntry {
    pub from_path: String,
    pub path: String,
    pub prior_name: String,
    pub kind: &'static str,
    pub safety_checkpoint_id: String,
}

pub fn rename_entry(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    new_name: &str,
) -> crate::CoreResult<RenamedEntry> {
    safe_name(new_name)?;
    let to = path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(new_name);
    relocate(state, folder, path, &to, true)
}
/// Same-folder moves preserve the original filesystem entry and carry a targeted
/// inverse, even while a Worker turn is running.
pub fn move_entry(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    to_dir: &Path,
) -> crate::CoreResult<RenamedEntry> {
    if !to_dir.as_os_str().is_empty() {
        relative(to_dir)?;
    }
    let name = path
        .file_name()
        .ok_or_else(|| invalid("Choose a file or folder to move."))?;
    relocate(state, folder, path, &to_dir.join(name), false)
}
/// On case-insensitive APFS the requested spelling can resolve to the
/// original entry. A different hard link is still a real collision. Check
/// the directory's stored names and keep the atomic no-replace rename.
pub(super) fn spelling_change(scope: &Scope, from: &Path, to: &Path) -> crate::CoreResult<bool> {
    if !cfg!(target_os = "macos") || from == to || from.parent() != to.parent() {
        return Ok(false);
    }
    let (dir, old) = scope.parent(from)?;
    let new = to
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(|| invalid("Invalid rename."))?;
    if folded(&old) != folded(new) {
        return Ok(false);
    }
    let source = fs::statat(&dir, old.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
    let target = fs::statat(&dir, new, AtFlags::SYMLINK_NOFOLLOW)?;
    if (source.st_dev, source.st_ino) != (target.st_dev, target.st_ino) {
        return Ok(false);
    }
    let mut found = false;
    for row in fs::Dir::read_from(&dir)? {
        let entry = row?;
        let name = entry.file_name().to_bytes();
        if name == new.as_bytes() {
            return Ok(false);
        }
        found |= name == old.as_bytes();
    }
    Ok(found)
}

fn relocate(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    to: &Path,
    rename: bool,
) -> crate::CoreResult<RenamedEntry> {
    let scope = Scope::new(state, folder, true)?;
    let source = relative(path)?;
    let (dir, prior_name) = scope.parent(path)?;
    let (destination, new_name) = scope.parent(to)?;
    if to.starts_with(path) {
        return Err(invalid("Choose a different destination outside the item.").into());
    }
    scope.contains(to)?;
    if scope
        .nested
        .iter()
        .any(|p| p.starts_with(path) || p.starts_with(to))
    {
        return Err(invalid("This item contains a registered Connected Folder.").into());
    }
    let history = scope.write_history()?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let before = fs::statat(&dir, prior_name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
    let kind = match DiskType::from_raw_mode(before.st_mode) {
        DiskType::RegularFile | DiskType::Symlink => "file",
        DiskType::Directory => {
            scope.assert_own_dir(&child_dir(&dir, &prior_name)?)?;
            "folder"
        }
        _ => return Err(invalid("Choose a file or folder to rename.").into()),
    };
    if exists(&destination, &new_name)? && !(rename && spelling_change(&scope, path, to)?) {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::AlreadyExists,
            "That name already exists.",
        ));
    }
    let to_text = path_text(to)?;
    let cp = persist(
        &scope,
        &history,
        Capture::default(),
        Plan {
            kind: "targeted",
            reason: if rename { "pre_rename" } else { "pre_move" },
            label: Some(&format!(
                "Before {} {source}",
                if rename { "renaming" } else { "moving" }
            )),
            roots: vec![],
            delete: vec![],
            moves: vec![serde_json::json!({"fromPath":to_text,"toPath":source})],
        },
    )?;
    let id = cp.checkpoint.checkpoint_id;
    let old = std::ffi::CString::new(prior_name.as_str()).map_err(io::Error::other)?;
    let new = std::ffi::CString::new(new_name.as_str()).map_err(io::Error::other)?;
    let locations = || {
        check_parent(&scope, &dir, path, &folder.id)?;
        check_parent(&scope, &destination, to, &folder.id).map_err(io::Error::from)
    };
    let action = move_checked(
        state,
        &dir,
        &old,
        &destination,
        &new,
        || {
            locations()?;
            let current = fs::statat(&dir, old.as_c_str(), AtFlags::SYMLINK_NOFOLLOW)?;
            if current.st_dev != before.st_dev || current.st_ino != before.st_ino {
                return Err(invalid("The source changed before moving."));
            }
            Ok(())
        },
        locations,
    );
    match action {
        Ok(t) if t.original_removed => {}
        Ok(t) => {
            return Err(EntryProblem::OriginalPreserved {
                partly_removed: t.partly_removed,
                note: t.note,
            }
            .into());
        }
        Err(e) => {
            if !exists(&destination, &new_name)? {
                discard_checkpoint(&history, &id)?;
            }
            return Err(e);
        }
    }
    fs::fsync(&dir)?;
    fs::fsync(&destination)?;
    Ok(RenamedEntry {
        from_path: source.into(),
        path: to_text.into(),
        prior_name,
        kind,
        safety_checkpoint_id: id,
    })
}

mod transfer;
pub(super) use transfer::move_checked;
pub use transfer::{MovedPath, move_path};
pub(crate) use transfer::{
    VerifiedPair, discard_duplicate_with_verification, prepare_verified_copy,
};

mod conflicts;
pub use conflicts::move_back;
pub use conflicts::{
    ConflictChoice, ConflictItemSummary, ConflictPolicy, DepartureJournal, InsideChoice,
    InterruptedTransfer, TransferAnswer, TransferConflict, TransferReview,
    execute_receipted_transfer, execute_transfer, execute_transfer_with_progress,
    recover_pending_transfers, review_transfer, transfer_settled_folders,
};

pub use conflicts::{
    ArchiveReview, FileOperation, FileOperationStatus, PreparedArchive, prepare_compress,
    prepare_extract, review_extract,
};

pub use conflicts::recover_archive_work;

/// Pin the contents and identity of a file-manager item before a reversible
/// remove. Symlinks are entries of their own; mounted subtrees are refused.
pub fn entry_tree_stamp(path: &Path) -> crate::CoreResult<Vec<u8>> {
    let parent = crate::portable::root_dir_no_link(
        path.parent()
            .ok_or_else(|| invalid("Choose a file or folder."))?,
    )?;
    let name = std::ffi::CString::new(
        path.file_name()
            .ok_or_else(|| invalid("Missing name."))?
            .as_bytes(),
    )?;
    bounded_fingerprint(&parent, &name, 200_000)
}
