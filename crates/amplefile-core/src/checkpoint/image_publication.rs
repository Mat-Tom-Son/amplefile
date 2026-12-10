//! Publish a generated image under the same Connected Folder path and History
//! locks as file operations. A provider may only replace the file pinned
//! before it started.
use super::*;
use entries::{Stage, check_parent, target_folder};
use rustix::fs::{Access, Gid, Mode, OFlags, RenameFlags, Uid};
use std::{collections::BTreeMap, ffi::OsString, io::Write};
use xattr::FileExt;

fn changed() -> io::Error {
    invalid("The image destination changed. Choose the file again and retry.")
}

pub struct ImagePublication {
    requested: PathBuf,
    ancestor: PathBuf,
    root: (u64, u64),
    directory: (u64, u64),
    original: Option<fs::Stat>,
}

fn directory_id(fd: &OwnedFd) -> crate::CoreResult<(u64, u64)> {
    let s = fs::fstat(fd)?;
    Ok((s.st_dev, s.st_ino))
}

fn ordinary_file(dir: &OwnedFd, name: &str) -> crate::CoreResult<Option<fs::Stat>> {
    let file = optional(fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(Into::into))?;
    if file.as_ref().is_some_and(|s| {
        DiskType::from_raw_mode(s.st_mode) != DiskType::RegularFile || s.st_nlink != 1
    }) {
        return Err(invalid("Choose an ordinary image file with a single link.").into());
    }
    Ok(file)
}

fn same_file(a: &fs::Stat, b: &fs::Stat) -> bool {
    (a.st_dev, a.st_ino, a.st_ctime, a.st_ctime_nsec, a.st_nlink)
        == (b.st_dev, b.st_ino, b.st_ctime, b.st_ctime_nsec, b.st_nlink)
}

fn deepest_existing(scope: &Scope, path: &Path) -> crate::CoreResult<(OwnedFd, PathBuf)> {
    let mut dir = rustix::io::dup(&scope.root)?;
    let mut ancestor = PathBuf::new();
    for part in path.components() {
        let Component::Normal(name) = part else {
            return Err(changed().into());
        };
        let name = name.to_str().ok_or_else(changed)?;
        let Some(next) = optional(child_dir(&dir, name))? else {
            break;
        };
        scope.assert_own_dir(&next)?;
        dir = next;
        ancestor.push(name);
    }
    Ok((dir, ancestor))
}

fn check_path(path: &Path) -> crate::CoreResult<()> {
    relative(path)?;
    crate::validate_picture_git_path(path)
}

fn management_scope(state: &Path) -> crate::CoreResult<Scope> {
    let lease = crate::portable::root_dir_no_link(state)?;
    fs::flock(&lease, FlockOperation::LockShared)?;
    let root = child_dir(&lease, "management")?;
    let path = state.join("management");
    let raw = registry_data(state)?.1;
    let nested = raw
        .connected_folders
        .iter()
        .filter_map(|folder| folder.root.strip_prefix(&path).ok().map(Path::to_owned))
        .collect();
    let nested_ids = raw
        .connected_folders
        .iter()
        .filter_map(|folder| {
            let meta = std::fs::metadata(&folder.root).ok()?;
            Some((meta.dev(), meta.ino()))
        })
        .collect();
    Ok(Scope {
        _state_lease: Some(lease),
        root,
        nested,
        nested_ids,
        id: String::new(),
        path,
        folder_state: None,
        agent_chats: false,
    })
}

impl ImagePublication {
    pub fn prepare(
        state: &Path,
        folder: &ConnectedFolder,
        requested: &Path,
        replace_named_image: bool,
    ) -> crate::CoreResult<Self> {
        Self::prepare_in(
            &Scope::new(state, folder, false)?,
            requested,
            replace_named_image,
        )
    }

    /// The AmpleFile Agent saves only in its own profile's management folder.
    pub fn prepare_agent(
        state: &Path,
        requested: &Path,
        replace_named_image: bool,
    ) -> crate::CoreResult<Self> {
        Self::prepare_in(&management_scope(state)?, requested, replace_named_image)
    }

    fn prepare_in(
        scope: &Scope,
        requested: &Path,
        replace_named_image: bool,
    ) -> crate::CoreResult<Self> {
        check_path(requested)?;
        let parent = requested.parent().ok_or_else(changed)?;
        scope.contains(requested)?;
        scope.assert_own_dir(&scope.root)?;
        let (dir, ancestor) = deepest_existing(scope, parent)?;
        let original = if replace_named_image && ancestor == parent {
            ordinary_file(
                &dir,
                requested
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(changed)?,
            )?
        } else {
            None
        };
        Ok(Self {
            requested: requested.to_owned(),
            ancestor,
            root: directory_id(&scope.root)?,
            directory: directory_id(&dir)?,
            original,
        })
    }

    pub fn publish(
        self,
        state: &Path,
        folder: &ConnectedFolder,
        path: &Path,
        bytes: &[u8],
        ready: impl FnOnce() -> io::Result<()>,
    ) -> crate::CoreResult<()> {
        let scope = Scope::new(state, folder, true)?;
        let history = scope.history(true)?.ok_or_else(changed)?;
        fs::flock(&history, FlockOperation::LockExclusive)?;
        self.publish_in(&scope, Some(&folder.id), path, bytes, ready)
    }

