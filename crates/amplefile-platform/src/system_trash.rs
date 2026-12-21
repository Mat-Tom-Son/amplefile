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
    trash::delete(&entry.path).map_err(crate::PlatformError::failure)
}
#[cfg(target_os = "macos")]
fn records() -> crate::PlatformResult<Vec<Record>> {
    Ok(inventory()?.items)
}

#[cfg(target_os = "macos")]
fn mac_inventory(home: &Path, volumes: &Path) -> crate::PlatformResult<Inventory> {
    // An absent Trash can be empty. A permission error is not evidence that
    // there are no items, and a blocked drive should not hide the home bin.
    let mut result = Inventory {
        items: mac_trash_entries(home, None)?,
        ..Inventory::default()
    };
    let mounts = match fs::read_dir(volumes) {
        Ok(mounts) => mounts,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(result),
        Err(e) => return Err(e.into()),
    };
    for volume in mounts {
        let top = volume?.path();
        let entries = (|| -> io::Result<Vec<Record>> {
            let meta = fs::symlink_metadata(&top)?;
            // /Volumes also contains remote shares. Only local filesystems
            // participate in Mac Trash, including permanent deletion.
            const MNT_LOCAL: u32 = 0x0000_1000; // Darwin <sys/mount.h>
            if !meta.is_dir() || rustix::fs::statfs(&top)?.f_flags & MNT_LOCAL == 0 {
                return Ok(vec![]);
            }
            let shared = top.join(".Trashes");
            let personal = shared.join(rustix::process::getuid().as_raw().to_string());
            for path in [&shared, &personal] {
                let dir = fs::symlink_metadata(path)?;
                if !dir.is_dir() || dir.dev() != meta.dev() {
                    return Err(conflict());
                }
            }
            mac_trash_entries(&personal, Some(&top))
        })();
        match entries {
            Ok(rows) => result.items.extend(rows),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => result.unavailable_volumes.push(
                top.file_name()
                    .unwrap_or(top.as_os_str())
                    .to_string_lossy()
                    .into_owned(),
            ),
        }
    }
    result.unavailable_volumes.sort();
    Ok(result)
}

