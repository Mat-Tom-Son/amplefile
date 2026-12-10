//! Remove expired or explicitly selected recovery entries under the store lease.
use super::*;

pub fn set_recently_deleted_retention(state: &Path, days: u64) -> crate::CoreResult<()> {
    if !(1..=365).contains(&days) {
        return Err(invalid("Choose between 1 and 365 days.").into());
    }
    let root = root_dir(state)?;
    let store = ensure_dir_at(&root, "recently-deleted")?;
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let mut settings: Value = optional(json_at(&store, "settings.json", 1024 * 1024))?
        .unwrap_or_else(|| json!({"version":1,"retentionDays":30,"lastPurgeAt":null}));
    if settings["version"] != 1 {
        return Err(invalid("Invalid retention settings.").into());
    }
    settings["retentionDays"] = json!(days);
    atomic_json(&store, "settings.json", &settings, true)?;
    if let Some(entries) = optional(child_dir(&store, "entries"))? {
        for id in filenames(&entries)?.into_iter().filter(|v| valid_id(v)) {
            let Ok(dir) = child_dir(&entries, &id) else {
                continue;
            };
            let Ok(mut m) = read_entry(&dir, &id, false) else {
                continue;
            };
            let Ok(start) = DateTime::parse_from_rfc3339(value_text(&m, "deletedAt")?) else {
                continue;
            };
            let end = start
                .checked_add_signed(chrono::Duration::days(days as i64))
                .ok_or_else(|| invalid("Invalid recovery timestamp."))?;
            m["restoreBy"] = json!(end.to_utc().to_rfc3339_opts(SecondsFormat::Millis, true));
            atomic_json(&dir, "manifest.json", &m, true)?;
        }
    }
    Ok(())
}
#[derive(Debug, Default, Serialize)]
pub struct RetentionPurge {
    pub purged: Vec<String>,
    pub held: Vec<String>,
    pub failed: Vec<Value>,
}
// Permanent removal and retention both verify the exact, staged entry before erasure.
fn purge_record(
    entries: &OwnedFd,
    id: &str,
    now: DateTime<Utc>,
    expired_only: bool,
) -> crate::CoreResult<Option<bool>> {
    let dir = child_dir(entries, id)?;
    let selected = fs::fstat(&dir)?;
    if !crate::portable::same_mount(entries, &dir)? {
        return Ok(Some(false));
    }
    let mut m = read_entry(&dir, id, true)?;
    if !m["held"].is_null() {
        return Ok(Some(false));
    }
    let deleted =
        DateTime::parse_from_rfc3339(value_text(&m, "deletedAt")?).map_err(io::Error::other)?;
    let until =
        DateTime::parse_from_rfc3339(value_text(&m, "restoreBy")?).map_err(io::Error::other)?;
    if until <= deleted {
        return Err(invalid("Invalid recovery deadline.").into());
    }
    if expired_only && until > now {
        return Ok(None);
    }
    let names = filenames(&dir)?;
    if names.iter().any(|n| {
        !matches!(
            n.as_str(),
            "." | ".." | "manifest.json" | "payload" | "state"
        )
    }) {
        return Err(invalid("This entry contains unrecognized records.").into());
    }
    let name = CString::new(id)?;
    // The release counts the entries under this recovery record, excluding
    // the record folder itself. Keep the root in the fingerprint.
    let pin = match entries::bounded_fingerprint(entries, &name, RECOVERY_WALK_LIMIT + 1) {
        Ok(v) => v,
        Err(_) => {
            m["held"] = json!({"reason":"unreadable","noticedAt":now.to_rfc3339_opts(SecondsFormat::Millis,true)});
            atomic_json(&dir, "manifest.json", &m, true)?;
            return Ok(Some(false));
        }
    };
    let stage = Stage::new(entries)?;
    fs::renameat_with(entries, id, &stage.dir, id, RenameFlags::NOREPLACE)?;
    // On a failed recheck restore the intact record, never erase it.
    let mut stage = stage;
    stage.preserve = true;
    let stage_matches = fs::statat(&stage.dir, id, AtFlags::SYMLINK_NOFOLLOW)
        .is_ok_and(|st| (st.st_dev, st.st_ino) == (selected.st_dev, selected.st_ino));
    if !stage_matches
        || !matches!(entries::bounded_fingerprint(&stage.dir, &name, RECOVERY_WALK_LIMIT + 1), Ok(actual) if actual == pin)
    {
        fs::renameat_with(&stage.dir, id, entries, id, RenameFlags::NOREPLACE)?;
        stage.preserve = false;
        return Err(invalid("The recovery entry changed during retention cleanup.").into());
    }
    // Removal returns its error; Stage's best-effort cleanup is never the outcome.
    if let Err(e) = entries::clear_stage(&dir) {
        let _ = fs::renameat_with(&stage.dir, id, entries, id, RenameFlags::NOREPLACE);
        return Err(e);
    }
    fs::unlinkat(&stage.dir, id, AtFlags::REMOVEDIR)?;
    stage.preserve = false;
    fs::fsync(entries)?;
    Ok(Some(true))
}

