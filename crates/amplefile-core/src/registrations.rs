//! Registry mutations and their portable identities share one machine-local
//! write lock with file and History reads. A durable rename intent makes the
//! registry and the portable manifest converge after an interrupted save.
use crate::{
    ConnectedFolder, FolderIdentity, FolderLocation,
    portable::*,
    registry::{MANIFEST, REGISTRY, identity_from, registry_data, valid_id},
};
use chrono::{DateTime, SecondsFormat, Utc};
use rustix::fs::{self as unix, AtFlags, FlockOperation, Mode};
use serde_json::{Value, json};
use std::{
    env, fs, io,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    time::SystemTime,
};
const RENAME: &str = "native-folder-rename.json";
pub(crate) fn now() -> String {
    DateTime::<Utc>::from(SystemTime::now()).to_rfc3339_opts(SecondsFormat::Millis, true)
}
fn name(text: &str) -> crate::CoreResult<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut length = 0;
    let text: String = text
        .chars()
        .take_while(|c| {
            length += c.len_utf16();
            length <= 80
        })
        .collect();
    if text.is_empty() {
        return Err(invalid("Connected Folder name is required.").into());
    }
    Ok(text)
}
pub(crate) fn managed_base(state: &Path) -> crate::CoreResult<PathBuf> {
    let dir = env::var_os("AMPLEFILE_CONTENT_DIR")
        .filter(|v| !v.is_empty())
        .map_or_else(|| state.join("spaces"), PathBuf::from);
    std::path::absolute(dir).map_err(Into::into)
}
pub(crate) fn locked(state: &Path) -> crate::CoreResult<OwnedFd> {
    let dir = root_dir_no_link(state)?;
    unix::flock(&dir, FlockOperation::LockExclusive)?;
    recover_rename(state, &dir)?;
    recover_unregistrations(state, &dir)?;
    Ok(dir)
}
fn registered_index(raw: &Value, folder: &ConnectedFolder) -> crate::CoreResult<usize> {
    if raw["pendingRemovals"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|v| v["connectedFolderId"] == folder.id)
    {
        return Err(invalid("A Connected Folder removal is in progress.").into());
    }
    raw["connectedFolders"]
        .as_array()
        .and_then(|a| {
            a.iter().position(|r| {
                r["id"] == folder.id
                    && r["connectedFolderRoot"] == json!(folder.root)
                    && r["location"]["storage"] == folder.location.storage.as_str()
            })
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "The Connected Folder registration changed.",
            )
        })
        .map_err(Into::into)
}
pub(crate) fn pinned(
    folder: &ConnectedFolder,
) -> crate::CoreResult<(OwnedFd, FolderIdentity, Value)> {
    let root = root_dir_no_link(&folder.root)?;
    folder.verify_open_root(&root)?;
    let dir = child_dir(&root, ".amplefile")?;
    let manifest: Value = json_at(&dir, MANIFEST, 1024 * 1024)?;
    let id = identity_from(manifest.clone())?;
    if id.id != folder.id {
        return Err(invalid("The portable Connected Folder identity changed.").into());
    }
    Ok((dir, id, manifest))
}
fn recover_rename(state: &Path, lease: &OwnedFd) -> crate::CoreResult<()> {
    let Some(tx) = optional(json_at::<Value>(lease, RENAME, 128 * 1024))? else {
        return Ok(());
    };
    let expected: ConnectedFolder = serde_json::from_value(tx["folder"].clone())?;
    let label = tx["name"]
        .as_str()
        .ok_or_else(|| invalid("Invalid saved Connected Folder name."))?
        .to_owned();
    let time = tx["updatedAt"]
        .as_str()
        .filter(|s| DateTime::parse_from_rfc3339(s).is_ok())
        .ok_or_else(|| invalid("Invalid saved update time."))?;
    if !valid_id(&expected.id) || name(&label)? != label {
        return Err(invalid("Invalid saved rename intent.").into());
    }
    let (mut raw, _) = registry_data(state)?;
    let i = registered_index(&raw, &expected)?;
    let (meta, identity, manifest) = pinned(&expected)?;
    let previous = &expected.name;
    if (&identity.name != previous && identity.name != label)
        || (raw["connectedFolders"][i]["name"] != *previous
            && raw["connectedFolders"][i]["name"] != label)
    {
        return Err(invalid("The Connected Folder changed after the rename was accepted.").into());
    }
    raw["connectedFolders"][i]["name"] = json!(label);
    raw["connectedFolders"][i]["updatedAt"] = json!(time);
    let updated = ConnectedFolder {
        name: label,
        updated_at: time.to_owned(),
        ..expected
    };
    crate::connect::write_registered_identity(&meta, &updated, Some(manifest))?;
    atomic_json(lease, REGISTRY, &raw, true)?;
    unix::unlinkat(lease, RENAME, AtFlags::empty())?;
    unix::fsync(lease)?;
    Ok(())
}
pub fn recover_folder_edits(state: &Path) -> crate::CoreResult<()> {
    let lease = locked(state)?;
    crate::connect::recover_relocation(state, &lease)?;
    crate::connect::bind_existing_roots(state, &lease)?;
    if let Err(error) = crate::checkpoint::exclusive_rename::recover(state) {
        eprintln!("AmpleFile could not recover rename placeholders: {error}");
    }
    for folder in registry_data(state)?.1.connected_folders {
        if let Err(error) = crate::checkpoint::restore_recovery::recover(state, &lease, &folder) {
            eprintln!("AmpleFile could not recover an interrupted History restore: {error}");
        }
    }
    crate::managed_recovery::recover(state, &lease);
    Ok(())
}