    pub fn publish_agent(
        self,
        state: &Path,
        path: &Path,
        bytes: &[u8],
        ready: impl FnOnce() -> io::Result<()>,
    ) -> crate::CoreResult<()> {
        self.publish_in(&management_scope(state)?, None, path, bytes, ready)
    }

    fn publish_in(
        self,
        scope: &Scope,
        connected_folder: Option<&str>,
        path: &Path,
        bytes: &[u8],
        ready: impl FnOnce() -> io::Result<()>,
    ) -> crate::CoreResult<()> {
        check_path(path)?;
        let parent = path.parent().ok_or_else(changed)?;
        if Some(parent) != self.requested.parent() {
            return Err(changed().into());
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(changed)?;
        scope.assert_own_dir(&scope.root)?;
        let check_location = || {
            let (dir, ancestor) = deepest_existing(scope, &self.ancestor)?;
            if directory_id(&scope.root)? != self.root
                || ancestor != self.ancestor
                || directory_id(&dir)? != self.directory
            {
                return Err(changed());
            }
            Ok(())
        };
        check_location()?;
        let (dir, mut parents) = target_folder(scope, parent)?;
        let original = self.original.filter(|_| path == self.requested);
        let check_original = |expected: &fs::Stat| {
            if ordinary_file(&dir, name)?
                .as_ref()
                .is_none_or(|actual| !same_file(expected, actual))
            {
                return Err(changed());
            }
            Ok(())
        };
        let stage = Stage::new(&dir)?;
        let mut output = File::from(fs::openat(
            &stage.dir,
            "image",
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
            Mode::from_raw_mode(if original.is_some() { 0o600 } else { 0o666 }),
        )?);
        output.write_all(bytes)?;
        if let Some(expected) = &original {
            check_original(expected)?;
            fs::accessat(&dir, name, Access::WRITE_OK, AtFlags::EACCESS)?;
            let source = file_at(&dir, name)?;
            if !same_file(expected, &fs::fstat(&source)?) {
                return Err(changed().into());
            }
            preserve_metadata(&source, &output).map_err(|_| {
                invalid("Could not preserve the existing image’s Linux file information. Choose a new file name.")
            })?;
        }
        output.sync_all()?;
        if let Some(id) = connected_folder {
            check_parent(scope, &dir, path, id)?;
        } else {
            let current_root = crate::portable::root_dir_no_link(&scope.path)?;
            let (current_parent, _) = scope.parent(path)?;
            if directory_id(&current_root)? != self.root
                || directory_id(&current_parent)? != directory_id(&dir)?
            {
                return Err(changed().into());
            }
        }
        check_location()?;
        ready()?;
        if let Some(expected) = &original {
            check_original(expected)?;
            fs::renameat(&stage.dir, "image", &dir, name)?;
        } else {
            fs::renameat_with(&stage.dir, "image", &dir, name, RenameFlags::NOREPLACE).map_err(
                |error| {
                    if error == rustix::io::Errno::EXIST {
                        invalid(&format!(
                            "{} already exists. Choose a new image file name.",
                            path.display()
                        ))
                    } else {
                        error.into()
                    }
                },
            )?;
        }
        parents.keep();
        fs::fsync(&dir)?;
        Ok(())
    }
}

fn attributes(file: &File) -> crate::CoreResult<BTreeMap<OsString, Vec<u8>>> {
    let mut attrs = BTreeMap::new();
    match file.list_xattr() {
        Ok(names) => {
            for name in names {
                let value = file.get_xattr(&name)?.ok_or_else(changed)?;
                attrs.insert(name, value);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {}
        Err(error) => return Err(error.into()),
    }
    Ok(attrs)
}

fn preserve_metadata(source: &File, staged: &File) -> crate::CoreResult<()> {
    let flags = |file: &File| match fs::ioctl_getflags(file) {
        Ok(value) => Ok(value.bits()),
        Err(rustix::io::Errno::NOTTY | rustix::io::Errno::OPNOTSUPP) => Ok(0),
        Err(error) => Err(io::Error::from(error)),
    };
    let identity = |file: &File| file.metadata().map(|s| (s.uid(), s.gid(), s.mode()));
    let (uid, gid, mode) = identity(source)?;
    let original = attributes(source)?;
    if mode & 0o6000 != 0
        || ["security.capability", "security.ima", "security.evm"]
            .iter()
            .any(|name| original.contains_key(std::ffi::OsStr::new(name)))
        || flags(source)? != flags(staged)?
    {
        return Err(changed().into());
    }
    let (staged_uid, staged_gid, _) = identity(staged)?;
    if (uid, gid) != (staged_uid, staged_gid) {
        fs::fchown(staged, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid)))?;
    }
    fs::fchmod(staged, Mode::from_raw_mode(mode & 0o7777))?;
    let current = attributes(staged)?;
    for name in current.keys().filter(|name| !original.contains_key(*name)) {
        staged.remove_xattr(name)?;
    }
    for (name, value) in &original {
        if current.get(name) != Some(value) {
            staged.set_xattr(name, value)?;
        }
    }
    if identity(staged)? != (uid, gid, mode) || attributes(staged)? != original {
        return Err(changed().into());
    }
    Ok(())
}
