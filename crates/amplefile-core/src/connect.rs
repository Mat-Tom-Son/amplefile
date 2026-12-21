use crate::{
    folder::{path_reserved, usual_path},
    portable::{
        atomic_json, child_dir, ensure_dir_at, invalid, json_at, optional, root_dir,
        root_dir_no_link,
    },
    registry::{
        ConnectedFolder, FolderIdentity, FolderLocation, MANIFEST, REGISTRY, Registry, RootBinding,
        identity_from, registry_data, separated, usual_root,
    },
};
use chrono::{DateTime, SecondsFormat, Utc};
use rustix::fs::{self as unix, FlockOperation};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::{fd::OwnedFd, unix::fs::DirBuilderExt},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(crate) fn hash_prefix(prefix: &[u8], path: &Path) -> String {
    use std::fmt::Write;
    let digest = Sha256::new()
        .chain_update(prefix)
        .chain_update(path.as_os_str().as_encoded_bytes())
        .finalize();
    let mut hash = String::with_capacity(16);
    for byte in &digest[..8] {
        write!(&mut hash, "{byte:02x}").expect("Writing to a String is infallible");
    }
    hash
}

pub(crate) fn state_key(root: &Path) -> String {
    // The release's state-paths.ts preserves ASCII case in this basename.
    let mut name = String::new();
    let mut in_replacement = false;
    for b in root.file_name().unwrap_or_default().as_encoded_bytes() {
        if b.is_ascii_alphanumeric() || b"._-".contains(b) {
            name.push(*b as char);
            in_replacement = false;
        } else if !in_replacement {
            name.push('-');
            in_replacement = true;
        }
    }
    let name = name.trim_matches('-');
    let name = if name.is_empty() {
        "space"
    } else {
        &name[..name.len().min(40)]
    };
    format!("{name}-{}", hash_prefix(b"", root))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Relocation<'a> {
    version: u8,
    connected_folder_id: &'a str,
    from_root: &'a Path,
    to_root: &'a Path,
}

fn state_parent(state: &OwnedFd) -> crate::CoreResult<OwnedFd> {
    child_dir(&child_dir(state, "state")?, "connected-folders")
}

fn relocate(
    state: &OwnedFd,
    from: &Path,
    to: &Path,
    id: &str,
    apply: bool,
) -> crate::CoreResult<()> {
    let Some(parent) = optional(state_parent(state))? else {
        return Ok(());
    };
    let old_key = state_key(from);
    let new_key = state_key(to);
    if old_key == new_key {
        return Ok(());
    }
    let marker = Relocation {
        version: 1,
        connected_folder_id: id,
        from_root: from,
        to_root: to,
    };
    let old = optional(child_dir(&parent, &old_key))?;
    let new = optional(child_dir(&parent, &new_key))?;
    if let Some(dest) = new {
        if old.is_none()
            && optional(json_at::<Value>(&dest, "state-relocation.json", 8192))?
                == Some(serde_json::to_value(&marker)?)
        {
            return Ok(());
        }
        return Err(invalid("The destination has unrelated Connected Folder state.").into());
    }
    if let Some(source) = old.filter(|_| apply) {
        atomic_json(&source, "state-relocation.json", &marker, true)?;
        unix::renameat_with(
            &parent,
            old_key.as_str(),
            &parent,
            new_key.as_str(),
            unix::RenameFlags::NOREPLACE,
        )?;
        unix::fsync(&parent)?;
    }
    Ok(())
}

