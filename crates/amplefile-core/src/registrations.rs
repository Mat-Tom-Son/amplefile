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
fn name(text: &str) -> io::Result<String> {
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
        return Err(invalid("Connected Folder name is required."));
    }
    Ok(text)
}
pub(crate) fn managed_base(state: &Path) -> io::Result<PathBuf> {
    let dir = env::var_os("AMPLEFILE_CONTENT_DIR")
        .filter(|v| !v.is_empty())
        .map_or_else(|| state.join("spaces"), PathBuf::from);
    std::path::absolute(dir)
}
pub(crate) fn locked(state: &Path) -> io::Result<OwnedFd> {
    let dir = root_dir_no_link(state)?;
    unix::flock(&dir, FlockOperation::LockExclusive)?;
    recover_rename(state, &dir)?;
    crate::managed_recovery::recover(state, &dir)?;
    Ok(dir)
}
fn registered_index(raw: &Value, folder: &ConnectedFolder) -> io::Result<usize> {
    if raw["pendingRemovals"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|v| v["connectedFolderId"] == folder.id)
    {
        return Err(invalid("A Connected Folder removal is in progress."));
    }
    raw["connectedFolders"]
        .as_array()
        .and_then(|a| {
            a.iter().position(|r| {
                r["id"] == folder.id
                    && r["connectedFolderRoot"] == json!(folder.root)
                    && r["location"]["storage"] == folder.location.storage
            })
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "The Connected Folder registration changed.",
            )
        })
}
pub(crate) fn pinned(folder: &ConnectedFolder) -> io::Result<(OwnedFd, FolderIdentity)> {
    let dir = child_dir(&root_dir_no_link(&folder.root)?, ".amplefile")?;
    let id = identity_from(json_at(&dir, MANIFEST, 1024 * 1024)?)?;
    if id.id != folder.id {
        return Err(invalid("The portable Connected Folder identity changed."));
    }
    Ok((dir, id))
}
fn recover_rename(state: &Path, lease: &OwnedFd) -> io::Result<()> {
    let Some(tx) = optional(json_at::<Value>(lease, RENAME, 128 * 1024))? else {
        return Ok(());
    };
    let expected: ConnectedFolder = serde_json::from_value(tx["folder"].clone())?;
    let mut label = tx["name"]
        .as_str()
        .ok_or_else(|| invalid("Invalid saved Connected Folder name."))?
        .to_owned();
    let time = tx["updatedAt"]
        .as_str()
        .filter(|s| DateTime::parse_from_rfc3339(s).is_ok())
        .ok_or_else(|| invalid("Invalid saved update time."))?;
    if !valid_id(&expected.id) || name(&label)? != label {
        return Err(invalid("Invalid saved rename intent."));
    }
    let (mut raw, _) = registry_data(state)?;
    let i = registered_index(&raw, &expected)?;
    let (meta, mut identity) = pinned(&expected)?;
    let previous = &expected.name;
    if (&identity.name != previous && identity.name != label)
        || (raw["connectedFolders"][i]["name"] != *previous
            && raw["connectedFolders"][i]["name"] != label)
    {
        return Err(invalid(
            "The Connected Folder changed after the rename was accepted.",
        ));
    }
    raw["connectedFolders"][i]["name"] = json!(label);
    raw["connectedFolders"][i]["updatedAt"] = json!(time);
    std::mem::swap(&mut identity.name, &mut label);
    identity.updated_at = time.to_owned();
    atomic_json(&meta, MANIFEST, &identity, true)?;
    atomic_json(lease, REGISTRY, &raw, true)?;
    unix::unlinkat(lease, RENAME, AtFlags::empty())?;
    unix::fsync(lease)?;
    Ok(())
}
pub fn recover_folder_edits(state: &Path) -> io::Result<()> {
    drop(locked(state)?);
    Ok(())
}
pub fn rename_connected_folder(
    state: &Path,
    folder: &ConnectedFolder,
    label: &str,
) -> io::Result<ConnectedFolder> {
    let label = name(label)?;
    let lease = locked(state)?;
    let (raw, data) = registry_data(state)?;
    registered_index(&raw, folder)?;
    let current = data
        .connected_folders
        .into_iter()
        .find(|f| f.id == folder.id)
        .unwrap();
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
pub fn create_managed_folder(state: &Path, label: &str) -> io::Result<ConnectedFolder> {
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
        let f = ConnectedFolder {
            id,
            root,
            name: label,
            location: FolderLocation {
                kind: "local".into(),
                storage: "managed".into(),
                provider_hint: None,
            },
            created_at: time.clone(),
            updated_at: time,
        };
        let dir = child_dir(&parent, &leaf)?;
        let meta = ensure_dir_at(&dir, ".amplefile")?;
        crate::connect::publish_identity(&meta, &f)?;
        unix::fsync(&parent)?;
        raw["connectedFolders"]
            .as_array_mut()
            .unwrap()
            .push(json!(f));
        atomic_json(&lease, REGISTRY, &raw, true)?;
        return Ok(f);
    }
    Err(invalid("Choose a different Connected Folder name."))
}
pub fn disconnect_linked_folder(state: &Path, folder: &ConnectedFolder) -> io::Result<()> {
    if folder.location.storage != "linked" {
        return Err(invalid("A linked Connected Folder is required."));
    }
    unregister_folder(state, folder)
}
pub fn unregister_folder(state: &Path, folder: &ConnectedFolder) -> io::Result<()> {
    let lease = locked(state)?;
    let (mut raw, _) = registry_data(state)?;
    let i = registered_index(&raw, folder)?;
    pinned(folder)?;
    raw["connectedFolders"].as_array_mut().unwrap().remove(i);
    atomic_json(&lease, REGISTRY, &raw, true)
}