/// Refresh both timestamps after an act changed a registered folder's contents.
/// The effect has already happened, so callers treat this as maintenance.
pub fn touch_connected_folder(state: &Path, folder: &ConnectedFolder) -> crate::CoreResult<()> {
    let lease = locked(state)?;
    let (mut raw, _) = registry_data(state)?;
    let index = registered_index(&raw, folder)?;
    let (metadata, _, previous) = pinned(folder)?;
    let time = now();
    if raw["connectedFolders"][index]["updatedAt"] == time && previous["updatedAt"] == time {
        return Ok(());
    }
    let mut updated = previous.clone();
    updated["updatedAt"] = json!(time);
    atomic_json(&metadata, MANIFEST, &updated, true)?;
    raw["connectedFolders"][index]["updatedAt"] = json!(time);
    if let Err(error) = atomic_json(&lease, REGISTRY, &raw, true) {
        // An error after rename can leave the registry published. Only roll
        // back the portable time if the registry still has its previous value.
        if registry_data(state)
            .is_ok_and(|(stored, _)| stored["connectedFolders"][index]["updatedAt"] != time)
            && json_at::<Value>(&metadata, MANIFEST, 1024 * 1024).is_ok_and(|live| live == updated)
        {
            let _ = atomic_json(&metadata, MANIFEST, &previous, true);
        }
        return Err(error);
    }
    Ok(())
}
pub fn rename_connected_folder(
    state: &Path,
    folder: &ConnectedFolder,
    label: &str,
) -> crate::CoreResult<ConnectedFolder> {
    let label = name(label)?;
    let lease = locked(state)?;
    let (raw, data) = registry_data(state)?;
    registered_index(&raw, folder)?;
    let current = data
        .connected_folders
        .into_iter()
        .find(|f| f.id == folder.id)
        .ok_or_else(|| invalid("The Connected Folder registration changed."))?;
    pinned(&current)?;
    let time = now();
    atomic_json(
        &lease,
        RENAME,
        &json!({"version":1,"folder":current,"name":label,"updatedAt":time}),
        false,
    )?;
    recover_rename(state, &lease)?;
    Ok(ConnectedFolder {
        name: label,
        updated_at: time,
        ..current
    })
}
fn segment(label: &str) -> String {
    let mut value = String::new();
    let mut dash = false;
    for c in label.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || "._-".contains(c) {
            value.push(c);
            dash = false;
        } else if !dash {
            value.push('-');
            dash = true;
        }
    }
    let v = value.trim_matches('-');
    if v.is_empty() || v == "." || v == ".." {
        "connected-folder".into()
    } else {
        v.to_owned()
    }
}
pub fn create_managed_folder(state: &Path, label: &str) -> crate::CoreResult<ConnectedFolder> {
    let label = name(label)?;
    let lease = locked(state)?;
    let (mut raw, data) = registry_data(state)?;
    let base = managed_base(state)?;
    fs::create_dir_all(&base)?;
    let base = fs::canonicalize(base)?;
    let parent = root_dir_no_link(&base)?;
    let stem = segment(&label);
    for n in 1..=10000 {
        let leaf = if n == 1 {
            stem.clone()
        } else {
            format!("{stem}-{n}")
        };
        let root = base.join(&leaf);
        let id = format!(
            "space-{}",
            crate::connect::hash_prefix(b"AmpleFile:connected-folder-id:v1\0", &root)
        );
        if data
            .connected_folders
            .iter()
            .any(|f| f.id == id || f.root == root)
        {
            continue;
        }
        match unix::mkdirat(&parent, leaf.as_str(), Mode::from_raw_mode(0o700)) {
            Ok(()) => {}
            Err(rustix::io::Errno::EXIST) => continue,
            Err(e) => return Err(e.into()),
        }
        let time = now();
        let dir = child_dir(&parent, &leaf)?;
        let root_binding = Some(Box::new(crate::registry::RootBinding::new(
            root.clone(),
            &dir,
        )?));
        let f = ConnectedFolder {
            id,
            root,
            name: label,
            location: FolderLocation {
                kind: "local".into(),
                storage: crate::FolderStorage::Managed,
                provider_hint: None,
            },
            created_at: time.clone(),
            updated_at: time,
            root_binding,
        };
        let meta = ensure_dir_at(&dir, ".amplefile")?;
        crate::connect::publish_identity(&meta, &f)?;
        unix::fsync(&parent)?;
        raw["connectedFolders"]
            .as_array_mut()
            .ok_or_else(|| invalid("Invalid Connected Folder registry."))?
            .push(json!(f));
        atomic_json(&lease, REGISTRY, &raw, true)?;
        let _ = crate::appearance::give_starting_accent(state, &lease, &f.id);
        return Ok(f);
    }
    Err(invalid("Choose a different Connected Folder name.").into())
}
pub fn disconnect_linked_folder(state: &Path, folder: &ConnectedFolder) -> crate::CoreResult<()> {
    if folder.location.storage != crate::FolderStorage::Linked {
        return Err(invalid("A linked Connected Folder is required.").into());
    }
    unregister_folder(state, folder).map(|_| ())
}