pub(crate) fn bind_existing_roots(state: &Path, lease: &OwnedFd) -> crate::CoreResult<()> {
    let (mut raw, registry) = registry_data(state)?;
    let mut changed = false;
    for (index, folder) in registry.connected_folders.iter().enumerate() {
        if registry
            .pending_removals
            .iter()
            .any(|removal| removal.connected_folder_id == folder.id)
        {
            continue;
        }
        if let Some(binding) = folder.root_binding.as_deref() {
            if let Some(upgraded) = binding.upgraded_at_physical(&folder.id) {
                raw["connectedFolders"][index]["rootBinding"] = serde_json::to_value(upgraded)?;
                changed = true;
            }
            continue;
        }
        let pin = (|| -> io::Result<RootBinding> {
            let physical = usual_root(&fs::canonicalize(&folder.root)?);
            let dir = root_dir_no_link(&physical)?;
            let identity = json_at(&child_dir(&dir, ".amplefile")?, MANIFEST, 1024 * 1024)
                .and_then(identity_from)?;
            if identity.id != folder.id {
                return Err(invalid("The portable Connected Folder identity changed."));
            }
            RootBinding::new(physical, &dir).map_err(Into::into)
        })();
        if let Ok(binding) = pin {
            raw["connectedFolders"][index]["rootBinding"] = serde_json::to_value(binding)?;
            changed = true;
        }
    }
    if changed {
        atomic_json(lease, REGISTRY, &raw, true)?;
    }
    Ok(())
}

const RELOCATION: &str = "connected-folder-relocation.json";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegistrationRelocation {
    from: PathBuf,
    folder: ConnectedFolder,
}

pub(crate) fn recover_relocation(state: &Path, lease: &OwnedFd) -> crate::CoreResult<()> {
    let Some(intent) = optional(json_at::<RegistrationRelocation>(
        lease,
        RELOCATION,
        128 * 1024,
    ))?
    else {
        return Ok(());
    };
    let (mut raw, registry) = registry_data(state)?;
    let folder = &intent.folder;
    if !intent.from.is_absolute()
        || !folder.root.is_absolute()
        || !registry.connected_folders.iter().any(|current| {
            current.id == folder.id && (current.root == intent.from || current.root == folder.root)
        })
    {
        return Err(invalid("Invalid Connected Folder relocation.").into());
    }
    complete_relocation(lease, &mut raw, &intent, || Ok(()))
}

fn complete_relocation(
    lease: &OwnedFd,
    raw: &mut Value,
    intent: &RegistrationRelocation,
    after_move: impl FnOnce() -> io::Result<()>,
) -> crate::CoreResult<()> {
    relocate(
        lease,
        &intent.from,
        &intent.folder.root,
        &intent.folder.id,
        true,
    )?;
    after_move()?;
    save_registration(lease, raw, &intent.folder)?;
    unix::unlinkat(lease, RELOCATION, unix::AtFlags::empty())?;
    unix::fsync(lease)?;
    Ok(())
}

fn save_relocation(
    lease: &OwnedFd,
    raw: &mut Value,
    from: PathBuf,
    folder: &ConnectedFolder,
    after_move: impl FnOnce() -> io::Result<()>,
) -> crate::CoreResult<()> {
    relocate(lease, &from, &folder.root, &folder.id, false)?;
    let intent = RegistrationRelocation {
        from,
        folder: folder.clone(),
    };
    atomic_json(lease, RELOCATION, &intent, false)?;
    complete_relocation(lease, raw, &intent, after_move)
}

pub(crate) fn projected_path(path: &Path) -> crate::CoreResult<PathBuf> {
    match fs::canonicalize(path) {
        Ok(path) => Ok(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let absolute = std::path::absolute(path)?;
            let parent = absolute.parent().ok_or(e)?;
            let leaf = absolute
                .file_name()
                .ok_or_else(|| invalid("Invalid application state directory."))?;
            Ok(projected_path(parent)?.join(leaf))
        }
        Err(e) => Err(e.into()),
    }
}

const STATE_OVERLAP: &str = "Linked folders cannot contain, or be contained by, AmpleFile application data. Choose a different folder.";
const IDENTITY_IN_USE: &str = "This Connected Folder identity is already linked to another folder.";
const REMOVAL_PENDING: &str =
    "This Connected Folder is still being removed. Restart AmpleFile to retry its cleanup.";

