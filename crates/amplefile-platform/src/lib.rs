//! Ordinary desktop file operations. Callers hold AmpleFile's ownership and
//! active-work reservation. Entries are identified without following the leaf.
use rustix::fs::{self as unix, AtFlags, Mode, OFlags, RenameFlags};
use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::{fd::OwnedFd, unix::fs::MetadataExt},
    path::{Component, Path, PathBuf},
};
#[cfg(target_os = "linux")]
pub mod appimage;
#[cfg(target_os = "linux")]
pub mod portal_file;
#[cfg(target_os = "linux")]
mod user_directories;
#[cfg(target_os = "linux")]
pub use user_directories::linux_user_directories;
mod open_target;
pub mod system_trash;
pub mod terminal;
pub mod unix_socket;
pub use open_target::OpenTarget;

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
    pub fn identity(&self) -> (u64, u64) {
        (self.dev, self.ino)
    }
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
        match unix::renameat_with(
            &self.parent,
            &self.name,
            &dest,
            name,
            RenameFlags::NOREPLACE,
        ) {
            #[cfg(target_os = "linux")]
            Err(
                rustix::io::Errno::INVAL | rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOSYS,
            ) if unix::fstat(&self.parent)?.st_dev == unix::fstat(&dest)?.st_dev => {
                self.move_over_claim(&to, &dest, name)?;
            }
            result => result?,
        }
        unix::fsync(&dest)?;
        unix::fsync(&self.parent)?;
        Ok(target)
    }
    #[cfg(target_os = "linux")]
    fn move_over_claim(&self, to: &Path, dest: &OwnedFd, name: &OsStr) -> io::Result<()> {
        let source = unix::statat(&self.parent, &self.name, AtFlags::SYMLINK_NOFOLLOW)?;
        let folder = unix::FileType::from_raw_mode(source.st_mode) == unix::FileType::Directory;
        let claim = if folder {
            unix::mkdirat(dest, name, Mode::from_raw_mode(0o700))?;
            unix::openat(
                dest,
                name,
                OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?
        } else {
            unix::openat(
                dest,
                name,
                OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
                Mode::from_raw_mode(0o600),
            )?
        };
        let proof = unix::fstat(&claim)?;
        let matches_claim = || {
            unix::statat(dest, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|current| {
                (
                    current.st_dev,
                    current.st_ino,
                    current.st_mode,
                    current.st_size,
                    current.st_ctime,
                    current.st_ctime_nsec,
                ) == (
                    proof.st_dev,
                    proof.st_ino,
                    proof.st_mode,
                    proof.st_size,
                    proof.st_ctime,
                    proof.st_ctime_nsec,
                )
            })
        };
        let result = (|| {
            self.check()?;
            let held = unix::fstat(dest)?;
            let live = fs::metadata(to)?;
            if (held.st_dev, held.st_ino) != (live.dev(), live.ino()) {
                return Err(changed());
            }
            if !matches_claim() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "The destination name changed.",
                ));
            }
            unix::renameat(&self.parent, &self.name, dest, name)?;
            Ok(())
        })();
        if result.is_err() && matches_claim() {
            let flags = if folder {
                AtFlags::REMOVEDIR
            } else {
                AtFlags::empty()
            };
            let _ = unix::unlinkat(dest, name, flags);
        }
        result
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

mod drives;
pub use drives::{Drive, DriveMount, EjectPlan, drives, mount_drive};

/// Remove only the named Trash member and directories on the same mount. An
/// open parent anchors each unlink, so a link in the tree never redirects it.
fn remove_selected_tree(entry: &Entry) -> io::Result<()> {
    fn same_mount(parent: &OwnedFd, child: &OwnedFd) -> io::Result<bool> {
        #[cfg(target_os = "linux")]
        {
            let mount = |fd: &OwnedFd| -> io::Result<u64> {
                let s = unix::statx(fd, "", AtFlags::EMPTY_PATH, unix::StatxFlags::MNT_ID)?;
                if !unix::StatxFlags::from_bits_retain(s.stx_mask)
                    .contains(unix::StatxFlags::MNT_ID)
                {
                    return Err(changed());
                }
                Ok(s.stx_mnt_id)
            };
            Ok(mount(parent)? == mount(child)?)
        }
        #[cfg(target_os = "macos")]
        {
            Ok(unix::fstat(parent)?.st_dev == unix::fstat(child)?.st_dev)
        }
    }
    use std::os::unix::ffi::OsStrExt;
    fn remove(
        parent: &OwnedFd,
        name: &OsStr,
        expected: (u64, u64),
        depth: usize,
    ) -> io::Result<()> {
        if depth > 512 {
            return Err(io::Error::other(
                "Trash item exceeds the directory depth limit.",
            ));
        }
        let stat = || unix::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW);
        let first = stat()?;
        let key = |s: &unix::Stat| {
            #[cfg(target_os = "linux")]
            {
                (s.st_dev, s.st_ino)
            }
            #[cfg(target_os = "macos")]
            {
                (s.st_dev as u64, s.st_ino)
            }
        };
        if key(&first) != expected {
            return Err(changed());
        }
        let mut flag = AtFlags::empty();
        if unix::FileType::from_raw_mode(first.st_mode) == unix::FileType::Directory {
            let dir = unix::openat(
                parent,
                name,
                OFlags::NOFOLLOW | OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            if key(&unix::fstat(&dir)?) != expected || !same_mount(parent, &dir)? {
                return Err(changed());
            }
            for child in unix::Dir::read_from(&dir)? {
                let child = child?;
                let name = child.file_name().to_bytes();
                if name == b"." || name == b".." {
                    continue;
                }
                let name = OsStr::from_bytes(name);
                let info = unix::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
                remove(&dir, name, key(&info), depth + 1)?;
            }
            flag = AtFlags::REMOVEDIR;
        }
        if key(&stat()?) != expected {
            return Err(changed());
        }
        unix::unlinkat(parent, name, flag)?;
        Ok(())
    }
    remove(&entry.parent, entry.name(), entry.identity(), 0)
}

mod appearance_device;
#[cfg(target_os = "linux")]
pub mod linux_file_manager;
#[cfg(target_os = "linux")]
pub mod linux_notifications;
#[cfg(target_os = "linux")]
pub mod linux_power;
#[cfg(target_os = "linux")]
mod window_buttons;
pub use appearance_device::DeviceAppearance;
#[cfg(target_os = "macos")]
pub use appearance_device::device_appearance;
#[cfg(target_os = "linux")]
pub use appearance_device::{kde_window_buttons, watch_device_appearance};
#[cfg(target_os = "linux")]
pub use window_buttons::{WindowButton, WindowButtons};

/// Side-by-side preview profile, command and installation identities.
pub use amplefile_core::identity;