/// A pending registry record revokes folder ownership before removing its
/// machine-local cache. The content tree is never opened for removal.
pub fn unregister_folder(state: &Path, folder: &ConnectedFolder) -> crate::CoreResult<bool> {
    let lease = locked(state)?;
    let (mut registry, _) = registry_data(state)?;
    registered_index(&registry, folder)?;
    if folder.location.storage == crate::FolderStorage::Linked {
        // Disconnect retires the registration and its cache. There is no
        // content effect to authorize with the portable manifest.
        root_dir_no_link(&folder.root)?;
    } else {
        pinned(folder)?;
    }
    let transaction = format!("space-removal_{}", uuid::Uuid::new_v4());
    let mut intent = json!({"transactionId":transaction,"connectedFolderId":folder.id,
        "connectedFolderRoot":folder.root,"storage":folder.location.storage,
        "managedBase":null, "managedRootIdentity":null, "managedRootClaimed":false,
        "phase":"requested","requestedAt":now()});
    if folder.location.storage == crate::FolderStorage::Managed {
        intent["folderDisposition"] = json!("preserve");
    }
    if registry.get("pendingRemovals").is_none() {
        registry["pendingRemovals"] = json!([]);
    }
    registry["pendingRemovals"]
        .as_array_mut()
        .ok_or_else(|| invalid("Invalid removal registry."))?
        .push(intent.clone());
    atomic_json(&lease, REGISTRY, &registry, true)?;
    Ok(finish_unregistration(state, &lease, &intent).is_err())
}

