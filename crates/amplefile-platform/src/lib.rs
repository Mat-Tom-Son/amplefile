//! Ordinary desktop file operations. Callers hold AmpleFile's ownership and
//! active-work reservation. Entries are identified without following the leaf.
use rustix::fs::{self as unix, AtFlags, Mode, OFlags, RenameFlags};
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::{fd::OwnedFd, unix::fs::MetadataExt},
    path::{Component, Path, PathBuf},
};
pub mod system_trash;

pub fn checked_name(name: &OsStr) -> io::Result<()> {
    let mut parts = Path::new(name).components();
    if !matches!((parts.next(),parts.next()),(Some(Component::Normal(v)),None) if v==name)
        || name.is_empty()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose a filename without a path separator.",
        ));
    }
    Ok(())
}
pub fn directory(path: &Path) -> io::Result<OwnedFd> {
    Ok(unix::open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}
fn changed() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "The selected filesystem item changed. Refresh the folder.",
    )
}
pub struct Entry {
    pub path: PathBuf,
    parent: OwnedFd,
    name: OsString,
    dev: u64,
    ino: u64,
}
impl Entry {
    pub fn open(path: &Path) -> io::Result<Self> {
        let name = path
            .file_name()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Choose an item inside a folder.",
                )
            })?
            .to_owned();
        checked_name(&name)?;
        let parent_path = path.parent().ok_or_else(changed)?.canonicalize()?;
        let parent = directory(&parent_path)?;
        let stat = unix::statat(&parent, &name, AtFlags::SYMLINK_NOFOLLOW)?;
        Ok(Self {
            path: parent_path.join(&name),
            parent,
            name,
            dev: stat.st_dev as u64,
            ino: stat.st_ino as u64,
        })
    }
    pub fn check(&self) -> io::Result<()> {
        let held = unix::fstat(&self.parent)?;
        let current = fs::metadata(self.path.parent().ok_or_else(changed)?)?;
        let leaf = unix::statat(&self.parent, &self.name, AtFlags::SYMLINK_NOFOLLOW)?;
        if (held.st_dev as u64, held.st_ino as u64) != (current.dev(), current.ino())
            || (leaf.st_dev as u64, leaf.st_ino as u64) != (self.dev, self.ino)
        {
            return Err(changed());
        }
        Ok(())
    }
    pub fn move_into(&self, parent: &Path, name: &OsStr) -> io::Result<PathBuf> {
        checked_name(name)?;
        let to = parent.canonicalize()?;
        let dest = directory(&to)?;
        let target = to.join(name);
        if self.path == target {
            self.check()?;
            return Ok(target);
        }
        self.check()?;
        unix::renameat_with(
            &self.parent,
            &self.name,
            &dest,
            name,
            RenameFlags::NOREPLACE,
        )?;
        unix::fsync(&dest)?;
        unix::fsync(&self.parent)?;
        Ok(target)
    }
    pub fn name(&self) -> &OsStr {
        &self.name
    }
}
pub fn create(parent: &Path, name: &OsStr, folder: bool) -> io::Result<PathBuf> {
    checked_name(name)?;
    let path = parent.canonicalize()?;
    let dir = directory(&path)?;
    if folder {
        unix::mkdirat(&dir, name, Mode::from_raw_mode(0o777))?;
    } else {
        let file = unix::openat(
            &dir,
            name,
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o666),
        )?;
        unix::fsync(&file)?;
    }
    unix::fsync(&dir)?;
    Ok(path.join(name))
}
