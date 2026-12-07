use crate::Entry;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub name: String,
    pub original_path: Option<PathBuf>,
    pub deleted_at: Option<i64>,
    pub size_bytes: Option<u64>,
    pub directory: bool,
}
fn conflict() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "This item in Trash changed. Refresh Trash and select it again.",
    )
}
fn identifier(path: &Path, metadata: &fs::Metadata) -> String {
    let mut hash = Sha256::new();
    hash.update(path.as_os_str().as_encoded_bytes());
    for n in [
        metadata.dev(),
        metadata.ino(),
        metadata.ctime() as u64,
        metadata.ctime_nsec() as u64,
    ] {
        hash.update(n.to_be_bytes());
    }
    format!("{:x}", hash.finalize())
}
#[cfg(target_os = "linux")]
mod linux_records;
#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use chrono::Local;
    use percent_encoding::{AsciiSet, CONTROLS, percent_encode};

    use std::{
        io::Write,
        os::unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{DirBuilderExt, OpenOptionsExt},
        },
    };
    const PATH_ESCAPES: &AsciiSet = &CONTROLS
        .add(b' ')
        .add(b'%')
        .add(b'#')
        .add(b'?')
        .add(b'[')
        .add(b']')
        .add(b'\\');
    pub(super) fn data_home() -> io::Result<PathBuf> {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
            .ok_or_else(|| io::Error::other("Cannot locate the system Trash."))
    }
    fn private(path: &Path) -> io::Result<()> {
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        let m = fs::symlink_metadata(path)?;
        if !m.is_dir() || m.uid() != rustix::process::getuid().as_raw() || m.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "The system Trash directory is not private.",
            ));
        }
        Ok(())
    }
    pub fn put(entry: &Entry) -> io::Result<()> {
        let home = data_home()?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&home)?;
        let (trash, recorded) = if fs::metadata(&home)?.dev() == entry.dev {
            (home.join("Trash"), entry.path.clone())
        } else {
            let mut top = entry.path.parent().ok_or_else(conflict)?;
            while let Some(up) = top.parent() {
                if fs::metadata(up)?.dev() != entry.dev {
                    break;
                }
                top = up;
            }
            let shared = top.join(".Trash");
            let uid = rustix::process::getuid().as_raw();
            let directory = if fs::symlink_metadata(&shared)
                .is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0)
            {
                shared.join(uid.to_string())
            } else {
                top.join(format!(".Trash-{uid}"))
            };
            (
                directory,
                entry
                    .path
                    .strip_prefix(top)
                    .map_err(io::Error::other)?
                    .to_owned(),
            )
        };
        let files = trash.join("files");
        let info = trash.join("info");
        for dir in [&trash, &files, &info] {
            private(dir)?;
        }
        if entry.path.starts_with(&trash) || trash.starts_with(&entry.path) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "This item contains the system Trash or is already in it.",
            ));
        }
        for attempt in 0..100000 {
            let mut bytes = entry.name().as_bytes().to_vec();
            bytes.truncate(230);
            if attempt > 0 {
                bytes.extend(format!(".{attempt}").bytes());
            }
            let name = std::ffi::OsString::from_vec(bytes);
            let mut info_name = name.clone();
            info_name.push(".trashinfo");
            let info_path = info.join(info_name);
            let mut metadata = match fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&info_path)
            {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            };
            let write = (|| {
                writeln!(
                    metadata,
                    "[Trash Info]\nPath={}\nDeletionDate={}",
                    percent_encode(recorded.as_os_str().as_bytes(), PATH_ESCAPES),
                    Local::now().format("%Y-%m-%dT%H:%M:%S")
                )?;
                metadata.sync_all()?;
                fs::File::open(&info)?.sync_all()
            })();
            if let Err(e) = write {
                let _ = fs::remove_file(&info_path);
                return Err(e);
            }
            match entry.move_into(&files, &name) {
                Ok(_) => return Ok(()),
                Err(e) => {
                    // Preserve recovery metadata if the rename landed and syncing failed.
                    if fs::symlink_metadata(files.join(&name))
                        .is_ok_and(|m| m.dev() == entry.dev && m.ino() == entry.ino)
                    {
                        return Err(e);
                    }
                    fs::remove_file(&info_path)?;
                    if e.kind() == io::ErrorKind::AlreadyExists {
                        continue;
                    }
                    return Err(e);
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Could not reserve a name in Trash.",
        ))
    }
    pub use super::linux_records::put_back;
    pub(super) use super::linux_records::records;
}
#[cfg(target_os = "linux")]
use linux::records;
#[cfg(target_os = "linux")]
pub use linux::{put, put_back};
#[cfg(target_os = "macos")]
pub fn put(entry: &Entry) -> io::Result<()> {
    entry.check()?;
    trash::delete(&entry.path).map_err(io::Error::other)
}
#[cfg(target_os = "macos")]
fn records() -> io::Result<Vec<Record>> {
    let root = PathBuf::from(env::var_os("HOME").ok_or_else(conflict)?).join(".Trash");
    let mut roots = vec![root];
    if let Ok(volumes) = fs::read_dir("/Volumes") {
        for v in volumes {
            let dir = v?
                .path()
                .join(".Trashes")
                .join(rustix::process::getuid().as_raw().to_string());
            if dir.is_dir() {
                roots.push(dir);
            }
        }
    }
    let mut result = Vec::new();
    for root in roots {
        let entries = match fs::read_dir(root) {
            Ok(list) => list,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        for row in entries {
            let row = row?;
            let path = row.path();
            let meta = fs::symlink_metadata(&path)?;
            if row.file_name() == ".DS_Store" {
                continue;
            }
            let item = TrashItem {
                id: identifier(&path, &meta),
                name: row.file_name().to_string_lossy().into_owned(),
                original_path: None,
                deleted_at: None,
                size_bytes: meta.is_file().then_some(meta.len()),
                directory: meta.is_dir(),
            };
            result.push(Record {
                path,
                info: None,
                row: item,
            });
        }
    }
    Ok(result)
}
#[cfg(target_os = "macos")]
pub fn put_back(_: &str, _: impl Fn(&Path) -> io::Result<()>) -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Use Finder to put back this item.",
    ))
}