impl Registry {
    /// Explicitly register one ordinary directory. Reads never create identity.
    pub fn connect(state: &Path, folder: &Path) -> io::Result<ConnectedFolder> {
        Self::connect_with_identity(state, folder)
            .map(|(folder, _)| folder)
            .map_err(std::io::Error::from)
    }
    /// The file window can connect a child using its open registration as
    /// the trust root. It may not connect through another Worker's boundary.
    pub fn connect_nested_with_identity(
        state: &Path,
        container: &str,
        target: &Path,
    ) -> crate::CoreResult<(ConnectedFolder, bool)> {
        Self::connect_nested_checked(state, container, target, || Ok(()))
    }

    fn connect_nested_checked(
        state: &Path,
        container: &str,
        target: &Path,
        before_connect: impl FnOnce() -> io::Result<()>,
    ) -> crate::CoreResult<(ConnectedFolder, bool)> {
        let registry = Self::load(state)?;
        let parent = registry.select(container)?;
        Self::repair_identity(state, parent)?;
        let target = crate::registry::lexical(target)?;
        let relative = parent
            .relative_path(&target)
            .ok()
            .filter(|path| !path.as_os_str().is_empty())
            .ok_or_else(|| invalid("Choose a folder inside this Connected Folder."))?;
        if relative.components().any(|part| {
            part.as_os_str()
                .to_str()
                .is_some_and(crate::folder::always_hidden)
        }) {
            return Err(invalid("That folder is hidden AmpleFile or Pi data.").into());
        }

        let missing = || {
            io::Error::new(
                io::ErrorKind::NotFound,
                "That folder no longer exists here.",
            )
        };
        let physical_parent = parent.physical_root()?;
        let mut directory = root_dir_no_link(&parent.root)?;
        parent.verify_open_root(&directory)?;
        for part in relative.components() {
            directory = child_dir(&directory, part.as_os_str().to_str().ok_or_else(missing)?)
                .map_err(|_| missing())?;
        }
        let written = parent.root.join(relative);
        let physical = fs::canonicalize(&written)?;
        let (_, data) = registry_data(state)?;
        let nested = data
            .connected_folders
            .iter()
            .filter(|folder| folder.id != parent.id)
            .filter_map(|folder| {
                let root = folder.physical_root().ok()?;
                let within = parent.relative_path(&root).ok()?;
                (!within.as_os_str().is_empty() && physical.starts_with(&root))
                    .then(|| (within.to_owned(), root == physical))
            })
            .min_by_key(|(path, exact)| (!exact, path.components().count()));
        if let Some((nested, exact)) = nested {
            let path = relative.display();
            let message = if exact {
                format!("{path} already has its own Worker.")
            } else {
                format!(
                    "{path} belongs to the {} Connected Folder. Open that Connected Folder to do this.",
                    nested.display()
                )
            };
            return Err(crate::CoreError::with_kind(
                io::ErrorKind::AlreadyExists,
                message,
            ));
        }
        let target = unix::fstat(&directory)?;
        before_connect()?;
        Self::connect_checked(state, &written, |resolved, opened| {
            if resolved == physical
                && resolved.starts_with(&physical_parent)
                && resolved != physical_parent
                && (opened.st_dev, opened.st_ino) == (target.st_dev, target.st_ino)
            {
                Ok(())
            } else {
                Err(missing())
            }
        })
    }

    /// Reports whether this registration minted the portable identity while
    /// holding the registry lease. Restoring or moving an identity returns false.
    pub fn connect_with_identity(
        state: &Path,
        folder: &Path,
    ) -> crate::CoreResult<(ConnectedFolder, bool)> {
        Self::connect_checked(state, folder, |_, _| Ok(()))
    }

