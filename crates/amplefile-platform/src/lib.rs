//! Ordinary desktop file operations. Callers hold AmpleFile's ownership and
//! active-work reservation. Entries are identified without following the leaf.
mod error;
pub use error::{PlatformError, PlatformResult};
use rustix::fs::{self as unix, AtFlags, Mode, OFlags};
use std::{
    ffi::{CString, OsStr, OsString},
    fs, io,
    os::{
        fd::OwnedFd,
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    path::{Component, Path, PathBuf},
};
#[cfg(target_os = "linux")]
pub mod appimage;
#[cfg(target_os = "linux")]
pub mod installed_update;
#[cfg(target_os = "macos")]
pub mod mac_update;
#[cfg(target_os = "macos")]
pub mod open_with;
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
pub use open_target::{OpenFolders, OpenTarget};

pub fn checked_name(name: &OsStr) -> crate::PlatformResult<()> {
    let mut parts = Path::new(name).components();
    if !matches!((parts.next(),parts.next()),(Some(Component::Normal(v)),None) if v==name)
        || name.is_empty()
    {
        return Err(crate::PlatformError::with_kind(
            io::ErrorKind::InvalidInput,
            "Choose a filename without a path separator.",
        ));
    }
    Ok(())
}
pub fn directory(path: &Path) -> crate::PlatformResult<OwnedFd> {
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
    pub fn open(path: &Path) -> crate::PlatformResult<Self> {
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
    pub fn check(&self) -> crate::PlatformResult<()> {
        let held = unix::fstat(&self.parent)?;
        let current = fs::metadata(self.path.parent().ok_or_else(changed)?)?;
        let leaf = unix::statat(&self.parent, &self.name, AtFlags::SYMLINK_NOFOLLOW)?;
        if (held.st_dev as u64, held.st_ino as u64) != (current.dev(), current.ino())
            || (leaf.st_dev as u64, leaf.st_ino as u64) != (self.dev, self.ino)
        {
            return Err(changed().into());
        }
        Ok(())
    }
    pub fn move_into(
        &self,
        state: &Path,
        parent: &Path,
        name: &OsStr,
    ) -> crate::PlatformResult<PathBuf> {
        checked_name(name)?;
        let to = parent.canonicalize()?;
        let dest = directory(&to)?;
        let target = to.join(name);
        if self.path == target {
            self.check()?;
            return Ok(target);
        }
        self.check_destination(&to, &dest)?;
        amplefile_core::rename_exclusive(
            state,
            &self.parent,
            &CString::new(self.name.as_bytes())?,
            &dest,
            &CString::new(name.as_bytes())?,
            || self.check_destination(&to, &dest).map_err(Into::into),
        )?;
        unix::fsync(&dest)?;
        unix::fsync(&self.parent)?;
        Ok(target)
    }

    fn check_destination(&self, to: &Path, dest: &OwnedFd) -> crate::PlatformResult<()> {
        self.check()?;
        let held = unix::fstat(dest)?;
        let live = fs::metadata(to)?;
        if (held.st_dev as u64, held.st_ino as u64) != (live.dev(), live.ino()) {
            return Err(changed().into());
        }
        Ok(())
    }

    pub fn name(&self) -> &OsStr {
        &self.name
    }
}
pub fn create(parent: &Path, name: &OsStr, folder: bool) -> crate::PlatformResult<PathBuf> {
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
#[cfg(target_os = "macos")]
pub use drives::{MacMounts, MacVolumeBinding, MacVolumeMatch, mac_drives};

/// Remove only the named Trash member and directories on the same mount. An
/// open parent anchors each unlink, so a link in the tree never redirects it.
fn remove_selected_tree(entry: &Entry) -> crate::PlatformResult<()> {
    fn same_mount(parent: &OwnedFd, child: &OwnedFd) -> crate::PlatformResult<bool> {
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
    ) -> crate::PlatformResult<()> {
        if depth > 512 {
            return Err(crate::PlatformError::failure(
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
            return Err(changed().into());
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
                return Err(changed().into());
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
            return Err(changed().into());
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
#[cfg(target_os = "linux")]
pub use appearance_device::{kde_window_buttons, watch_device_appearance};
#[cfg(target_os = "linux")]
pub use window_buttons::{WindowButton, WindowButtons};

/// Side-by-side preview profile, command and installation identities.
pub use amplefile_core::identity;
