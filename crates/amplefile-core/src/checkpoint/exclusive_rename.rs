//! Prefer the filesystem's atomic no-replace operation. Some Linux filesystems
//! only provide plain rename, so claim an otherwise free name before using it.
use rustix::fs::{self, RenameFlags};
#[cfg(target_os = "linux")]
use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use std::{ffi::CStr, io, os::fd::OwnedFd};

pub(super) fn rename_exclusive(
    src: &OwnedFd,
    source: &CStr,
    dst: &OwnedFd,
    dest: &CStr,
    recheck: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    #[cfg(not(target_os = "linux"))]
    let _ = recheck;
    match fs::renameat_with(src, source, dst, dest, RenameFlags::NOREPLACE) {
        #[cfg(target_os = "linux")]
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOSYS)
            if crate::portable::same_mount(src, dst)? =>
        {
            rename_with_claim(src, source, dst, dest, recheck)
        }
        result => result.map_err(Into::into),
    }
}

#[cfg(target_os = "linux")]
fn rename_with_claim(
    src: &OwnedFd,
    source: &CStr,
    dst: &OwnedFd,
    dest: &CStr,
    recheck: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let before = fs::statat(src, source, AtFlags::SYMLINK_NOFOLLOW)?;
    let folder = FileType::from_raw_mode(before.st_mode) == FileType::Directory;
    let claim = if folder {
        fs::mkdirat(dst, dest, Mode::from_raw_mode(0o700))?;
        fs::statat(dst, dest, AtFlags::SYMLINK_NOFOLLOW)?
    } else {
        let file = fs::openat(
            dst,
            dest,
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        )?;
        fs::fstat(&file)?
    };
    let same = |dir, name, expected: &fs::Stat| {
        fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| stat.st_dev == expected.st_dev && stat.st_ino == expected.st_ino)
    };
    let result = (|| {
        recheck()?;
        if !same(src, source, &before) {
            return Err(io::Error::other(
                "The item changed while it was moving. Check both locations before trying again.",
            ));
        }
        if !same(dst, dest, &claim) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "The destination changed. Choose a new name and try again.",
            ));
        }
        fs::renameat(src, source, dst, dest)?;
        Ok(())
    })();
    if result.is_err() && same(dst, dest, &claim) {
        let flags = if folder {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        let _ = fs::unlinkat(dst, dest, flags);
    }
    result
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn fallback_claims_the_name_and_preserves_another_writers_entry() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path();
        let fd = crate::portable::root_dir(root)?;
        std::fs::create_dir(root.join("folder"))?;
        std::fs::write(root.join("folder/inside"), b"nested")?;
        std::fs::write(root.join("file"), b"original")?;
        std::fs::write(root.join("existing"), b"existing")?;

        let collision = rename_with_claim(&fd, c"file", &fd, c"existing", || Ok(()));
        assert_eq!(collision.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(root.join("existing"))?, b"existing");

        let race = rename_with_claim(&fd, c"file", &fd, c"target", || {
            std::fs::rename(root.join("target"), root.join("displaced"))?;
            std::fs::write(root.join("target"), b"new occupant")
        });
        assert_eq!(race.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(root.join("target"))?, b"new occupant");

        rename_with_claim(&fd, c"file", &fd, c"renamed", || Ok(()))?;
        rename_with_claim(&fd, c"folder", &fd, c"moved", || Ok(()))?;
        assert_eq!(std::fs::read(root.join("renamed"))?, b"original");
        assert_eq!(std::fs::read(root.join("moved/inside"))?, b"nested");
        assert!(!root.join("file").exists());
        assert!(!root.join("folder").exists());
        Ok(())
    }
}