    fn connect_checked(
        state: &Path,
        folder: &Path,
        check_target: impl Fn(&Path, &unix::Stat) -> io::Result<()>,
    ) -> crate::CoreResult<(ConnectedFolder, bool)> {
        let folder = crate::registry::lexical(folder)?;
        if folder.parent().is_none() {
            return Err(invalid("A filesystem root cannot be used as a Connected Folder.").into());
        }
        let missing = || invalid("The folder selected for this Connected Folder does not exist.");
        match optional(fs::symlink_metadata(&folder))? {
            Some(info) if info.is_symlink() => {
                return Err(
                    invalid("A Connected Folder cannot be a symbolic link or junction.").into(),
                );
            }
            Some(info) if info.is_dir() => {}
            _ => return Err(missing().into()),
        }
        let root = usual_path(folder.clone())?;
        let physical = usual_path(fs::canonicalize(&root)?)?;
        let dir = root_dir_no_link(&root)?;
        let pinned = unix::fstat(&dir)?;
        let binding = RootBinding::new(physical.clone(), &dir)?;
        check_target(&physical, &pinned)?;
        let moved = || invalid("The Connected Folder registration changed.");
        let verify = |path: &Path| -> io::Result<()> {
            if fs::canonicalize(path).is_ok_and(|resolved| usual_root(&resolved) == physical)
                && root_dir_no_link(path)
                    .and_then(|current| Ok(unix::fstat(current)?))
                    .is_ok_and(|current| {
                        (current.st_dev, current.st_ino) == (pinned.st_dev, pinned.st_ino)
                    })
            {
                check_target(&physical, &pinned)
            } else {
                Err(moved())
            }
        };
        let state = usual_root(&projected_path(state)?);
        if root.to_str().is_none() || path_reserved(&root) || path_reserved(&physical) {
            return Err(
                invalid("Choose a content folder outside AmpleFile application data.").into(),
            );
        }
        // Allow a linked descendant of a managed folder only if that managed
        // ancestor is present in this registry.
        if state.starts_with(&physical) || (!state.exists() && physical.starts_with(&state)) {
            return Err(invalid(STATE_OVERLAP).into());
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&state)?;
        let state_dir = root_dir(&state)?;
        unix::flock(&state_dir, FlockOperation::LockExclusive)?;
        recover_relocation(&state, &state_dir)?;
        crate::registrations::recover_unregistrations(&state, &state_dir)?;
        let (mut raw, mut data) = registry_data(&state)?;
        let legacy_bindings: std::collections::HashSet<String> = data
            .connected_folders
            .iter()
            .filter(|f| {
                f.root_binding
                    .as_deref()
                    .is_some_and(RootBinding::needs_filesystem_upgrade)
            })
            .map(|f| f.id.clone())
            .collect();
        for folder in &mut data.connected_folders {
            if let Some(binding) = folder.root_binding.as_deref_mut() {
                binding.refresh_legacy_in_memory(&folder.id);
            }
        }
        let existing = data
            .connected_folders
            .iter()
            .find(|f| f.root == root)
            .or_else(|| {
                data.connected_folders
                    .iter()
                    .find(|f| f.is_root(&physical) && f.is_root(&f.root))
            });
        if !separated(&physical, &state, &data.connected_folders)
            && !existing.is_some_and(|f| f.location.storage == crate::FolderStorage::Managed)
        {
            return Err(invalid(STATE_OVERLAP).into());
        }
        if data.pending_removals.iter().any(|r| {
            physical != r.connected_folder_root
                && root != r.connected_folder_root
                && r.storage == crate::FolderStorage::Managed
                && r.folder_disposition.as_deref() != Some("preserve")
                && (physical.starts_with(&r.connected_folder_root)
                    || root.starts_with(&r.connected_folder_root))
        }) {
            return Err(crate::CoreError::with_kind(
                io::ErrorKind::AlreadyExists,
                "This folder belongs to a Connected Folder that is still being removed. Wait for its cleanup before registering it.",
            ));
        }
        if data
            .pending_removals
            .iter()
            .any(|r| physical == r.connected_folder_root || root == r.connected_folder_root)
        {
            return Err(invalid(REMOVAL_PENDING).into());
        }
        verify(&folder)?;
        if let Some(existing) = existing {
            verify(&existing.root)?;
            existing.verify_open_root(&dir)?;
        }
        let metadata = ensure_dir_at(&dir, ".amplefile")?;
        let manifest = manifest_document(&metadata)?;
        if let Some(existing) = existing {
            if let Some(id) = manifest
                .as_ref()
                .and_then(|document| document["id"].as_str())
                && id != existing.id
                && data.connected_folders.iter().any(|folder| folder.id == id)
            {
                return Err(invalid(IDENTITY_IN_USE).into());
            }
            verify(&folder)?;
            verify(&existing.root)?;
            let mut existing = existing.clone();
            let needs_binding = existing.root_binding.is_none()
                || (legacy_bindings.contains(&existing.id) && binding.has_filesystem());
            existing.root_binding = Some(Box::new(binding));
            write_registered_identity(&metadata, &existing, manifest)?;
            // A preview registration may have discarded the chosen spelling.
            if existing.location.storage == crate::FolderStorage::Linked
                && existing.root == physical
                && root != physical
            {
                let from = std::mem::replace(&mut existing.root, root);
                save_relocation(&state_dir, &mut raw, from, &existing, || Ok(()))?;
            } else if needs_binding {
                save_registration(&state_dir, &mut raw, &existing)?;
            }
            return Ok((existing, false));
        }
        let portable = manifest.clone().and_then(|value| identity_from(value).ok());
        let now =
            DateTime::<Utc>::from(SystemTime::now()).to_rfc3339_opts(SecondsFormat::Millis, true);
        let id = portable.as_ref().map(|f| f.id.clone()).unwrap_or_else(|| {
            format!(
                "space-{}",
                hash_prefix(b"AmpleFile:connected-folder-id:v1\0", &root)
            )
        });
        let owner = data.connected_folders.iter().find(|f| f.id == id);
        if let Some(prior) = owner {
            if data
                .pending_removals
                .iter()
                .any(|r| r.connected_folder_id == id)
            {
                return Err(invalid(REMOVAL_PENDING).into());
            }
            let still_owns_registration = if prior.root_binding.is_some() {
                optional(fs::symlink_metadata(&prior.root))?.is_some() && prior.is_root(&prior.root)
            } else {
                optional(fs::symlink_metadata(&prior.root))?.is_some()
            };
            if portable.is_none() || still_owns_registration {
                return Err(invalid(IDENTITY_IN_USE).into());
            }
        }
        verify(&folder)?;
        let provider_hint = root
            .components()
            .any(|c| {
                ["google drive", "my drive", "shared drives", "drivefs"]
                    .iter()
                    .any(|s| c.as_os_str().to_string_lossy().eq_ignore_ascii_case(s))
            })
            .then(|| "google-drive".into());
        let folder = ConnectedFolder {
            id,
            name: portable
                .as_ref()
                .map(|p| p.name.clone())
                .or_else(|| {
                    root.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                })
                .ok_or_else(|| invalid("The Connected Folder needs a name."))?,
            root,
            location: FolderLocation {
                kind: "local".into(),
                storage: crate::FolderStorage::Linked,
                provider_hint,
            },
            created_at: portable
                .as_ref()
                .map(|p| p.created_at.clone())
                .unwrap_or_else(|| now.clone()),
            updated_at: now,
            root_binding: Some(Box::new(binding)),
        };
        if portable.is_some() {
            write_registered_identity(&metadata, &folder, manifest)?;
        } else {
            publish_identity(&metadata, &folder)?;
        }
        if let Some(prior) = owner {
            save_relocation(&state_dir, &mut raw, prior.root.clone(), &folder, || Ok(()))?;
        } else {
            save_registration(&state_dir, &mut raw, &folder)?;
        }
        if portable.is_none() {
            let _ = crate::appearance::give_starting_accent(&state, &state_dir, &folder.id);
        }
        Ok((folder, portable.is_none()))
    }
}