#[cfg(target_os = "macos")]
fn mac_trash_entries(root: &Path, volume: Option<&Path>) -> io::Result<Vec<Record>> {
    let metadata = match fs::symlink_metadata(root) {
        Ok(meta) if meta.is_dir() => meta,
        Ok(_) => return Err(conflict()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error),
    };
    let mut rows = Vec::new();
    for row in fs::read_dir(root)? {
        let row = row?;
        if row.file_name() == ".DS_Store" {
            continue;
        }
        let path = row.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let details = TrashItemDetails {
            item: TrashItem {
                id: identifier(&path, &meta),
                name: row.file_name().to_string_lossy().into_owned(),
                original_path: None,
                deleted_at: None,
                size_bytes: meta.is_file().then_some(meta.len()),
                directory: meta.is_dir(),
            },
            kind: TrashKind::from(&meta),
            trash: if volume.is_some() { TrashSource::Volume } else { TrashSource::Home },
            volume_path: volume.map(Path::to_path_buf),
            can_put_back: false,
            put_back_note: Some("Put this back from the Trash in Finder. AmpleFile can’t read where macOS recorded it came from.".into()),
            deleted_at_iso: None,
        };
        rows.push(Record {
            path,
            info: None,
            details,
        });
    }
    let live = fs::symlink_metadata(root)?;
    if (metadata.dev(), metadata.ino()) != (live.dev(), live.ino()) {
        return Err(conflict());
    }
    Ok(rows)
}
#[cfg(target_os = "macos")]
pub fn put_back(_: &str, _: impl Fn(&Path) -> io::Result<()>) -> crate::PlatformResult<PathBuf> {
    Err(crate::PlatformError::with_kind(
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
    let root = PathBuf::from(env::var_os("HOME").ok_or_else(conflict)?).join(".Trash");
    mac_inventory(&root, Path::new("/Volumes"))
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

#[cfg(all(test, target_os = "macos"))]
mod mac_tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn trash_distinguishes_missing_home_blocked_drives_and_readable_items() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join(".Trash");
        let volumes = temp.path().join("Volumes");
        assert!(mac_inventory(&home, &volumes)?.items.is_empty());
        fs::create_dir(&home)?;
        fs::write(home.join("Note"), "first")?;
        fs::write(home.join(".DS_Store"), "hidden")?;
        let other = volumes
            .join("Other/.Trashes")
            .join(rustix::process::getuid().as_raw().to_string());
        fs::create_dir_all(&other)?;
        fs::write(other.join("Note"), "second")?;
        let bad = volumes.join("Broken");
        fs::create_dir(&bad)?;
        symlink(&home, bad.join(".Trashes"))?;
        let listing = mac_inventory(&home, &volumes)?;
        assert_eq!(listing.unavailable_volumes, ["Broken"]);
        assert_eq!(listing.items.len(), 2);
        let local = &listing.items[0].details;
        let external = &listing.items[1].details;
        assert_eq!(local.trash, TrashSource::Home);
        assert_eq!(external.trash, TrashSource::Volume);
        assert_ne!(local.item.id, external.item.id);
        assert!(!local.can_put_back && !external.can_put_back);
        let linked = temp.path().join("alias");
        symlink(&home, &linked)?;
        assert!(mac_inventory(&linked, &volumes).is_err());
        Ok(())
    }

    #[test]
    fn denied_home_access_is_reported_and_denied_drives_leave_other_items_visible() -> io::Result<()>
    {
        use std::os::unix::fs::PermissionsExt;
        if rustix::process::geteuid().is_root() {
            return Ok(());
        }
        let temp = tempfile::tempdir()?;
        let home = temp.path().join(".Trash");
        let volumes = temp.path().join("Volumes");
        let denied = volumes.join("Archive");
        fs::create_dir_all(denied.join(".Trashes"))?;
        fs::create_dir(&home)?;
        fs::write(home.join("item"), "safe")?;
        fs::set_permissions(&denied, fs::Permissions::from_mode(0o000))?;
        let inaccessible = mac_inventory(&denied.join(".Trash"), &volumes);
        let other_items = mac_inventory(&home, &volumes);
        fs::set_permissions(&denied, fs::Permissions::from_mode(0o700))?;
        assert_eq!(
            inaccessible.err().unwrap().kind(),
            io::ErrorKind::PermissionDenied
        );
        let listing = other_items?;
        assert_eq!(listing.items.len(), 1);
        assert_eq!(listing.unavailable_volumes, ["Archive"]);
        Ok(())
    }

    #[test]
    fn trash_refuses_replacements_and_stops_before_the_next_item() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join(".Trash");
        fs::create_dir(&home)?;
        let target = temp.path().join("survivor");
        fs::write(&target, "safe")?;
        let first = home.join("first");
        fs::write(&first, "before")?;
        symlink(&target, home.join("second"))?;
        let rows = mac_trash_entries(&home, None)?;
        let id = |name: &str| {
            rows.iter()
                .find(|r| r.details.item.name == name)
                .unwrap()
                .details
                .item
                .id
                .clone()
        };
        let ids = [id("first"), id("second")];
        fs::rename(&first, temp.path().join("prior"))?;
        fs::write(&first, "replacement")?;
        let stopped = purge_records(
            PurgeSelection::Items(&ids),
            rows,
            leftovers,
            |index, _, _| index == 0,
        )?;
        assert!(stopped.cancelled);
        assert_eq!(stopped.failed[0].0, ids[0]);
        assert_eq!(stopped.not_done, ids[1..]);
        let answer = purge_records(
            PurgeSelection::Items(&ids),
            mac_trash_entries(&home, None)?,
            leftovers,
            |_, _, _| true,
        )?;
        assert_eq!(answer.not_found, ids[..1]);
        assert_eq!(answer.removed, ids[1..]);
        assert_eq!(fs::read(&first)?, b"replacement");
        assert_eq!(fs::read(&target)?, b"safe");
        Ok(())
    }
}
