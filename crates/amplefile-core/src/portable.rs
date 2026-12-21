use rustix::fs::{self, Mode, OFlags};
mod file_sync;
pub(crate) use file_sync::{FileSync, local_apfs};
use std::{
    ffi::{CStr, OsStr},
    fs::File,
    io::{self, Read},
    os::fd::{AsFd, OwnedFd},
    path::Path,
};

pub(crate) fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Anchor metadata reads at open directories. Neither a swapped metadata directory
/// nor a linked transcript can redirect a Chat read across a folder boundary.
pub(crate) fn root_dir(root: &Path) -> crate::CoreResult<OwnedFd> {
    Ok(fs::open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

pub(crate) fn root_dir_no_link(root: &Path) -> crate::CoreResult<OwnedFd> {
    Ok(fs::open(
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
        Mode::empty(),
    )?)
}

pub(crate) fn child_dir(parent: &OwnedFd, name: &str) -> crate::CoreResult<OwnedFd> {
    Ok(fs::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?)
}

pub(crate) fn file_at(parent: &OwnedFd, name: &str) -> crate::CoreResult<File> {
    let fd = fs::openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let file = File::from(fd);
    if !file.metadata()?.is_file() {
        return Err(invalid("AmpleFile expected a regular file.").into());
    }
    Ok(file)
}

pub(crate) fn json_at<T: serde::de::DeserializeOwned>(
    parent: &OwnedFd,
    name: &str,
    limit: usize,
) -> crate::CoreResult<T> {
    let file = file_at(parent, name)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("AmpleFile metadata exceeds its size limit.").into());
    }
    serde_json::from_slice(&bytes).map_err(crate::CoreError::from)
}

pub(crate) fn optional<T, E: Into<crate::CoreError>>(
    result: Result<T, E>,
) -> crate::CoreResult<Option<T>> {
    match result.map_err(Into::into) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn filenames(dir: &OwnedFd) -> crate::CoreResult<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::Dir::read_from(dir)? {
        let entry = entry?;
        let name: &CStr = entry.file_name();
        if let Ok(name) = name.to_str() {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

pub(crate) fn ensure_dir_at(parent: &OwnedFd, name: &str) -> crate::CoreResult<OwnedFd> {
    match child_dir(parent, name) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match fs::mkdirat(parent, name, Mode::from_raw_mode(0o700)) {
                Ok(()) => fs::fsync(parent)?,
                Err(rustix::io::Errno::EXIST) => {}
                Err(error) => return Err(error.into()),
            }
            child_dir(parent, name)
        }
        result => result,
    }
}

pub(crate) fn atomic_json<T: serde::Serialize>(
    dir: &OwnedFd,
    name: &str,
    value: &T,
    replace: bool,
) -> crate::CoreResult<()> {
    use std::io::Write;
    atomic_file(dir, name, replace, |file| {
        serde_json::to_writer_pretty(&mut *file, value)?;
        file.write_all(b"\n")
    })
}

/// Publish a private file atomically and sync its containing directory.
pub fn write_atomic(path: &Path, data: &[u8]) -> crate::CoreResult<()> {
    use std::io::Write;
    write_atomic_with(path, |file| file.write_all(data))
}

/// Stream a replacement into the same directory before publishing it.
pub fn write_atomic_with<T>(
    path: &Path,
    fill: impl FnOnce(&mut File) -> io::Result<T>,
) -> crate::CoreResult<T> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing store folder."))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing store file name."))?;
    atomic_file(&root_dir(parent)?, name, true, fill)
}

pub(crate) fn atomic_file<T, N: AsRef<OsStr> + ?Sized>(
    dir: &OwnedFd,
    name: &N,
    replace: bool,
    fill: impl FnOnce(&mut File) -> io::Result<T>,
) -> crate::CoreResult<T> {
    atomic_file_with_sync(dir, name, replace, &FileSync::EACH_ENTRY, fill)
}