fn save_registration(
    state_dir: &OwnedFd,
    raw: &mut Value,
    folder: &ConnectedFolder,
) -> crate::CoreResult<()> {
    let record = serde_json::to_value(folder)?;
    let rows = raw["connectedFolders"]
        .as_array_mut()
        .ok_or_else(|| invalid("Invalid registry."))?;
    if let Some(row) = rows.iter_mut().find(|f| f["id"] == folder.id) {
        row.as_object_mut()
            .ok_or_else(|| invalid("Invalid Connected Folder registration."))?
            .extend(
                record
                    .as_object()
                    .ok_or_else(|| invalid("Invalid Connected Folder record."))?
                    .clone(),
            );
    } else {
        rows.push(record);
    }
    atomic_json(state_dir, REGISTRY, raw, true)
}

fn manifest_document(dir: &OwnedFd) -> crate::CoreResult<Option<Value>> {
    match json_at(dir, MANIFEST, 1024 * 1024) {
        Ok(value) => Ok(Some(value)),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                || error
                    .get_ref()
                    .is_some_and(|inner| inner.downcast_ref::<serde_json::Error>().is_some()) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn publish_identity(dir: &OwnedFd, folder: &ConnectedFolder) -> crate::CoreResult<()> {
    let identity = registered_identity(folder);
    match atomic_json(dir, MANIFEST, &identity, false) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let raw = manifest_document(dir)?;
            if let Some(existing) = raw.clone().and_then(|value| identity_from(value).ok()) {
                return if existing.id == identity.id {
                    Ok(())
                } else {
                    Err(invalid("The folder identity changed during registration.").into())
                };
            }
            write_registered_identity(dir, folder, raw)
        }
        result => result,
    }
}

