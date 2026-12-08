//! Reversible removal of a managed Connected Folder. The transfer is recorded
//! before either directory moves. On another volume it also pins the verified
//! copy before publishing it and claiming the original for release.
use crate::{
    ConnectedFolder, FolderLocation,
    checkpoint::{Stage, discard_duplicate, fingerprint, prepare_verified_copy},
    connect::state_key,
    portable::*,
    registrations::{locked, managed_base, pinned},
    registry::{MANIFEST, REGISTRY, identity_from, registry_data, valid_id},
};
use chrono::{DateTime, SecondsFormat, Utc};
use rustix::fs::{self as fs, AtFlags, FlockOperation, RenameFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    ffi::CString,
    io,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    time::SystemTime,
};
const INTENT: &str = "native-managed-transfer.json";
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug)]
struct Pin {
    dev: u64,
    ino: u64,
}
fn pin(dir: &OwnedFd) -> io::Result<Pin> {
    let stat = fs::fstat(dir)?;
    Ok(Pin {
        dev: device(&stat),
        ino: stat.st_ino,
    })
}
#[derive(Serialize, Deserialize)]
struct Change {
    restore: bool,
    folder: ConnectedFolder,
    entry: String,
    leaf: String,
    root: Pin,
    state: Option<Pin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cross: Option<CrossCopy>,
}

#[derive(Serialize, Deserialize)]
struct CrossCopy {
    stage_name: String,
    stage: Pin,
    root: Pin,
    original_stamp: Vec<u8>,
    copy_stamp: Vec<u8>,
}
fn leaf(p: &Path) -> io::Result<&str> {
    p.file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !matches!(*s, "" | "." | ".."))
        .ok_or_else(|| invalid("Invalid managed folder path."))
}
fn store(lease: &OwnedFd) -> io::Result<(OwnedFd, OwnedFd)> {
    let store = ensure_dir_at(lease, "recently-deleted")?;
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let entries = ensure_dir_at(&store, "entries")?;
    Ok((store, entries))
}
fn states(lease: &OwnedFd) -> io::Result<OwnedFd> {
    ensure_dir_at(&ensure_dir_at(lease, "state")?, "connected-folders")
}
fn checked_at(dir: &OwnedFd, name: &str) -> io::Result<Option<Pin>> {
    optional(child_dir(dir, name))?
        .map(|fd| pin(&fd))
        .transpose()
}
fn transfer(
    from: &OwnedFd,
    source: &str,
    to: &OwnedFd,
    dest: &str,
    identity: &Pin,
) -> io::Result<()> {
    let source_id = checked_at(from, source)?;
    let dest_id = checked_at(to, dest)?;
    if dest_id.as_ref() == Some(identity) && source_id.as_ref() != Some(identity) {
        return Ok(());
    }
    if source_id.as_ref() != Some(identity) || dest_id.is_some() {
        return Err(invalid(
            "A managed folder or its destination changed during recovery.",
        ));
    }
    fs::renameat_with(from, source, to, dest, RenameFlags::NOREPLACE)?;
    if checked_at(to, dest)?.as_ref() != Some(identity) {
        let _ = fs::renameat_with(to, dest, from, source, RenameFlags::NOREPLACE);
        return Err(invalid(
            "The selected folder changed before it could be moved.",
        ));
    }
    fs::fsync(from)?;
    fs::fsync(to)?;
    Ok(())
}
fn prepare_cross(
    from: &OwnedFd,
    source: &str,
    to: &OwnedFd,
    dest: &str,
) -> io::Result<Option<(Stage, CrossCopy)>> {
    let root = child_dir(from, source)?;
    if same_mount(to, &root)? {
        return Ok(None);
    }
    let stage = Stage::new(to)?;
    let source_c = CString::new(source)?;
    let dest_c = CString::new(dest)?;
    let (original_stamp, copy_stamp) = prepare_verified_copy(from, &source_c, &stage.dir, &dest_c)?;
    let copy = CrossCopy {
        stage_name: stage.name.clone(),
        stage: pin(&stage.dir)?,
        root: pin(&child_dir(&stage.dir, dest)?)?,
        original_stamp,
        copy_stamp,
    };
    fs::fsync(&stage.dir)?;
    fs::fsync(to)?;
    Ok(Some((stage, copy)))
}

