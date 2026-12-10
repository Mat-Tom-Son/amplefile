//! Prefer the filesystem's atomic no-replace operation. Some Linux filesystems
//! only provide plain rename, so claim an otherwise free name before using it.
use rustix::fs::{self, RenameFlags};
#[cfg(target_os = "linux")]
use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use std::{ffi::CStr, io, os::fd::OwnedFd, path::Path};

#[cfg(target_os = "linux")]
#[path = "exclusive_rename/claims.rs"]
mod claims;

pub(crate) fn recover(state: &Path) -> crate::CoreResult<()> {
    #[cfg(target_os = "linux")]
    claims::recover(state)?;
    #[cfg(not(target_os = "linux"))]
    let _ = state;
    Ok(())
}

pub fn rename_exclusive(
    state: &Path,
    src: &OwnedFd,
    source: &CStr,
    dst: &OwnedFd,
    dest: &CStr,
    recheck: impl FnOnce() -> io::Result<()>,
) -> crate::CoreResult<()> {
    #[cfg(not(target_os = "linux"))]
    let _ = (state, recheck);
    match fs::renameat_with(src, source, dst, dest, RenameFlags::NOREPLACE) {
        #[cfg(target_os = "linux")]
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOSYS)
            if crate::portable::same_mount(src, dst)? =>
        {
            rename_with_claim(state, src, source, dst, dest, recheck)
        }
        result => result.map_err(Into::into),
    }
}

#[cfg(target_os = "linux")]
fn rename_with_claim(
    state: &Path,
    src: &OwnedFd,
    source: &CStr,
    dst: &OwnedFd,
    dest: &CStr,
    recheck: impl FnOnce() -> io::Result<()>,
) -> crate::CoreResult<()> {
    let before = fs::statat(src, source, AtFlags::SYMLINK_NOFOLLOW)?;
    let folder = FileType::from_raw_mode(before.st_mode) == FileType::Directory;
    if folder {
        reject_descendant(&before, dst)?;
    }
    let log = claims::Log::open(state, dst)?;
    let proof = if folder {
        fs::mkdirat(dst, dest, Mode::from_raw_mode(0o700))?;
        claims::Proof::read(dst, dest, AtFlags::SYMLINK_NOFOLLOW)?
    } else {
        let file = fs::openat(
            dst,
            dest,
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC,
            Mode::from_raw_mode(0o600),
        )?;
        claims::Proof::read(&file, c"", AtFlags::EMPTY_PATH)?
    };
    let result = (|| {
        log.record(dst, dest, &proof)?;
        recheck()?;
        if !fs::statat(src, source, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|current| (current.st_dev, current.st_ino) == (before.st_dev, before.st_ino))
        {
            return Err(io::Error::other(
                "The item changed while it was moving. Check both locations before trying again.",
            ));
        }
        if !proof.matches(dst, dest)? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "The destination changed. Choose a new name and try again.",
            ));
        }
        // This filesystem has no atomic no-replace rename. A process that swaps
        // the name after this check can still race the plain rename below.
        fs::renameat(src, source, dst, dest)?;
        Ok(())
    })();
    if result.is_ok() || proof.remove_if_empty(dst, dest).is_ok() {
        let _ = log.finish(dst);
    }
    result.map_err(Into::into)
}