pub(crate) fn atomic_file_with_sync<T, N: AsRef<OsStr> + ?Sized>(
    dir: &OwnedFd,
    name: &N,
    replace: bool,
    sync: &FileSync,
    fill: impl FnOnce(&mut File) -> io::Result<T>,
) -> crate::CoreResult<T> {
    let name = name.as_ref();
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let (tmp, mut file) = loop {
        let tmp = format!(
            ".amplefile-{}-{}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        match fs::openat(
            dir,
            &*tmp,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        ) {
            Ok(fd) => break (tmp, File::from(fd)),
            Err(rustix::io::Errno::EXIST) => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let write = || -> io::Result<T> {
        let value = fill(&mut file)?;
        sync.entry(&file)?;
        if replace {
            fs::renameat(dir, tmp.as_str(), dir, name)?
        } else {
            match fs::renameat_with(dir, tmp.as_str(), dir, name, fs::RenameFlags::NOREPLACE) {
                #[cfg(target_os = "linux")]
                Err(
                    rustix::io::Errno::INVAL
                    | rustix::io::Errno::OPNOTSUPP
                    | rustix::io::Errno::NOSYS,
                ) => {
                    // The temporary file is complete. Linking publishes it at
                    // the unused name without exposing a partially written record.
                    fs::linkat(dir, tmp.as_str(), dir, name, fs::AtFlags::empty())?;
                    fs::unlinkat(dir, tmp.as_str(), fs::AtFlags::empty())?;
                }
                result => result?,
            }
        }
        fs::fsync(dir)?;
        Ok(value)
    };
    let result = write();
    if result.is_err() {
        let _ = fs::unlinkat(dir, tmp.as_str(), fs::AtFlags::empty());
    }
    result.map_err(Into::into)
}

/// Darwin stores extended ACLs separately from POSIX modes and xattrs.
/// A live descriptor avoids following a replacement name during verification.
#[cfg(target_os = "macos")]
pub(crate) fn has_mac_acl(file: impl AsFd) -> io::Result<bool> {
    use std::{
        ffi::{c_int, c_void},
        os::fd::AsRawFd,
    };
    unsafe extern "C" {
        fn acl_get_fd(fd: c_int) -> *mut c_void;
        fn acl_free(acl: *mut c_void) -> c_int;
    }
    // SAFETY: the borrowed descriptor stays open through the system call.
    let acl = unsafe { acl_get_fd(file.as_fd().as_raw_fd()) };
    if acl.is_null() {
        let error = io::Error::last_os_error();
        // On an open descriptor Darwin returns ENOENT for an absent ACL.
        // Other errors cannot establish that the access policy is ordinary.
        return if error.kind() == io::ErrorKind::NotFound {
            Ok(false)
        } else {
            Err(error)
        };
    }
    // SAFETY: acl_get_fd returned an owned, non-null ACL. Release it once.
    unsafe { acl_free(acl) };
    Ok(true)
}

#[cfg(target_os = "macos")]
pub(crate) fn is_apfs(volume: &fs::StatFs) -> bool {
    volume.f_fstypename.map(|c| c as u8).starts_with(b"apfs\0")
}

/// macOS device numbers are signed 32-bit values, Linux uses u64.
pub(crate) fn device(st: &rustix::fs::Stat) -> u64 {
    #[cfg(target_os = "macos")]
    {
        st.st_dev as u64
    }
    #[cfg(not(target_os = "macos"))]
    {
        st.st_dev
    }
}

/// Persistent filesystem identity for an open directory when the OS supplies one.
/// On Linux (notably Btrfs subvolumes and removable mounts), `st_dev` is an
/// ephemeral mount number that can change across reboots, whereas
/// `fstatvfs().f_fsid` is derived from the persistent filesystem UUID.
pub(crate) fn filesystem_id(dir: &OwnedFd) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        fs::fstatvfs(dir)
            .ok()
            .map(|stats| stats.f_fsid)
            .filter(|id| *id != 0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        None
    }
}

pub(crate) fn path_filesystem_id(path: &Path) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        fs::statvfs(path)
            .ok()
            .map(|stats| stats.f_fsid)
            .filter(|id| *id != 0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        None
    }
}
pub(crate) fn directory_identity(dir: &OwnedFd) -> crate::CoreResult<(u64, u64)> {
    let stat = fs::fstat(dir)?;
    Ok((device(&stat), stat.st_ino))
}

pub(crate) fn same_mount(parent: impl AsFd, child: impl AsFd) -> crate::CoreResult<bool> {
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{AtFlags, StatxFlags, statx};
        let id = |fd: std::os::fd::BorrowedFd<'_>| -> io::Result<u64> {
            let status = statx(fd, "", AtFlags::EMPTY_PATH, StatxFlags::MNT_ID)?;
            if !StatxFlags::from_bits_retain(status.stx_mask).contains(StatxFlags::MNT_ID) {
                return Err(invalid("The filesystem cannot verify its mount identity."));
            }
            Ok(status.stx_mnt_id)
        };
        Ok(id(parent.as_fd())? == id(child.as_fd())?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(rustix::fs::fstat(parent)?.st_dev == rustix::fs::fstat(child)?.st_dev)
    }
}

#[cfg(test)]
mod atomic_write_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn an_incomplete_write_leaves_the_published_file_intact() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("record");
        write_atomic(&target, b"previous")?;

        let error = write_atomic_with(&target, |file| -> io::Result<()> {
            file.write_all(b"incomplete")?;
            Err(io::Error::other("fixture interrupted"))
        })
        .expect_err("an interrupted update must fail");
        assert_eq!(error.to_string(), "fixture interrupted");
        assert_eq!(std::fs::read(&target)?, b"previous");
        assert_eq!(std::fs::read_dir(directory.path())?.count(), 1);

        write_atomic(&target, b"finished")?;
        assert_eq!(std::fs::read(&target)?, b"finished");
        Ok(())
    }
}
