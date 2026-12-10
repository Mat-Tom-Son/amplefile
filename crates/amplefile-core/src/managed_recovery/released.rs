//! Adopt a 0.4.1 removal while its pinned folder is still available. Use the
//! same journal and verified transfer as a native managed deletion.
use super::*;

pub(super) fn transaction(claim: &str) -> crate::CoreResult<String> {
    let id = claim
        .strip_prefix(".space-removal-")
        .and_then(|id| uuid::Uuid::parse_str(id).ok())
        .filter(|id| claim == format!(".space-removal-{id}"))
        .ok_or_else(|| invalid("Invalid managed folder removal claim."))?;
    Ok(format!("space-removal_{id}"))
}

pub(super) fn resume(state: &Path, lease: &OwnedFd) -> crate::CoreResult<()> {
    let (raw, data) = registry_data(state)?;
    let deferred = deferred(lease)?;
    for intent in raw["pendingRemovals"].as_array().into_iter().flatten() {
        if intent["storage"] != "managed"
            || intent["folderDisposition"] == "preserve"
            || !matches!(
                intent["phase"].as_str(),
                Some("requested" | "app-state-removed")
            )
        {
            continue;
        }
        let Some(folder) = data
            .connected_folders
            .iter()
            .find(|f| intent["connectedFolderId"] == f.id)
        else {
            continue;
        };
        if data
            .connected_folders
            .iter()
            .any(|f| f.id != folder.id && f.root.starts_with(&folder.root))
            || deferred
                .iter()
                .any(|(_, change)| change.folder.id == folder.id)
        {
            continue;
        }
        if let Err(error) = resume_one(state, lease, folder, intent) {
            eprintln!(
                "AmpleFile kept a pending removal for {}: {error}",
                folder.name
            );
        }
        // A pending native transfer must settle before adopting another one.
        if optional(fs::statat(lease, INTENT, AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from))?
            .is_some()
        {
            break;
        }
    }
    Ok(())
}

fn resume_one(
    state: &Path,
    lease: &OwnedFd,
    folder: &ConnectedFolder,
    intent: &Value,
) -> crate::CoreResult<()> {
    let expected = &intent["managedRootIdentity"];
    let base = std::fs::canonicalize(managed_base(state)?)?;
    if folder.root.parent() != Some(base.as_path())
        || intent["managedBase"]
            .as_str()
            .and_then(|path| std::fs::canonicalize(path).ok())
            .as_ref()
            != Some(&base)
        || expected["managedBaseRealPath"] != json!(base)
        || expected["realPath"] != json!(folder.root)
    {
        return Err(
            invalid("The managed folder is outside its registered content directory.").into(),
        );
    }
    let episode = intent["transactionId"]
        .as_str()
        .ok_or_else(|| invalid("Missing removal transaction."))?;
    let claim = format!(
        ".space-removal-{}",
        episode.strip_prefix("space-removal_").unwrap_or_default()
    );
    if transaction(&claim)? != episode {
        return Err(invalid("Invalid managed folder removal claim.").into());
    }
    let number = |key: &str| {
        expected[key]
            .as_str()
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| invalid("Invalid managed folder identity in pending removal."))
    };
    let identity = Pin {
        dev: number("device")?,
        ino: number("inode")?,
    };
    let parent = root_dir_no_link(&base)?;
    let physical = leaf(&folder.root)?;
    let already_claimed = optional(child_dir(&parent, &claim))?;
    let source = already_claimed
        .as_ref()
        .map_or(physical, |_| claim.as_str());
    let root = child_dir(&parent, source)?;
    let metadata = child_dir(&root, ".amplefile")?;
    if identity.ino == 0
        || pin(&root)? != identity
        || identity_from(json_at(&metadata, MANIFEST, 1024 * 1024)?)?.id != folder.id
    {
        return Err(invalid("The claimed folder identity changed.").into());
    }
    if already_claimed.is_none() {
        transfer(&parent, physical, &parent, &claim, &identity)?;
    }
    let (_store, entries) = store(lease)?;
    let settings: Option<Value> = optional(json_at(&_store, "settings.json", 1024 * 1024))?;
    let days = settings
        .as_ref()
        .map_or(Some(30), |row| row["retentionDays"].as_u64())
        .filter(|days| (1..=365).contains(days))
        .ok_or_else(|| invalid("Invalid Recently Deleted retention."))?;
    let now = DateTime::<Utc>::from(SystemTime::now());
    let id = format!(
        "trash-{}-{}",
        now.format("%Y%m%d%H%M%S"),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    let size = crate::measure_folder_size(&base.join(&claim))?;
    let mut manifest = json!({
        "version":1, "id":id, "kind":"connected-folder","reason":"connected-folders.delete",
        "connectedFolderId":folder.id,"connectedFolderName":folder.name,"originalPath":folder.root,
        "sizeBytes":size.bytes,"deletedAt":now.to_rfc3339_opts(SecondsFormat::Millis,true),
        "restoreBy":(now+chrono::Duration::days(days as i64)).to_rfc3339_opts(SecondsFormat::Millis,true),
        "receiptId":null,"payload":{"kind":"tree","name":physical},"complete":false
    });
    if !size.complete {
        manifest["sizeApproximate"] = true.into();
    }
    let prepared = if same_mount(&entries, &root)? {
        None
    } else {
        Some(
            staging::Prepare::new(lease, staging::Area::Incoming, staging::incoming(lease)?)?
                .copy(&parent, &claim, physical)?,
        )
    };
    let change = Change {
        restore: false,
        folder: folder.clone(),
        entry: id,
        leaf: physical.into(),
        root: identity,
        state: checked_at(&states(lease)?, &state_key(&folder.root))?,
        cross: None,
        retained: None,
        manifest: Some(manifest),
        released_claim: Some(claim),
    };
    let mut change = record(lease, change, prepared)?;
    finish(
        state,
        &TransferLocks {
            registry: lease,
            store: &_store,
        },
        &entries,
        &mut change,
    )
}