fn transfer_folder(
    from: &OwnedFd,
    source: &str,
    to: &OwnedFd,
    dest: &str,
    change: &Change,
) -> io::Result<()> {
    let Some(copy) = &change.cross else {
        return transfer(from, source, to, dest, &change.root);
    };
    if !copy
        .stage_name
        .strip_prefix(".amplefile-copy-")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
    {
        return Err(invalid(
            "The saved folder copy has an invalid staging location.",
        ));
    }
    let source_c = CString::new(source)?;
    let dest_c = CString::new(dest)?;
    let held = format!(".amplefile-{}", change.entry);
    let held_c = CString::new(held.as_str())?;
    let stage = optional(child_dir(to, &copy.stage_name))?;
    if let Some(stage) = &stage
        && pin(stage)? != copy.stage
    {
        return Err(invalid("The saved folder copy’s staging location changed."));
    }
    let check_original = |name, c_name: &std::ffi::CStr| {
        if checked_at(from, name)?.as_ref() != Some(&change.root)
            || fingerprint(from, c_name)? != copy.original_stamp
        {
            return Err(invalid(
                "The managed folder changed during the cross-volume transfer.",
            ));
        }
        Ok(())
    };
    if checked_at(to, dest)?.is_none() {
        check_original(source, &source_c)?;
        let stage = stage
            .as_ref()
            .ok_or_else(|| invalid("The verified folder copy is missing."))?;
        if fingerprint(stage, &dest_c)? != copy.copy_stamp {
            return Err(invalid("The staged folder copy changed."));
        }
        transfer(stage, dest, to, dest, &copy.root)?;
    }
    let check_copy = || {
        if checked_at(to, dest)?.as_ref() != Some(&copy.root)
            || fingerprint(to, &dest_c)? != copy.copy_stamp
        {
            return Err(invalid("The published folder copy changed."));
        }
        Ok(())
    };
    check_copy()?;
    if checked_at(from, source)?.as_ref() == Some(&change.root) {
        check_original(source, &source_c)?;
        transfer(from, source, from, &held, &change.root)?;
    }
    if checked_at(from, &held)?.is_some() {
        // A changed or partially removed original stays held with the durable
        // intent. The complete verified copy remains available for recovery.
        check_original(&held, &held_c)?;
        discard_duplicate(from, &held_c, to, &dest_c, check_copy)?;
    }
    if stage.is_some() {
        fs::unlinkat(to, copy.stage_name.as_str(), AtFlags::REMOVEDIR)?;
        fs::fsync(to)?;
    }
    Ok(())
}

fn record(
    lease: &OwnedFd,
    mut change: Change,
    prepared: Option<(Stage, CrossCopy)>,
) -> io::Result<Change> {
    let mut stage = prepared.map(|(stage, copy)| {
        change.cross = Some(copy);
        stage
    });
    atomic_json(lease, INTENT, &change, false)?;
    if let Some(stage) = &mut stage {
        stage.preserve = true;
    }
    Ok(change)
}

