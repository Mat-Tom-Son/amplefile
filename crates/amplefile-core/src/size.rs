use crate::{folder::path_reserved, portable::invalid};
use rustix::fs::{self, AtFlags, Dir, FileType, Mode, OFlags};
use serde::Serialize;
use std::{
    collections::HashSet,
    io,
    os::{fd::OwnedFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderSize {
    pub bytes: u64,
    pub bytes_on_disk: u64,
    pub items: u64,
    pub files: u64,
    pub folders: u64,
    pub links: u64,
    pub unreadable: u64,
    pub other_volumes: u64,
    pub complete: bool,
    pub stopped_by: Option<&'static str>,
}

pub fn measure_folder_size(path: &Path) -> crate::CoreResult<FolderSize> {
    measure_folder_size_until_cancelled(path, &AtomicBool::new(false))
}

pub fn measure_folder_size_until_cancelled(
    path: &Path,
    cancelled: &AtomicBool,
) -> crate::CoreResult<FolderSize> {
    measure(path, 1_000_000, Duration::from_secs(10), || {
        cancelled.load(Ordering::Relaxed)
    })
}

fn measure(
    path: &Path,
    max_items: u64,
    time: Duration,
    cancelled: impl Fn() -> bool,
) -> crate::CoreResult<FolderSize> {
    let check = || {
        if cancelled() {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Measurement cancelled.",
            ))
        } else {
            Ok(())
        }
    };
    check()?;
    let start = Instant::now();
    let physical = std::fs::canonicalize(path)?;
    if path_reserved(path) || path_reserved(&physical) {
        return Err(invalid("Choose a content folder.").into());
    }
    let flags = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let root = fs::open(path, flags, Mode::empty())?;
    let volume = fs::fstat(&root)?.st_dev;
    struct Frame {
        dir: OwnedFd,
        entries: Dir,
        path: PathBuf,
    }
    let mut stack = vec![Frame {
        entries: Dir::read_from(&root)?,
        dir: root,
        path: physical,
    }];
    let mut result = FolderSize::default();
    let mut seen = HashSet::new();
    while let Some(frame) = stack.last_mut() {
        check()?;
        if start.elapsed() >= time {
            result.stopped_by = Some("time-limit");
            break;
        }
        let Some(entry) = frame.entries.next() else {
            stack.pop();
            continue;
        };
        let Ok(entry) = entry else {
            result.unreadable += 1;
            stack.pop();
            continue;
        };
        let name = entry.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        let name_path = Path::new(std::ffi::OsStr::from_bytes(name.to_bytes()));
        if path_reserved(name_path) {
            continue;
        }
        let Ok(info) = fs::statat(&frame.dir, name, AtFlags::SYMLINK_NOFOLLOW) else {
            continue;
        };
        if result.items >= max_items {
            result.stopped_by = Some("item-limit");
            break;
        }
        result.items += 1;
        match FileType::from_raw_mode(info.st_mode) {
            FileType::Symlink => result.links += 1,
            FileType::RegularFile => {
                result.files += 1;
                result.bytes += info.st_size.max(0) as u64;
                if info.st_nlink < 2 || seen.insert((info.st_dev, info.st_ino)) {
                    result.bytes_on_disk += (info.st_blocks as u64).saturating_mul(512);
                }
            }
            FileType::Directory => {
                result.folders += 1;
                let next_path = frame.path.join(name_path);
                if info.st_dev != volume
                    || (cfg!(target_os = "macos")
                        && next_path
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .starts_with("/system/volumes/data/"))
                    || (cfg!(target_os = "macos")
                        && next_path
                            .to_string_lossy()
                            .eq_ignore_ascii_case("/system/volumes/data"))
                {
                    result.other_volumes += 1;
                    continue;
                }
                let open = || -> io::Result<Frame> {
                    let child = fs::openat(&frame.dir, name, flags, Mode::empty())?;
                    let actual = fs::fstat(&child)?;
                    if actual.st_dev != info.st_dev || actual.st_ino != info.st_ino {
                        return Err(invalid("Folder changed during measurement."));
                    }
                    Ok(Frame {
                        entries: Dir::read_from(&child)?,
                        dir: child,
                        path: next_path,
                    })
                };
                if let Ok(next) = open() {
                    stack.push(next)
                } else {
                    result.unreadable += 1;
                }
            }
            _ => {}
        }
    }
    result.complete = result.stopped_by.is_none() && result.unreadable == 0;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn size_counts_names_but_deduplicates_disk_blocks_and_stays_out_of_links() -> io::Result<()> {
        use std::{
            fs,
            os::unix::fs::{MetadataExt, symlink},
        };
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let file = dir.join("sample");
        fs::write(&file, b"sample")?;
        fs::hard_link(&file, dir.join("second"))?;
        fs::create_dir(dir.join(".amplefile"))?;
        fs::write(dir.join(".amplefile/identity"), b"secret")?;
        symlink(dir, dir.join("cycle"))?;
        let measured = measure_folder_size(dir)?;
        assert!(measured.complete);
        assert_eq!(measured.bytes, 12);
        assert_eq!(measured.items, 3);
        assert_eq!(measured.links, 1);
        assert_eq!(measured.bytes_on_disk, fs::metadata(file)?.blocks() * 512);
        let bounded = measure(dir, 1, Duration::from_secs(10), || false)?;
        assert!(!bounded.complete);
        assert_eq!(bounded.items, 1);
        assert_eq!(bounded.stopped_by, Some("item-limit"));
        assert!(measure_folder_size(&dir.join("cycle")).is_err());
        Ok(())
    }

    #[test]
    fn cancelling_mid_walk_discards_the_partial_measurement() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        for index in 0..32 {
            std::fs::write(temp.path().join(index.to_string()), b"sample")?;
        }
        let checks = std::cell::Cell::new(0);
        let result = measure(temp.path(), 1_000_000, Duration::from_secs(10), || {
            checks.set(checks.get() + 1);
            checks.get() == 9
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(measure_folder_size(temp.path())?.files, 32);
        Ok(())
    }
}