struct Record {
    path: PathBuf,
    info: Option<PathBuf>,
    row: TrashItem,
}
pub fn list() -> io::Result<Vec<TrashItem>> {
    let mut items = records()?.into_iter().map(|r| r.row).collect::<Vec<_>>();
    items.sort_by(|a, b| {
        b.deleted_at
            .cmp(&a.deleted_at)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(items)
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeResult {
    pub removed: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub not_found: Vec<String>,
}

pub fn delete_selected(ids: &[String]) -> io::Result<PurgeResult> {
    use std::collections::HashMap;
    let mut slots = records()?
        .into_iter()
        .map(|s| (s.row.id.clone(), s))
        .collect::<HashMap<_, _>>();
    let mut result = PurgeResult {
        removed: vec![],
        failed: vec![],
        not_found: vec![],
    };
    for id in ids {
        let Some(slot) = slots.remove(id) else {
            result.not_found.push(id.clone());
            continue;
        };
        let effect = (|| -> io::Result<()> {
            let entry = Entry::open(&slot.path)?;
            let current = identifier(&slot.path, &fs::symlink_metadata(&slot.path)?);
            let key = if let Some(info) = &slot.info {
                format!(
                    "{}.{}",
                    identifier(info, &fs::symlink_metadata(info)?),
                    current
                )
            } else {
                current
            };
            if &key != id {
                return Err(conflict());
            }
            entry.check()?;
            super::remove_selected_tree(&entry)?;
            if let Some(info) = &slot.info
                && let Ok(meta) = fs::symlink_metadata(info)
                && id.starts_with(&format!("{}.", identifier(info, &meta)))
            {
                fs::remove_file(info)?;
            }
            Ok(())
        })();
        match effect {
            Ok(()) => result.removed.push(id.clone()),
            Err(e) => result.failed.push((id.clone(), e.to_string())),
        }
    }
    Ok(result)
}

/// The person chose Replace for a pinned item in an ordinary folder. Preserve
/// it in the system Trash when possible. If the system refuses the move, only
/// the same selected item can be removed, and the result reports that fact.
pub fn dispose_replaced(path: &Path, device: u64, inode: u64) -> io::Result<String> {
    let selected = Entry::open(path)?;
    if selected.identity() != (device, inode) {
        return Err(conflict());
    }
    match put(&selected) {
        Ok(()) => Ok("trash".into()),
        Err(error) => {
            // An ambiguous Trash move may have already placed the original.
            // No error recovery may remove another occupant at its old path.
            selected.check().map_err(|_| error)?;
            super::remove_selected_tree(&selected)?;
            Ok("gone".into())
        }
    }
}