#[cfg(target_os = "linux")]
fn reject_descendant(source: &fs::Stat, destination: &OwnedFd) -> crate::CoreResult<()> {
    let mut current = fs::openat(
        destination,
        c".",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    loop {
        let identity = |stat: fs::Stat| (stat.st_dev, stat.st_ino);
        let here = identity(fs::fstat(&current)?);
        if here == (source.st_dev, source.st_ino) {
            return Err(rustix::io::Errno::INVAL.into());
        }
        let parent = fs::openat(
            &current,
            c"..",
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        if identity(fs::fstat(&parent)?) == here {
            return Ok(());
        }
        current = parent;
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{env, path::PathBuf, process::Command};

    const FIXTURE: &str = "AMPLEFILE_RENAME_CLAIM_FIXTURE";

    #[test]
    fn fallback_claims_the_name_and_preserves_another_writers_entry() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path();
        let fd = crate::portable::root_dir(root)?;
        std::fs::create_dir(root.join("folder"))?;
        std::fs::write(root.join("folder/inside"), b"nested")?;
        std::fs::write(root.join("file"), b"original")?;
        std::fs::write(root.join("existing"), b"existing")?;

        let collision = rename_with_claim(root, &fd, c"file", &fd, c"existing", || Ok(()));
        assert_eq!(collision.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(root.join("existing"))?, b"existing");

        let race = rename_with_claim(root, &fd, c"file", &fd, c"target", || {
            std::fs::rename(root.join("target"), root.join("displaced"))?;
            std::fs::write(root.join("target"), b"new occupant")
        });
        assert_eq!(race.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(root.join("target"))?, b"new occupant");

        rename_with_claim(root, &fd, c"file", &fd, c"renamed", || Ok(()))?;
        rename_with_claim(root, &fd, c"folder", &fd, c"moved", || Ok(()))?;
        assert_eq!(std::fs::read(root.join("renamed"))?, b"original");
        assert_eq!(std::fs::read(root.join("moved/inside"))?, b"nested");
        assert!(!root.join("file").exists());
        assert!(!root.join("folder").exists());
        Ok(())
    }

    #[test]
    fn moving_a_folder_into_itself_never_creates_a_placeholder() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path();
        let source = root.join("source");
        std::fs::create_dir(&source)?;
        let folder = std::fs::File::open(&source)?;
        let past = std::time::UNIX_EPOCH + std::time::Duration::from_secs(10);
        folder.set_times(std::fs::FileTimes::new().set_modified(past))?;
        let parent = crate::portable::root_dir(root)?;
        let destination = crate::portable::root_dir(&source)?;
        let failure = rename_exclusive(root, &parent, c"source", &destination, c"occupied", || {
            Ok(())
        })
        .unwrap_err();
        assert_eq!(
            failure.raw_os_error(),
            Some(rustix::io::Errno::INVAL.raw_os_error())
        );
        assert_eq!(folder.metadata()?.modified()?, past);
        assert!(!root.join("native-rename-claims").exists());
        assert_eq!(std::fs::read_dir(&source)?.count(), 0);
        Ok(())
    }

    #[test]
    fn startup_removes_only_unchanged_empty_claims() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path();
        let profile = root.join("profile");
        std::fs::create_dir(&profile)?;
        std::fs::write(root.join("source"), b"original file")?;
        std::fs::create_dir(root.join("folder"))?;
        std::fs::write(root.join("folder/a"), b"original child")?;
        for (target, directory) in [
            ("file-claim", false),
            ("folder-claim", true),
            ("edited", false),
            ("replaced", false),
            ("filled", true),
        ] {
            let exit = Command::new(env::current_exe()?)
                .args([
                    "--exact",
                    "checkpoint::exclusive_rename::tests::crash_after_claim",
                ])
                .env(FIXTURE, root)
                .env("AMPLEFILE_RENAME_CLAIM_TARGET", target)
                .env(
                    "AMPLEFILE_RENAME_CLAIM_SOURCE",
                    if directory { "folder" } else { "source" },
                )
                .status()?;
            assert_eq!(exit.code(), Some(94));
            assert!(root.join(target).exists());
        }
        std::fs::write(root.join("edited"), b"new data")?;
        std::fs::rename(root.join("replaced"), root.join("displaced"))?;
        std::fs::write(root.join("replaced"), b"")?;
        std::fs::write(root.join("filled/kept"), b"keep")?;
        std::fs::write(root.join("unrecorded"), b"")?;

        crate::recover_folder_edits(&profile)?;
        assert!(!root.join("file-claim").exists());
        assert!(!root.join("folder-claim").exists());
        assert_eq!(std::fs::read(root.join("edited"))?, b"new data");
        assert_eq!(std::fs::read(root.join("replaced"))?, b"");
        assert_eq!(std::fs::read(root.join("filled/kept"))?, b"keep");
        assert_eq!(std::fs::read(root.join("unrecorded"))?, b"");
        assert_eq!(std::fs::read(root.join("source"))?, b"original file");
        assert_eq!(std::fs::read(root.join("folder/a"))?, b"original child");
        Ok(())
    }

    #[test]
    fn crash_after_claim() -> io::Result<()> {
        let Some(root) = env::var_os(FIXTURE).map(PathBuf::from) else {
            return Ok(());
        };
        let fd = crate::portable::root_dir(&root)?;
        let src = std::ffi::CString::new(env::var("AMPLEFILE_RENAME_CLAIM_SOURCE").unwrap())?;
        let dst = std::ffi::CString::new(env::var("AMPLEFILE_RENAME_CLAIM_TARGET").unwrap())?;
        rename_with_claim(&root.join("profile"), &fd, &src, &fd, &dst, || {
            std::process::exit(94);
        })?;
        panic!("The rename did not reach the claim fault.");
    }
}
