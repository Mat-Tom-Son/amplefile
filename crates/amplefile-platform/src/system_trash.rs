use crate::Entry;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub name: String,
    pub original_path: Option<PathBuf>,
    pub deleted_at: Option<i64>,
    pub size_bytes: Option<u64>,
    pub directory: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItemDetails {
    #[serde(flatten)]
    pub item: TrashItem,
    pub kind: TrashKind,
    pub trash: TrashSource,
    pub volume_path: Option<PathBuf>,
    pub can_put_back: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub put_back_note: Option<String>,
    pub deleted_at_iso: Option<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrashKind {
    File,
    Folder,
    Link,
    #[default]
    Other,
}
impl From<&fs::Metadata> for TrashKind {
    fn from(metadata: &fs::Metadata) -> Self {
        match metadata.file_type() {
            kind if kind.is_dir() => Self::Folder,
            kind if kind.is_file() => Self::File,
            kind if kind.is_symlink() => Self::Link,
            _ => Self::Other,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrashSource {
    #[default]
    Home,
    Volume,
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
    pub(super) fn data_home() -> crate::PlatformResult<PathBuf> {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
            .ok_or_else(|| io::Error::other("Cannot locate the system Trash."))
            .map_err(Into::into)
    }
    fn ensure_trash_directory(path: &Path, home_trash: bool) -> crate::PlatformResult<()> {
        match fs::DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        let m = fs::symlink_metadata(path)?;
        let forbidden = if home_trash { 0o022 } else { 0o077 };
        if !m.is_dir() || m.uid() != rustix::process::getuid().as_raw() || m.mode() & forbidden != 0
        {
            return Err(crate::PlatformError::with_kind(
                io::ErrorKind::PermissionDenied,
                "The system Trash directory is not private.",
            ));
        }
        Ok(())
    }
    pub fn put_with_id(state: &Path, entry: &Entry) -> crate::PlatformResult<String> {
        let home = data_home()?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&home)?;
        let home_trash = fs::metadata(&home)?.dev() == entry.dev;
        let (trash, recorded) = if home_trash {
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
            ensure_trash_directory(dir, home_trash)?;
        }
        if entry.path.starts_with(&trash) || trash.starts_with(&entry.path) {
            return Err(crate::PlatformError::with_kind(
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
                Err(e) => return Err(e.into()),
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
                return Err(e.into());
            }
            match entry.move_into(state, &files, &name) {
                Ok(path) => {
                    let payload = fs::symlink_metadata(&path)?;
                    if (payload.dev(), payload.ino()) != entry.identity() {
                        return Err(conflict().into());
                    }
                    return Ok(format!(
                        "{}.{}",
                        identifier(&info_path, &metadata.metadata()?),
                        identifier(&path, &payload)
                    ));
                }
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
        Err(crate::PlatformError::with_kind(
            io::ErrorKind::AlreadyExists,
            "Could not reserve a name in Trash.",
        ))
    }

    pub(super) use super::linux_records::records;
}
#[cfg(target_os = "linux")]
pub use linux::put_with_id;
#[cfg(target_os = "linux")]
pub fn put(state: &Path, entry: &Entry) -> crate::PlatformResult<()> {
    put_with_id(state, entry).map(|_| ())
}
#[cfg(target_os = "linux")]
use linux::records;
#[cfg(target_os = "linux")]
pub use linux_records::{PutBackFiles, PutBackPlan, prepare_put_back};
#[cfg(target_os = "macos")]
pub fn put(_state: &Path, entry: &Entry) -> crate::PlatformResult<()> {
    entry.check()?;
    trash::delete(&entry.path).map_err(io::Error::other)
}
#[cfg(target_os = "macos")]
fn records() -> crate::PlatformResult<Vec<Record>> {
    let root = PathBuf::from(env::var_os("HOME").ok_or_else(conflict)?).join(".Trash");
    let mut roots = vec![];
    if fs::symlink_metadata(&root).is_ok_and(|m| m.is_dir()) {
        roots.push((root, None));
    }
    if let Ok(volumes) = fs::read_dir("/Volumes") {
        for volume in volumes {
            let top = volume?.path();
            let Ok(top_meta) = fs::symlink_metadata(&top) else {
                continue;
            };
            if !top_meta.is_dir() {
                continue;
            }
            let shared = top.join(".Trashes");
            let personal = shared.join(rustix::process::getuid().as_raw().to_string());
            if [&shared, &personal].iter().all(|p| {
                fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.dev() == top_meta.dev())
            }) {
                roots.push((personal, Some(top)));
            }
        }
    }
    let mut result = Vec::new();
    for (root, volume_path) in roots {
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
            let item = TrashItemDetails {
                item: TrashItem {
                id: identifier(&path, &meta),
                name: row.file_name().to_string_lossy().into_owned(),
                original_path: None,
                deleted_at: None,
                size_bytes: meta.is_file().then_some(meta.len()),
                directory: meta.is_dir(),
                },
                kind: TrashKind::from(&meta),
                trash: if volume_path.is_some() { TrashSource::Volume } else { TrashSource::Home },
                volume_path: volume_path.clone(),
                can_put_back: false,
                put_back_note: Some("Put this back from the Trash in Finder. AmpleFile can’t read where macOS recorded it came from.".into()),
                deleted_at_iso: None,
            };
            result.push(Record {
                path,
                info: None,
                details: item,
            });
        }
    }
    Ok(result)
}
#[cfg(target_os = "macos")]
pub fn put_back(_: &str, _: impl Fn(&Path) -> io::Result<()>) -> crate::PlatformResult<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Use Finder to put back this item.",
    ))
}

struct Record {
    path: PathBuf,
    info: Option<PathBuf>,
    details: TrashItemDetails,
}
const MAX_LISTED: usize = 10_000;
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing<T = TrashItem> {
    pub items: Vec<T>,
    pub truncated: bool,
    pub total_items: usize,
    pub stray_records: usize,
    pub empty_token: String,
    pub put_back_available: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unavailable_volumes: Vec<String>,
}

#[derive(Default)]
struct Inventory {
    items: Vec<Record>,
    strays: Vec<(PathBuf, String)>,
    unavailable_volumes: Vec<String>,
}

#[cfg(target_os = "macos")]
fn inventory() -> crate::PlatformResult<Inventory> {
    Ok(Inventory {
        items: records()?,
        ..Inventory::default()
    })
}
fn leftovers() -> crate::PlatformResult<Vec<(PathBuf, String)>> {
    #[cfg(target_os = "linux")]
    {
        linux_records::strays()
    }
    #[cfg(target_os = "macos")]
    {
        Ok(vec![])
    }
}
fn size_caches(rows: &[Record]) -> crate::PlatformResult<Vec<(PathBuf, String)>> {
    #[cfg(target_os = "linux")]
    {
        let mut caches = Vec::new();
        let roots = rows
            .iter()
            .filter_map(|r| r.path.parent()?.parent())
            .collect::<std::collections::BTreeSet<_>>();
        for root in roots {
            let path = root.join("directorysizes");
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() => {
                    let id = identifier(&path, &meta);
                    caches.push((path, id));
                }
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(caches)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = rows;
        Ok(vec![])
    }
}

fn digest<'a>(
    items: impl Iterator<Item = &'a str>,
    strays: &[(PathBuf, String)],
    caches: &[(PathBuf, String)],
) -> String {
    let mut keys = items
        .map(|id| ("item", id))
        .chain(strays.iter().map(|(_, id)| ("record", id.as_str())))
        .chain(caches.iter().map(|(_, id)| ("sizes", id.as_str())))
        .collect::<Vec<_>>();
    keys.sort_unstable();
    let mut hash = Sha256::new();
    for (kind, id) in keys {
        hash.update(kind.as_bytes());
        hash.update([0]);
        hash.update(id.as_bytes());
        hash.update([0]);
    }
    format!("{:x}", hash.finalize())
}
pub fn listing() -> crate::PlatformResult<Listing<TrashItemDetails>> {
    #[cfg(target_os = "linux")]
    use linux_records::inventory;
    let Inventory {
        mut items,
        strays,
        unavailable_volumes,
    } = inventory()?;
    let token = digest(
        items.iter().map(|r| r.details.item.id.as_str()),
        &strays,
        &size_caches(&items)?,
    );
    items.sort_by(|first, second| {
        let (a, b) = (&first.details.item, &second.details.item);
        b.deleted_at
            .cmp(&a.deleted_at)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    let total = items.len();
    items.truncate(MAX_LISTED);
    #[cfg(target_os = "linux")]
    linux_records::measure_visible(&mut items);
    Ok(Listing {
        items: items.into_iter().map(|r| r.details).collect(),
        total_items: total,
        truncated: total > MAX_LISTED,
        stray_records: strays.len(),
        empty_token: token,
        put_back_available: cfg!(target_os = "linux"),
        unavailable_volumes,
    })
}
pub fn list() -> crate::PlatformResult<Vec<TrashItem>> {
    Ok(listing()?.items.into_iter().map(|row| row.item).collect())
}
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeResult {
    pub removed: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub not_found: Vec<String>,
    pub stray_records_removed: usize,
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub not_done: Vec<String>,
}

pub enum PurgeSelection<'a> {
    Items(&'a [String]),
    Empty,
}

/// The callback runs at each item boundary, before touching its payload or
/// recovery record. Empty Trash takes a fresh snapshot at the start.
pub fn purge(
    selection: PurgeSelection<'_>,
    begin_item: impl FnMut(usize, usize, &str) -> bool,
) -> crate::PlatformResult<PurgeResult> {
    purge_records(selection, records()?, leftovers, begin_item)
}

fn purge_records(
    selection: PurgeSelection<'_>,
    rows: Vec<Record>,
    stray_records: impl FnOnce() -> crate::PlatformResult<Vec<(PathBuf, String)>>,
    mut begin_item: impl FnMut(usize, usize, &str) -> bool,
) -> crate::PlatformResult<PurgeResult> {
    let mut result = PurgeResult::default();
    let (chosen, strays, caches) = match selection {
        PurgeSelection::Items(ids) => {
            let mut slots = rows
                .into_iter()
                .map(|s| (s.details.item.id.clone(), s))
                .collect::<std::collections::HashMap<_, _>>();
            let mut seen = std::collections::HashSet::new();
            let mut chosen = Vec::new();
            for id in ids.iter().filter(|id| seen.insert(*id)) {
                if let Some(slot) = slots.remove(id) {
                    chosen.push(slot);
                } else {
                    result.not_found.push(id.clone());
                }
            }
            (chosen, Vec::new(), Vec::new())
        }
        PurgeSelection::Empty => {
            let strays = stray_records()?;
            let caches = size_caches(&rows)?;
            (rows, strays, caches)
        }
    };
    let total = chosen.len() + strays.len();
    for (index, slot) in chosen.iter().enumerate() {
        if !begin_item(index, total, &slot.details.item.name) {
            result.cancelled = true;
            result.not_done = chosen[index..]
                .iter()
                .map(|s| s.details.item.id.clone())
                .collect();
            return Ok(result);
        }
        let id = &slot.details.item.id;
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
    #[cfg(target_os = "linux")]
    for (index, (path, id)) in strays.into_iter().enumerate() {
        if !begin_item(chosen.len() + index, total, "Trash record") {
            result.cancelled = true;
            break;
        }
        match linux_records::remove_stray(&path, &id) {
            Ok(()) => result.stray_records_removed += 1,
            Err(e) => result.failed.push((id, e.to_string())),
        }
    }
    // Newly arrived files or a rebuilt size cache belong to the next listing.
    // Only remove the same cache when its payload directory is truly empty.
    #[cfg(target_os = "linux")]
    if !result.cancelled {
        for (path, id) in caches {
            if let Err(error) = linux_records::clear_empty_size_cache(&path, &id) {
                result.failed.push((id, error.to_string()));
            }
        }
    }
    #[cfg(target_os = "macos")]
    let _ = caches;
    Ok(result)
}

/// The person chose Replace for a pinned item in an ordinary folder. Preserve
/// it in the system Trash when possible. If the system refuses the move, only
/// the same selected item can be removed, and the result reports that fact.
pub fn dispose_replaced(
    state: &Path,
    path: &Path,
    device: u64,
    inode: u64,
) -> crate::PlatformResult<String> {
    let selected = Entry::open(path)?;
    if selected.identity() != (device, inode) {
        return Err(conflict().into());
    }
    match put(state, &selected) {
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