fn cleanup_cache(
    state: &Path,
    lease: &OwnedFd,
    folder: &ConnectedFolder,
    transaction: &str,
) -> crate::CoreResult<()> {
    let Some(bucket) =
        optional(child_dir(lease, "state").and_then(|s| child_dir(&s, "connected-folders")))?
    else {
        return Ok(());
    };
    let key = crate::connect::state_key(&folder.root);
    let claim = format!(".{transaction}");
    let before = optional(child_dir(&bucket, &key))?;
    let staged = optional(child_dir(&bucket, &claim))?;
    if before.is_some() && staged.is_some() {
        return Err(invalid("The Connected Folder cache changed while disconnecting.").into());
    }
    let held = if let Some(live) = before {
        if !same_mount(&bucket, &live)? {
            return Err(invalid("The Connected Folder cache is mounted.").into());
        }
        unix::renameat_with(
            &bucket,
            key.as_str(),
            &bucket,
            claim.as_str(),
            unix::RenameFlags::NOREPLACE,
        )?;
        unix::fsync(&bucket)?;
        live
    } else if let Some(staged) = staged {
        staged
    } else {
        return Ok(());
    };
    let check = || -> io::Result<()> {
        let a = unix::fstat(&held)?;
        let b = unix::statat(&bucket, claim.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
        if (a.st_dev, a.st_ino) != (b.st_dev, b.st_ino) || !same_mount(&bucket, &held)? {
            return Err(invalid(
                "The Connected Folder cache changed during cleanup.",
            ));
        }
        Ok(())
    };
    check()?;
    crate::checkpoint::restore_recovery::recover_cache(state, folder, &held)?;
    check()?;
    crate::checkpoint::entries::clear_stage(&held)?;
    check()?;
    unix::unlinkat(&bucket, claim.as_str(), AtFlags::REMOVEDIR)?;
    unix::fsync(&bucket)?;
    Ok(())
}
fn preserve_intent(intent: &Value) -> bool {
    (intent["storage"] == "linked"
        || (intent["storage"] == "managed" && intent["folderDisposition"] == "preserve"))
        && intent["managedBase"].is_null()
        && intent["managedRootIdentity"].is_null()
        && intent["managedRootClaimed"] == false
        && matches!(
            intent["phase"].as_str(),
            Some("requested" | "app-state-removed")
        )
}
fn finish_unregistration(state: &Path, lease: &OwnedFd, intent: &Value) -> crate::CoreResult<()> {
    let (mut registry, data) = registry_data(state)?;
    let transaction = intent["transactionId"]
        .as_str()
        .filter(|v| {
            v.strip_prefix("space-removal_")
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
        })
        .ok_or_else(|| invalid("Invalid removal transaction."))?;
    let f = data
        .connected_folders
        .iter()
        .find(|f| {
            intent["connectedFolderId"] == f.id
                && intent["connectedFolderRoot"] == json!(f.root)
                && intent["storage"] == f.location.storage.as_str()
        })
        .ok_or_else(|| invalid("The Connected Folder registration changed."))?;
    if !preserve_intent(intent)
        || !registry["pendingRemovals"]
            .as_array()
            .is_some_and(|p| p.iter().any(|v| v == intent))
    {
        return Err(invalid("Invalid pending disconnect.").into());
    }
    crate::checkpoint::restore_recovery::recover_content(state, f)?;
    cleanup_cache(state, lease, f, transaction)?;
    crate::appearance::retire(lease, &f.id)?;
    registry["connectedFolders"]
        .as_array_mut()
        .ok_or_else(|| invalid("Invalid Connected Folder registry."))?
        .retain(|v| v["id"] != f.id);
    registry["pendingRemovals"]
        .as_array_mut()
        .ok_or_else(|| invalid("Invalid Connected Folder registry."))?
        .retain(|v| v != intent);
    atomic_json(lease, REGISTRY, &registry, true)
}
pub(crate) fn recover_unregistrations(state: &Path, lease: &OwnedFd) -> crate::CoreResult<()> {
    let (raw, _) = registry_data(state)?;
    for intent in raw["pendingRemovals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| preserve_intent(v))
    {
        // A held volume stays hidden and pending. Other folders remain usable.
        if let Err(err) = finish_unregistration(state, lease, intent) {
            eprintln!("AmpleFile could not finish disconnecting a Connected Folder: {err}");
        }
    }
    Ok(())
}