fn registered_identity(folder: &ConnectedFolder) -> FolderIdentity {
    FolderIdentity {
        version: 1,
        id: folder.id.clone(),
        name: folder.name.clone(),
        created_at: folder.created_at.clone(),
        updated_at: folder.updated_at.clone(),
    }
}

pub(crate) fn write_registered_identity(
    dir: &OwnedFd,
    folder: &ConnectedFolder,
    existing: Option<Value>,
) -> crate::CoreResult<()> {
    let updated = serde_json::to_value(registered_identity(folder))?;
    let mut fields = existing
        .as_ref()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Value::Object(mut identity) = updated {
        if fields
            .get("version")
            .and_then(Value::as_u64)
            .is_some_and(|v| v > 1)
        {
            identity.remove("version");
        }
        fields.extend(identity);
    }
    let merged = Value::Object(fields);
    if existing.as_ref() == Some(&merged) {
        return Ok(());
    }
    atomic_json(dir, MANIFEST, &merged, true)
}

/// A registered folder can recover missing metadata. A valid identity for
/// another folder still fences ordinary access.
pub(crate) fn ensure_identity(root: &OwnedFd, folder: &ConnectedFolder) -> crate::CoreResult<()> {
    folder.verify_open_root(root)?;
    let repair = folder.can_repair_missing_identity()?;
    let dir = if repair {
        ensure_dir_at(root, ".amplefile")?
    } else {
        child_dir(root, ".amplefile")
            .map_err(|_| invalid("The Connected Folder registration changed."))?
    };
    match manifest_document(&dir)?.and_then(|value| identity_from(value).ok()) {
        Some(identity) if identity.id == folder.id => Ok(()),
        Some(_) => Err(invalid("The portable Connected Folder identity changed.").into()),
        None if repair => publish_identity(&dir, folder),
        None => Err(invalid("The Connected Folder registration changed.").into()),
    }
}