/// Permanently remove one confirmed item, using the same pinned erasure as retention.
pub fn delete_recently_deleted(state: &Path, id: &str) -> crate::CoreResult<Value> {
    if !valid_id(id) {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::NotFound,
            "That item is no longer in Recently deleted.",
        ));
    }
    let Some(store) =
        optional(root_dir(state).and_then(|root| child_dir(&root, "recently-deleted")))?
    else {
        return Ok(json!({"removed":false}));
    };
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let Some(entries) = optional(child_dir(&store, "entries"))? else {
        return Ok(json!({"removed":false}));
    };
    if !crate::portable::same_mount(&store, &entries)? {
        return Err(invalid("The recovery item changed mounts.").into());
    }
    match purge_record(&entries, id, Utc::now(), false) {
        Ok(Some(true)) => Ok(json!({"removed":true})),
        Ok(_) => Err(crate::CoreError::with_kind(
            io::ErrorKind::WouldBlock,
            format!(
                "AmpleFile could not look through everything in this item, so it will not erase it. Open its folder to handle it yourself: {}",
                state.join("recently-deleted/entries").join(id).display()
            ),
        )),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && optional(child_dir(&entries, id).map_err(Into::into))?.is_none() =>
        {
            Ok(json!({"removed":false}))
        }
        Err(error) => Err(error),
    }
}
/// Only recognized, complete entries with an expired deadline can be erased.
/// Unreadable, mounted, unknown or already held records remain available.
pub fn purge_expired_recently_deleted(
    state: &Path,
    now: SystemTime,
) -> crate::CoreResult<RetentionPurge> {
    let mut out = RetentionPurge::default();
    let Some(store) = optional(root_dir(state).and_then(|r| child_dir(&r, "recently-deleted")))?
    else {
        return Ok(out);
    };
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let now = DateTime::<Utc>::from(now);
    if let Some(entries) = optional(child_dir(&store, "entries"))? {
        if !crate::portable::same_mount(&store, &entries)? {
            return Err(invalid("The retention store changed mounts.").into());
        }
        for id in filenames(&entries)?.into_iter().filter(|v| valid_id(v)) {
            match purge_record(&entries, &id, now, true) {
                Ok(Some(true)) => out.purged.push(id),
                Ok(Some(false)) => out.held.push(id),
                Ok(None) => {}
                Err(e) => out.failed.push(json!({"id":id,"error":e.to_string()})),
            }
        }
    }
    let mut settings: Value = optional(json_at(&store, "settings.json", 1024 * 1024))?
        .unwrap_or_else(|| json!({"version":1,"retentionDays":30}));
    settings["lastPurgeAt"] = json!(now.to_rfc3339_opts(SecondsFormat::Millis, true));
    atomic_json(&store, "settings.json", &settings, true)?;
    Ok(out)
}