fn data_limits(manifest: &Value, id: &str) -> io::Result<()> {
    let payload = manifest["payload"]["name"].as_str().unwrap_or_default();
    if manifest["version"] != 1
        || manifest["id"] != id
        || manifest["kind"] != "connected-folder"
        || manifest["reason"] != "connected-folders.delete"
        || manifest["payload"]["kind"] != "tree"
        || !manifest["connectedFolderId"].as_str().is_some_and(valid_id)
        || leaf(Path::new(payload))? != payload
    {
        return Err(invalid("Invalid managed folder recovery entry."));
    }
    Ok(())
}
fn finish(state: &Path, lease: &OwnedFd, entries: &OwnedFd, change: &Change) -> io::Result<()> {
    let f = &change.folder;
    let base = std::fs::canonicalize(managed_base(state)?)?;
    if !valid_id(&f.id)
        || f.location.storage != "managed"
        || f.root.parent() != Some(base.as_path())
        || leaf(Path::new(&change.leaf))? != change.leaf
    {
        return Err(invalid(
            "The managed folder is outside its registered content directory.",
        ));
    }
    let parent = root_dir_no_link(&base)?;
    let (mut raw, data) = registry_data(state)?;
    let existing = data.connected_folders.iter().find(|r| r.id == f.id);
    if existing.is_some_and(|r| r.root != f.root || r.location.storage != "managed")
        || data
            .connected_folders
            .iter()
            .any(|r| r.id != f.id && r.root.starts_with(&f.root))
    {
        return Err(invalid(
            "Disconnect nested Connected Folders before removing or restoring this folder.",
        ));
    }
    if data
        .pending_removals
        .iter()
        .any(|r| r.connected_folder_id == f.id)
    {
        return Err(invalid(
            "A previous release has a pending removal for this folder.",
        ));
    }
    let Some(entry) = optional(child_dir(entries, &change.entry))? else {
        if change.restore
            && existing.is_some()
            && checked_at(&parent, leaf(&f.root)?)?.as_ref() == Some(&change.root)
        {
            fs::unlinkat(lease, INTENT, AtFlags::empty())?;
            fs::fsync(lease)?;
            return Ok(());
        }
        return Err(invalid("The managed folder recovery entry is missing."));
    };
    let payload = ensure_dir_at(&entry, "payload")?;
    let archive = states(lease)?;
    let key = state_key(&f.root);
    let physical = leaf(&f.root)?;
    if change.restore {
        transfer_folder(&payload, &change.leaf, &parent, physical, change)?;
        pinned(f)?;
        if let Some(identity) = &change.state {
            transfer(&entry, "state", &archive, &key, identity)?;
        }
        if existing.is_none() {
            raw["connectedFolders"]
                .as_array_mut()
                .unwrap()
                .push(json!(f));
            atomic_json(lease, REGISTRY, &raw, true)?;
        }
        for (name, flags) in [
            ("manifest.json", AtFlags::empty()),
            ("payload", AtFlags::REMOVEDIR),
        ] {
            match fs::unlinkat(&entry, name, flags) {
                Ok(()) | Err(rustix::io::Errno::NOENT) => {}
                Err(e) => return Err(e.into()),
            }
        }
        fs::unlinkat(entries, change.entry.as_str(), AtFlags::REMOVEDIR)?;
        fs::fsync(entries)?;
    } else {
        let mut m: Value = json_at(&entry, "manifest.json", 1024 * 1024)?;
        data_limits(&m, &change.entry)?;
        transfer_folder(&parent, physical, &payload, &change.leaf, change)?;
        let meta = child_dir(&child_dir(&payload, &change.leaf)?, ".amplefile")?;
        if identity_from(json_at(&meta, MANIFEST, 1024 * 1024)?)?.id != f.id {
            return Err(invalid("The claimed folder identity changed."));
        }
        if let Some(identity) = &change.state {
            transfer(&archive, &key, &entry, "state", identity)?;
            m["stateDir"] = json!(true);
        }
        crate::appearance::retire(lease, &f.id)?;
        m["complete"] = json!(true);
        atomic_json(&entry, "manifest.json", &m, true)?;
        if existing.is_some() {
            raw["connectedFolders"]
                .as_array_mut()
                .unwrap()
                .retain(|r| r["id"] != f.id);
            atomic_json(lease, REGISTRY, &raw, true)?;
        }
    }
    fs::unlinkat(lease, INTENT, AtFlags::empty())?;
    fs::fsync(lease)?;
    Ok(())
}
pub(crate) fn recover(state: &Path, lease: &OwnedFd) -> io::Result<()> {
    if let Some(change) = optional(json_at::<Change>(lease, INTENT, 128 * 1024))? {
        validate_entry_id(&change.entry)?;
        let (_lock, entries) = store(lease)?;
        finish(state, lease, &entries, &change)?;
    }
    Ok(())
}
fn validate_entry_id(id: &str) -> io::Result<()> {
    let parts = id.split('-').collect::<Vec<_>>();
    if parts.len() != 3
        || parts[0] != "trash"
        || parts[1].len() != 14
        || !parts[1].bytes().all(|b| b.is_ascii_digit())
        || parts[2].len() != 8
        || !parts[2].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(invalid("Invalid Recently Deleted entry id."));
    }
    Ok(())
}
pub fn delete_managed_folder(
    state: &Path,
    f: &ConnectedFolder,
    receipt: &str,
) -> io::Result<Value> {
    let lease = locked(state)?;
    let (_, data) = registry_data(state)?;
    if f.location.storage != "managed"
        || f.root.parent() != Some(std::fs::canonicalize(managed_base(state)?)?.as_path())
        || !data
            .connected_folders
            .iter()
            .any(|r| r.id == f.id && r.root == f.root && r.location.storage == "managed")
        || data
            .pending_removals
            .iter()
            .any(|r| r.connected_folder_id == f.id)
        || data
            .connected_folders
            .iter()
            .any(|r| r.id != f.id && r.root.starts_with(&f.root))
    {
        return Err(invalid(
            "Choose a managed Connected Folder with no nested registrations or pending removals.",
        ));
    }
    let root = root_dir_no_link(&f.root)?;
    if identity_from(json_at(
        &child_dir(&root, ".amplefile")?,
        MANIFEST,
        1024 * 1024,
    )?)?
    .id != f.id
    {
        return Err(invalid("The managed folder identity changed."));
    }
    let (store, entries) = store(&lease)?;
    let settings: Option<Value> = optional(json_at(&store, "settings.json", 1024 * 1024))?;
    let days = settings
        .as_ref()
        .map(|s| {
            s["retentionDays"]
                .as_u64()
                .filter(|n| (1..=365).contains(n))
                .ok_or_else(|| invalid("Invalid Recently Deleted retention."))
        })
        .transpose()?
        .unwrap_or(30);
    let now = DateTime::<Utc>::from(SystemTime::now());
    let id = format!(
        "trash-{}-{}",
        now.format("%Y%m%d%H%M%S"),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    let base = leaf(&f.root)?;
    let restore_by =
        (now + chrono::Duration::days(days as i64)).to_rfc3339_opts(SecondsFormat::Millis, true);
    let size = crate::measure_folder_size(&f.root)?;
    let mut m = json!({"version":1,"id":id,"kind":"connected-folder","reason":"connected-folders.delete","connectedFolderId":f.id,"connectedFolderName":f.name,"originalPath":f.root,"sizeBytes":size.bytes,"deletedAt":now.to_rfc3339_opts(SecondsFormat::Millis,true),"restoreBy":restore_by,"receiptId":receipt,"payload":{"kind":"tree","name":base},"complete":false});
    if !size.complete {
        m["sizeApproximate"] = json!(true);
    }
    let archive = states(&lease)?;
    let entry = ensure_dir_at(&entries, &id)?;
    let payload = ensure_dir_at(&entry, "payload")?;
    let parent = root_dir_no_link(f.root.parent().unwrap())?;
    let prepared = match prepare_cross(&parent, base, &payload, base) {
        Ok(prepared) => prepared,
        Err(error) => {
            fs::unlinkat(&entry, "payload", AtFlags::REMOVEDIR)?;
            fs::unlinkat(&entries, id.as_str(), AtFlags::REMOVEDIR)?;
            fs::fsync(&entries)?;
            return Err(error);
        }
    };
    let change = Change {
        restore: false,
        folder: f.clone(),
        entry: id.clone(),
        leaf: base.into(),
        root: pin(&root)?,
        state: checked_at(&archive, &state_key(&f.root))?,
        cross: None,
    };
    atomic_json(&entry, "manifest.json", &m, false)?;
    let change = record(&lease, change, prepared)?;
    finish(state, &lease, &entries, &change)?;
    Ok(
        json!({"storage":"managed","removed":true,"cleanupPending":false,"recentlyDeleted":{"entryId":id,"restoreBy":restore_by}}),
    )
}
pub fn restore_managed_folder(state: &Path, id: &str) -> io::Result<Value> {
    validate_entry_id(id)?;
    let lease = locked(state)?;
    let (_store, entries) = store(&lease)?;
    let dir = child_dir(&entries, id)?;
    let m: Value = json_at(&dir, "manifest.json", 1024 * 1024)?;
    data_limits(&m, id)?;
    if m["complete"] != true || !m["held"].is_null() {
        return Err(invalid("This recovery entry is incomplete or held."));
    }
    let original = PathBuf::from(
        m["originalPath"]
            .as_str()
            .ok_or_else(|| invalid("Invalid original managed folder path."))?,
    );
    let base = std::fs::canonicalize(managed_base(state)?)?;
    if original.parent() != Some(base.as_path()) {
        return Err(invalid(
            "Restore requires the original managed-content directory.",
        ));
    }
    let (_, registry) = registry_data(state)?;
    if registry
        .connected_folders
        .iter()
        .any(|f| f.id == m["connectedFolderId"])
    {
        return Err(invalid(
            "This Connected Folder identity is registered already.",
        ));
    }
    let payload = child_dir(&dir, "payload")?;
    let source = m["payload"]["name"].as_str().unwrap();
    let archive = child_dir(&payload, source)?;
    let identity = identity_from(json_at(
        &child_dir(&archive, ".amplefile")?,
        MANIFEST,
        1024 * 1024,
    )?)?;
    if identity.id != m["connectedFolderId"] {
        return Err(invalid("The saved managed folder identity changed."));
    }
    let parent = root_dir_no_link(&base)?;
    let bucket = states(&lease)?;
    let stem = leaf(&original)?;
    let path = (1..=10000)
        .map(|i| {
            if i == 1 {
                original.clone()
            } else {
                base.join(format!("{stem}-{i}"))
            }
        })
        .find(|p| {
            let absent = |dir: &OwnedFd, n: &str| {
                matches!(
                    fs::statat(dir, n, AtFlags::SYMLINK_NOFOLLOW),
                    Err(rustix::io::Errno::NOENT)
                )
            };
            absent(&parent, p.file_name().unwrap().to_str().unwrap())
                && absent(&bucket, &state_key(p))
                && !registry.connected_folders.iter().any(|r| r.root == *p)
        })
        .ok_or_else(|| invalid("No available location for the recovered folder."))?;
    let f = ConnectedFolder {
        id: identity.id,
        name: identity.name,
        root: path.clone(),
        location: FolderLocation {
            kind: "local".into(),
            storage: "managed".into(),
            provider_hint: None,
        },
        created_at: identity.created_at,
        updated_at: crate::registrations::now(),
    };
    let state_pin = checked_at(&dir, "state")?;
    if state_pin.is_some() != (m["stateDir"] == true) {
        return Err(invalid(
            "The saved History state does not match the recovery record.",
        ));
    }
    let change = Change {
        restore: true,
        root: pin(&archive)?,
        state: state_pin,
        folder: f.clone(),
        entry: id.into(),
        leaf: source.into(),
        cross: None,
    };
    let prepared = prepare_cross(&payload, source, &parent, leaf(&path)?)?;
    let change = record(&lease, change, prepared)?;
    finish(state, &lease, &entries, &change)?;
    Ok(
        json!({"kind":"connected-folder","entryId":id,"connectedFolder":{"id":f.id,"name":f.name,"connectedFolderRoot":path},"connectedFolderRoot":path,"renamed":path!=original}),
    )
}
