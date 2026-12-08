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

fn directory_id(fd: &OwnedFd) -> io::Result<(u64, u64)> {
    let s = fs::fstat(fd)?;
    Ok((s.st_dev, s.st_ino))
}

fn ordinary_file(dir: &OwnedFd, name: &str) -> io::Result<Option<fs::Stat>> {
    let file = optional(fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(Into::into))?;
    if file.as_ref().is_some_and(|s| {
        DiskType::from_raw_mode(s.st_mode) != DiskType::RegularFile || s.st_nlink != 1
    }) {
        return Err(invalid("Choose an ordinary image file with a single link."));
    }
    Ok(file)
}

fn same_file(a: &fs::Stat, b: &fs::Stat) -> bool {
    (a.st_dev, a.st_ino, a.st_ctime, a.st_ctime_nsec, a.st_nlink)
        == (b.st_dev, b.st_ino, b.st_ctime, b.st_ctime_nsec, b.st_nlink)
}

fn deepest_existing(scope: &Scope, path: &Path) -> io::Result<(OwnedFd, PathBuf)> {
    let mut dir = rustix::io::dup(&scope.root)?;
    let mut ancestor = PathBuf::new();
    for part in path.components() {
        let Component::Normal(name) = part else {
            return Err(changed());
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

fn check_path(path: &Path) -> io::Result<()> {
    let text = relative(path)?;
    if text
        .split('/')
        .any(|component| component.eq_ignore_ascii_case(".git"))
    {
        return Err(invalid("Choose an image path outside hidden Git folders."));
    }
    Ok(())
}

impl ImagePublication {
    pub fn prepare(
        state: &Path,
        folder: &ConnectedFolder,
        requested: &Path,
        replace_named_image: bool,
    ) -> io::Result<Self> {
        check_path(requested)?;
        let parent = requested.parent().ok_or_else(changed)?;
        let scope = Scope::new(state, folder, false)?;
        scope.contains(requested)?;
        let (dir, ancestor) = deepest_existing(&scope, parent)?;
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
    ) -> io::Result<()> {
        check_path(path)?;
        let parent = path.parent().ok_or_else(changed)?;
        if Some(parent) != self.requested.parent() {
            return Err(changed());
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(changed)?;
        let scope = Scope::new(state, folder, true)?;
        let history = scope.history(true)?.ok_or_else(changed)?;
        fs::flock(&history, FlockOperation::LockExclusive)?;
        let check_location = || {
            let (dir, ancestor) = deepest_existing(&scope, &self.ancestor)?;
            if directory_id(&scope.root)? != self.root
                || ancestor != self.ancestor
                || directory_id(&dir)? != self.directory
            {
                return Err(changed());
            }
            Ok(())
        };
        check_location()?;
        let (dir, mut parents) = target_folder(&scope, parent)?;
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
                return Err(changed());
            }
            preserve_metadata(&source, &output).map_err(|_| {
                invalid("Could not preserve the existing image’s Linux file information. Choose a new file name.")
            })?;
        }
        output.sync_all()?;
        check_parent(&scope, &dir, path, &folder.id)?;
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

fn attributes(file: &File) -> io::Result<BTreeMap<OsString, Vec<u8>>> {
    let mut attrs = BTreeMap::new();
    match file.list_xattr() {
        Ok(names) => {
            for name in names {
                let value = file.get_xattr(&name)?.ok_or_else(changed)?;
                attrs.insert(name, value);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {}
        Err(error) => return Err(error),
    }
    Ok(attrs)
}

fn preserve_metadata(source: &File, staged: &File) -> io::Result<()> {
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
        return Err(changed());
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
        return Err(changed());
    }
    Ok(())
}
