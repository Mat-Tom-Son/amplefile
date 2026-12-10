//! Settings → Search controls a profile's rebuildable caches. The released
//! presence marker also journals an interrupted erasure across restarts.
use super::*;
const OFF: &str = "search-index-off";
pub(super) fn enabled_at(root: &OwnedFd) -> crate::CoreResult<bool> {
    Ok(optional(fs::statat(root, OFF, AtFlags::SYMLINK_NOFOLLOW).map_err(Into::into))?.is_none())
}
pub fn smart_search_master_enabled(state: &Path) -> crate::CoreResult<bool> {
    match optional(root_dir(state).map_err(Into::into))? {
        Some(root) => enabled_at(&root),
        None => Ok(true),
    }
}
pub(super) fn lock(parent: &OwnedFd, name: &str) -> crate::CoreResult<OwnedFd> {
    let fd = fs::openat(
        parent,
        name,
        fs::OFlags::CREATE
            | fs::OFlags::RDWR
            | fs::OFlags::CLOEXEC
            | fs::OFlags::NOFOLLOW
            | fs::OFlags::NONBLOCK,
        fs::Mode::from_raw_mode(0o600),
    )?;
    let st = fs::fstat(&fd)?;
    if DiskType::from_raw_mode(st.st_mode) != DiskType::RegularFile || st.st_nlink != 1 {
        return Err(invalid("Invalid Smart Search lock.").into());
    }
    Ok(fd)
}
pub(super) struct RefreshLease(OwnedFd);

impl RefreshLease {
    pub(super) fn acquire(
        record: &OwnedFd,
        cancelled: &dyn Fn() -> bool,
    ) -> crate::CoreResult<Self> {
        let fd = lock(record, REFRESH_LOCK)?;
        loop {
            if cancelled() {
                return Err(crate::CoreError::with_kind(
                    io::ErrorKind::Interrupted,
                    "Indexing stopped.",
                ));
            }
            match fs::flock(&fd, FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => return Ok(Self(fd)),
                Err(rustix::io::Errno::WOULDBLOCK) => std::thread::sleep(Duration::from_millis(50)),
                Err(error) => return Err(error.into()),
            }
        }
    }
}

impl Drop for RefreshLease {
    fn drop(&mut self) {
        // A child between fork and exec still shares this open file description.
        let _ = rustix::io::retry_on_intr(|| fs::flock(&self.0, FlockOperation::Unlock));
    }
}

fn erase(record: &OwnedFd) -> crate::CoreResult<()> {
    let fd = lock(record, REFRESH_LOCK)?;
    fs::flock(&fd, FlockOperation::LockExclusive)?;
    let _lease = RefreshLease(fd);
    let Some(named) =
        optional(fs::statat(record, "index", AtFlags::SYMLINK_NOFOLLOW).map_err(Into::into))?
    else {
        return Ok(());
    };
    if DiskType::from_raw_mode(named.st_mode) == DiskType::Symlink {
        fs::unlinkat(record, "index", AtFlags::empty())?;
        fs::fsync(record)?;
        return Ok(());
    }
    let index = child_dir(record, "index")?;
    if !crate::portable::same_mount(record, &index)? {
        return Err(invalid("The index directory is a mounted filesystem.").into());
    }
    // Wait for ranked reads to close their SQLite handles as well as refreshes.
    fs::flock(&index, FlockOperation::LockExclusive)?;
    match fs::unlinkat(record, progress::SNAPSHOT, AtFlags::empty()) {
        Ok(()) | Err(rustix::io::Errno::NOENT) => {}
        Err(error) => return Err(error.into()),
    }
    let before = fs::fstat(&index)?;
    let check = || -> io::Result<()> {
        let st = fs::statat(record, "index", AtFlags::SYMLINK_NOFOLLOW)?;
        if st.st_dev != before.st_dev || st.st_ino != before.st_ino {
            return Err(invalid("The search cache changed during removal."));
        }
        Ok(())
    };
    check()?;
    for file in INDEX_FILES.into_iter().chain([SCAN_DB]) {
        match fs::unlinkat(&index, file, AtFlags::empty()) {
            Ok(()) | Err(rustix::io::Errno::NOENT) => {}
            Err(e) => return Err(e.into()),
        }
    }
    fs::fsync(&index)?;
    check()?;
    match fs::unlinkat(record, "index", AtFlags::REMOVEDIR) {
        Ok(()) => fs::fsync(record)?,
        Err(rustix::io::Errno::NOTEMPTY | rustix::io::Errno::EXIST) => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
}
fn erase_all(root: &OwnedFd) -> crate::CoreResult<()> {
    let Some(state) = optional(child_dir(root, "state"))? else {
        return Ok(());
    };
    if let Some(dir) = optional(child_dir(&state, "connected-folders"))? {
        for e in fs::Dir::read_from(&dir)? {
            let e = e?;
            let n = e.file_name();
            if matches!(n.to_bytes(), b"." | b"..") {
                continue;
            }
            let stat = fs::statat(&dir, n, AtFlags::SYMLINK_NOFOLLOW)?;
            if DiskType::from_raw_mode(stat.st_mode) == DiskType::Directory {
                let record = fs::openat(
                    &dir,
                    n,
                    fs::OFlags::RDONLY
                        | fs::OFlags::DIRECTORY
                        | fs::OFlags::NOFOLLOW
                        | fs::OFlags::CLOEXEC,
                    fs::Mode::empty(),
                )?;
                if !crate::portable::same_mount(&dir, &record)? {
                    return Err(invalid("A search cache record crosses a mount.").into());
                }
                erase(&record)?;
            }
        }
    }
    if let Some(agent) = optional(child_dir(&state, "amplefile-agent"))? {
        erase(&agent)?
    }
    Ok(())
}
pub fn set_smart_search_master(state: &Path, enabled: bool) -> crate::CoreResult<bool> {
    let root = root_dir(state)?;
    let change = lock(&root, "search-master.lock")?;
    fs::flock(&change, FlockOperation::LockExclusive)?;
    if enabled_at(&root)? {
        if enabled {
            return Ok(true);
        }
        atomic_file(&root, OFF, false, |_| Ok(()))?;
    }
    // New queries/refreshes see the marker before erasure. The outstanding
    // refresh for each scope holds its own lease until its transaction ends.
    semantic::stop();
    erase_all(&root)?;
    if enabled {
        fs::unlinkat(&root, OFF, AtFlags::empty())?;
        fs::fsync(&root)?;
    }
    Ok(enabled)
}