impl Registry {
    /// Repair only the still-registered root, under the registry read lease.
    pub fn repair_identity(state: &Path, folder: &ConnectedFolder) -> crate::CoreResult<()> {
        if root_dir_no_link(&folder.root)
            .and_then(|dir| {
                folder.verify_open_root(&dir)?;
                json_at(&child_dir(&dir, ".amplefile")?, MANIFEST, 1024 * 1024)
            })
            .and_then(identity_from)
            .is_ok_and(|identity| identity.id == folder.id)
        {
            return Ok(());
        }
        let lease = root_dir(state)?;
        unix::flock(&lease, FlockOperation::LockShared)?;
        let registry = Self::load(state)?;
        let current = registry.select(&folder.id)?;
        if current.id != folder.id || current.root != folder.root {
            return Err(invalid("The Connected Folder registration changed.").into());
        }
        ensure_identity(&crate::portable::root_dir_no_link(&current.root)?, current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::symlink, process::Command};

    #[test]
    fn interrupted_reconnect_recovers_history_before_the_engine_serves_it() -> io::Result<()> {
        const FIXTURE: &str = "AMPLEFILE_TEST_RELOCATION_PROFILE";
        if let Some(fixture) = std::env::var_os(FIXTURE) {
            let fixture = PathBuf::from(fixture);
            let state = fixture.join("profile");
            let lease = root_dir(&state)?;
            unix::flock(&lease, FlockOperation::LockExclusive)?;
            let (mut raw, data) = registry_data(&state)?;
            let mut folder = data.connected_folders[0].clone();
            let from = std::mem::replace(&mut folder.root, fixture.join("written/Project"));
            save_relocation(&lease, &mut raw, from, &folder, || std::process::exit(96))?;
            panic!("the relocation did not reach the injected interruption");
        }
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("profile");
        let storage = fixture.path().join("storage");
        let physical = storage.join("Project");
        fs::create_dir_all(&physical)?;
        symlink(&storage, fixture.path().join("written"))?;
        fs::write(physical.join("notes.txt"), b"recoverable History")?;
        let folder = Registry::connect(&state, &physical)?;
        let point = crate::save_checkpoint(&state, &folder, None)?;
        let status = Command::new(std::env::current_exe()?)
            .args(["--exact", "connect::tests::interrupted_reconnect_recovers_history_before_the_engine_serves_it"])
            .env(FIXTURE, fixture.path())
            .status()?;
        assert_eq!(status.code(), Some(96));
        let written = fixture.path().join("written/Project");
        assert!(crate::list_checkpoints(&state, &physical)?.is_empty());
        assert_eq!(Registry::load(&state)?.select(&folder.id)?.root, physical);
        crate::recover_folder_edits(&state)?;
        assert_eq!(Registry::load(&state)?.select(&folder.id)?.root, written);
        assert_eq!(
            crate::list_checkpoints(&state, &written)?[0].checkpoint_id,
            point.checkpoint.checkpoint_id
        );
        assert!(!state.join(RELOCATION).exists());
        crate::recover_folder_edits(&state)?;
        assert_eq!(crate::list_checkpoints(&state, &written)?.len(), 1);
        Ok(())
    }

    #[test]
    fn nested_connect_refuses_a_changed_target_after_the_parent_walk() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("profile");
        let parent = fixture.path().join("parent");
        let child = parent.join("child");
        fs::create_dir_all(&child)?;
        let registered = Registry::connect(&state, &parent)?;
        let refused = Registry::connect_nested_checked(&state, &registered.id, &child, || {
            fs::rename(&child, fixture.path().join("moved-child"))?;
            fs::create_dir(&child)
        })
        .unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::NotFound);
        assert!(!child.join(".amplefile").exists());
        assert_eq!(Registry::load(&state)?.folders().len(), 1);
        Ok(())
    }
}
