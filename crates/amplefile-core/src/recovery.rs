use super::entries::{Stage, check_parent, discard_checkpoint};
use super::*;
use rustix::fs::{Mode, RenameFlags};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use xattr::FileExt;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedEntry {
    pub deleted: bool,
    pub path: String,
    pub kind: String,
    pub safety_checkpoint_id: String,
    pub recovery: Value,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoredEntry {
    pub entry: Value,
    pub restored: Value,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentlyDeletedListing {
    pub entries: Vec<Value>,
    pub damaged: Vec<Value>,
    pub retention_days: u64,
}

fn valid_id(id: &str) -> bool {
    let mut parts = id.split('-');
    parts.next() == Some("trash")
        && parts
            .next()
            .is_some_and(|s| s.len() == 14 && s.bytes().all(|b| b.is_ascii_digit()))
        && parts
            .next()
            .is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        && parts.next().is_none()
}
fn value_text<'a>(v: &'a Value, key: &str) -> io::Result<&'a str> {
    v[key]
        .as_str()
        .ok_or_else(|| invalid("Damaged Recently Deleted record."))
}
fn retention(store: &OwnedFd) -> io::Result<u64> {
    let Some(settings): Option<Value> = optional(json_at(store, "settings.json", 1024 * 1024))?
    else {
        return Ok(30);
    };
    settings["retentionDays"]
        .as_u64()
        .filter(|days| (1..=365).contains(days))
        .ok_or_else(|| invalid("Invalid Recently Deleted retention."))
}
fn entry_manifest(dir: &OwnedFd, id: &str) -> io::Result<Value> {
    if !valid_id(id) {
        return Err(invalid("Invalid Recently Deleted entry id."));
    }
    let manifest: Value = json_at(dir, "manifest.json", 1024 * 1024)?;
    let payload = value_text(&manifest["payload"], "name")?;
    if manifest["version"] != 1
        || manifest["id"] != id
        || manifest["payload"]["kind"] != "tree"
        || payload.is_empty()
        || payload.contains('/')
        || matches!(payload, "." | "..")
        || !matches!(
            manifest["kind"].as_str(),
            Some("file" | "folder" | "connected-folder")
        )
        || manifest["sizeBytes"].as_u64().is_none()
        || manifest["complete"].as_bool().is_none()
    {
        return Err(invalid("Damaged Recently Deleted record."));
    }
    for key in [
        "connectedFolderId",
        "reason",
        "originalPath",
        "deletedAt",
        "restoreBy",
    ] {
        value_text(&manifest, key)?;
    }
    Ok(manifest)
}
fn view(manifest: &Value, registry: &Registry) -> Value {
    let mut data = manifest.clone();
    let row = data.as_object_mut().unwrap();
    for key in ["version", "payload", "complete", "stateDir", "displayName"] {
        row.remove(key);
    }
    row.insert(
        "name".into(),
        manifest
            .get("displayName")
            .cloned()
            .unwrap_or_else(|| manifest["payload"]["name"].clone()),
    );
    let ready = manifest["reason"] == "files.delete"
        && registry
            .select(manifest["connectedFolderId"].as_str().unwrap_or(""))
            .is_ok()
        && relative(Path::new(manifest["originalPath"].as_str().unwrap_or(""))).is_ok();
    row.insert(
        "restorable".into(),
        json!(if ready { "in-place" } else { "blocked" }),
    );
    if !ready {
        row.insert(
            "note".into(),
            json!("The original scope must be available for this type of recovery."),
        );
    }
    data
}
pub fn list_recently_deleted(state: &Path) -> io::Result<RecentlyDeletedListing> {
    let registry = Registry::load(state)?;
    let mut result = RecentlyDeletedListing {
        entries: vec![],
        damaged: vec![],
        retention_days: 30,
    };
    let Some(store) =
        optional(root_dir(state).and_then(|dir| child_dir(&dir, "recently-deleted")))?
    else {
        return Ok(result);
    };
    fs::flock(&store, FlockOperation::LockShared)?;
    result.retention_days = retention(&store)?;
    let Some(entries) = optional(child_dir(&store, "entries"))? else {
        return Ok(result);
    };
    for id in filenames(&entries)? {
        if matches!(id.as_str(), "." | "..") {
            continue;
        }
        let read = || -> io::Result<Value> {
            if !valid_id(&id) {
                return Err(invalid("Unrecognized entry name."));
            }
            let dir = child_dir(&entries, &id)?;
            let m = entry_manifest(&dir, &id)?;
            let payload = child_dir(&dir, "payload")?;
            fs::statat(
                &payload,
                value_text(&m["payload"], "name")?,
                AtFlags::SYMLINK_NOFOLLOW,
            )?;
            Ok(view(&m, &registry))
        };
        match read() {
            Ok(row) => result.entries.push(row),
            Err(error) => result
                .damaged
                .push(json!({"id":id,"error":error.to_string()})),
        }
    }
    result
        .entries
        .sort_by(|a, b| b["deletedAt"].as_str().cmp(&a["deletedAt"].as_str()));
    Ok(result)
}

fn tree_size(dir: &OwnedFd, name: &str) -> (u64, bool) {
    struct Measure {
        bytes: u64,
        count: u64,
        started: Instant,
        partial: bool,
    }
    fn walk(measure: &mut Measure, dir: &OwnedFd, name: &std::ffi::CStr) -> io::Result<()> {
        if measure.count >= 100_000 || measure.started.elapsed() >= Duration::from_secs(1) {
            measure.partial = true;
            return Ok(());
        }
        measure.count += 1;
        let s = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        match DiskType::from_raw_mode(s.st_mode) {
            DiskType::RegularFile => {
                measure.bytes = measure.bytes.saturating_add(s.st_size.max(0) as u64)
            }
            DiskType::Directory => {
                let child = fs::openat(
                    dir,
                    name,
                    fs::OFlags::DIRECTORY
                        | fs::OFlags::RDONLY
                        | fs::OFlags::CLOEXEC
                        | fs::OFlags::NOFOLLOW,
                    Mode::empty(),
                )?;
                for item in fs::Dir::read_from(&child)? {
                    let item = item?;
                    let name = item.file_name();
                    if matches!(name.to_bytes(), b"." | b"..") {
                        continue;
                    }
                    if walk(measure, &child, name).is_err() {
                        measure.partial = true;
                    }
                    if measure.count >= 100_000
                        || measure.started.elapsed() >= Duration::from_secs(1)
                    {
                        measure.partial = true;
                        break;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut measure = Measure {
        bytes: 0,
        count: 0,
        started: Instant::now(),
        partial: false,
    };
    if walk(&mut measure, dir, &std::ffi::CString::new(name).unwrap()).is_err() {
        measure.partial = true
    }
    (measure.bytes, measure.partial)
}

struct DeleteSource<'a> {
    scope: &'a Scope,
    parent: &'a OwnedFd,
    path: &'a Path,
    name: &'a str,
    kind: &'a str,
    original: fs::Stat,
}
impl DeleteSource<'_> {
    fn pin(&self) -> io::Result<()> {
        check_parent(self.scope, self.parent, self.path, &self.scope.id)?;
        let now = fs::statat(self.parent, self.name, AtFlags::SYMLINK_NOFOLLOW)?;
        if now.st_dev != self.original.st_dev
            || now.st_ino != self.original.st_ino
            || now.st_ctime != self.original.st_ctime
            || now.st_ctime_nsec != self.original.st_ctime_nsec
        {
            return Err(invalid("The selected item changed before deletion."));
        }
        Ok(())
    }
}

fn keep_in_recently_deleted(
    state: &Path,
    folder: &ConnectedFolder,
    src: &DeleteSource,
    receipt: &str,
    reason: &str,
) -> io::Result<Value> {
    let store = ensure_dir_at(&root_dir(state)?, "recently-deleted")?;
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let entries = ensure_dir_at(&store, "entries")?;
    let days = retention(&store)?;
    let now = DateTime::<Utc>::from(SystemTime::now());
    let id = format!(
        "trash-{}-{}",
        now.format("%Y%m%d%H%M%S"),
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    fs::mkdirat(&entries, id.as_str(), Mode::from_raw_mode(0o700))?;
    fs::fsync(&entries)?;
    let dir = child_dir(&entries, &id)?;
    let payload = ensure_dir_at(&dir, "payload")?;
    let restore_by =
        (now + chrono::Duration::days(days as i64)).to_rfc3339_opts(SecondsFormat::Millis, true);
    let uncovered = json!([{"path":src.path,"reason":reason}]);
    let mut manifest = json!({"version":1,"id":id,"kind":src.kind,"reason":"files.delete","connectedFolderId":folder.id,"connectedFolderName":folder.name,"originalPath":src.path,"sizeBytes":0,"deletedAt":now.to_rfc3339_opts(SecondsFormat::Millis,true),"restoreBy":restore_by,"receiptId":receipt,"payload":{"kind":"tree","name":src.name},"complete":false,"uncovered":uncovered});
    let move_item = || -> io::Result<()> {
        atomic_json(&dir, "manifest.json", &manifest, false)?;
        src.pin()?;
        // Never fall back from an atomic move to erasing a cross-volume source.
        fs::renameat_with(
            src.parent,
            src.name,
            &payload,
            src.name,
            RenameFlags::NOREPLACE,
        )?;
        Ok(())
    };
    if let Err(e) = move_item() {
        let _ = fs::unlinkat(&dir, "manifest.json", AtFlags::empty());
        let _ = fs::unlinkat(&dir, "payload", AtFlags::REMOVEDIR);
        let _ = fs::unlinkat(&entries, id.as_str(), AtFlags::REMOVEDIR);
        return Err(e);
    }
    fs::fsync(&payload)?;
    fs::fsync(src.parent)?;
    let (size, partial) = tree_size(&payload, src.name);
    manifest["sizeBytes"] = json!(size);
    if partial {
        manifest["sizeApproximate"] = json!(true);
    }
    manifest["complete"] = json!(true);
    atomic_json(&dir, "manifest.json", &manifest, true)?;
    Ok(json!({"kind":"recently-deleted","entryId":id,"restoreBy":restore_by,"uncovered":uncovered}))
}

pub fn delete_entry(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    receipt_id: &str,
) -> io::Result<DeletedEntry> {
    let scope = Scope::new(state, folder, true)?;
    let text = relative(path)?;
    let (parent, name) = scope.parent(path)?;
    if scope.nested.iter().any(|nested| nested.starts_with(path)) {
        return Err(invalid("This item contains a Connected Folder."));
    }
    let history = scope.history(true)?.unwrap();
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let stat = fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
    let disk_type = DiskType::from_raw_mode(stat.st_mode);
    let kind = match disk_type {
        DiskType::Directory => {
            scope.assert_own_dir(&child_dir(&parent, &name)?)?;
            "folder"
        }
        DiskType::RegularFile | DiskType::Symlink => "file",
        _ => return Err(invalid("Choose a regular file, folder or symbolic link.")),
    };
    let src = DeleteSource {
        scope: &scope,
        parent: &parent,
        path,
        name: &name,
        kind,
        original: stat,
    };
    let mut reason = match disk_type {
        DiskType::Symlink => Some("symbolic_link"),
        DiskType::Directory => Some("excluded"),
        _ if stat.st_size as u64 > limit() => Some("too_large"),
        _ => None,
    };
    if path
        .components()
        .any(|c| c.as_os_str().to_str().is_some_and(excluded))
    {
        reason = Some("excluded")
    }
    #[cfg(target_os = "macos")]
    if stat.st_flags & 0x40000000 != 0 {
        reason = Some("not_downloaded");
    }
    // Keep a whole inode when a content snapshot cannot reproduce its links,
    // extended attributes, or executable/owner-only mode.
    if reason.is_none() {
        match file_at(&parent, &name) {
            Ok(file) => {
                if file.metadata()?.nlink() != 1
                    || file.metadata()?.mode() & 0o777 != 0o644
                    || file
                        .list_xattr()
                        .map_or(true, |mut attrs| attrs.any(|k| k != "security.selinux"))
                {
                    reason = Some("excluded");
                }
            }
            Err(_) => reason = Some("unreadable"),
        }
    }
    let mut capture = Capture::default();
    let mut hash = None;
    if reason.is_none() {
        match capture_file(&history, &parent, &name, text) {
            Ok((item, _)) => {
                hash = Some(item.hash_sha256.clone());
                capture.files.push(item);
            }
            Err(_) => reason = Some("unreadable"),
        }
    }
    if let Some(reason) = reason {
        capture.skip(text, stat.st_size.max(0) as u64, reason);
    }
    let saved = persist(
        &scope,
        &history,
        capture,
        Plan {
            kind: "targeted",
            reason: "pre_delete",
            label: Some(&format!("Before deleting {text}")),
            roots: vec![text.into()],
            delete: vec![],
            moves: vec![],
        },
    )?;
    let id = saved.checkpoint.checkpoint_id;
    let recovery = if let Some(reason) = reason {
        match keep_in_recently_deleted(state, folder, &src, receipt_id, reason) {
            Ok(r) => r,
            Err(e) => {
                if fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
                    .is_ok_and(|s| s.st_dev == stat.st_dev && s.st_ino == stat.st_ino)
                {
                    discard_checkpoint(&history, &id)?;
                }
                return Err(e);
            }
        }
    } else {
        let mut stage = Stage::new(&parent)?;
        src.pin().inspect_err(|_| {
            let _ = discard_checkpoint(&history, &id);
        })?;
        fs::renameat_with(
            &parent,
            name.as_str(),
            &stage.dir,
            name.as_str(),
            RenameFlags::NOREPLACE,
        )
        .inspect_err(|_| {
            let _ = discard_checkpoint(&history, &id);
        })?;
        // A changed original is never erased. On a recovery collision the
        // retained staging directory is left intact for human recovery.
        stage.preserve = true;
        let verify = || -> io::Result<()> {
            let mut original = file_at(&stage.dir, &name)?;
            let meta = original.metadata()?;
            let hash = hash.as_deref().unwrap();
            let mut archived = object(&history, hash)?;
            if meta.dev() != crate::portable::device(&stat)
                || meta.ino() != stat.st_ino
                || sha(&mut original)? != hash
                || sha(&mut archived)? != hash
            {
                return Err(invalid("Content changed before deletion."));
            }
            Ok(())
        };
        if let Err(error) = verify() {
            fs::renameat_with(
                &stage.dir,
                name.as_str(),
                &parent,
                name.as_str(),
                RenameFlags::NOREPLACE,
            )?;
            stage.preserve = false;
            discard_checkpoint(&history, &id)?;
            return Err(error);
        }
        fs::fsync(&parent)?;
        fs::unlinkat(&stage.dir, name.as_str(), AtFlags::empty())?;
        stage.preserve = false;
        json!({"kind":"history"})
    };
    Ok(DeletedEntry {
        deleted: true,
        path: text.into(),
        kind: kind.into(),
        safety_checkpoint_id: id,
        recovery,
    })
}

pub fn restore_deleted_file_checkpoint(
    state: &Path,
    folder: &ConnectedFolder,
    id: &str,
) -> io::Result<RestoredFile> {
    let (path, hash) = {
        let scope = Scope::new(state, folder, false)?;
        let history = scope
            .history(false)?
            .ok_or_else(|| invalid("No History."))?;
        let cp = checkpoints(&history)?
            .into_iter()
            .find(|cp| cp.summary.checkpoint_id == id)
            .ok_or_else(|| invalid("Checkpoint not found."))?;
        if cp.summary.reason != "pre_delete"
            || cp.summary.scope != "targeted"
            || cp.files.len() != 1
            || !cp.skipped_files.is_empty()
            || !cp.delete_on_restore.is_empty()
            || !cp.moves_on_restore.is_empty()
            || !cp.directories.is_empty()
            || cp.capture_roots != [cp.files[0].path.as_str()]
        {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "This checkpoint needs a different recovery operation.",
            ));
        }
        let record = cp.files.into_iter().next().unwrap();
        (record.path, record.hash_sha256)
    };
    restore_file_version(state, folder, Path::new(&path), &hash)
}

pub fn restore_recently_deleted(state: &Path, id: &str) -> io::Result<RestoredEntry> {
    if !valid_id(id) {
        return Err(invalid("Invalid Recently Deleted entry id."));
    }
    let store = child_dir(&root_dir(state)?, "recently-deleted")?;
    let entries = child_dir(&store, "entries")?;
    let initial = entry_manifest(&child_dir(&entries, id)?, id)?;
    if initial["reason"] != "files.delete" {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "This recovery record needs its original scope.",
        ));
    }
    let registry = Registry::load(state)?;
    let folder = registry.select(value_text(&initial, "connectedFolderId")?)?;
    let scope = Scope::new(state, folder, true)?;
    let history = scope.history(true)?.unwrap();
    fs::flock(&history, FlockOperation::LockExclusive)?;
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let dir = child_dir(&entries, id)?;
    let m = entry_manifest(&dir, id)?;
    if m != initial {
        return Err(invalid("The recovery record changed."));
    }
    let path = Path::new(value_text(&m, "originalPath")?);
    let (parent, name) = scope.parent(path)?;
    let payload = child_dir(&dir, "payload")?;
    let leaf = value_text(&m["payload"], "name")?;
    let mut chosen = name.clone();
    let mut n = 2;
    while fs::statat(&parent, chosen.as_str(), AtFlags::SYMLINK_NOFOLLOW).is_ok() {
        if n > 10000 {
            return Err(invalid("Too many recovered copies."));
        }
        let stem = Path::new(&name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&name);
        chosen = if m["kind"] == "folder" {
            format!("{name}-{n}")
        } else {
            format!("{stem} ({n}){}", &name[stem.len()..])
        };
        n += 1;
    }
    let final_path = path.parent().unwrap().join(&chosen);
    scope.contains(&final_path)?;
    let cp = persist(
        &scope,
        &history,
        Capture::default(),
        Plan {
            kind: "targeted",
            reason: "pre_add",
            label: Some("Before restoring from Recently Deleted"),
            roots: vec![],
            delete: vec![path_text(&final_path)?.into()],
            moves: vec![],
        },
    )?;
    let id_cp = cp.checkpoint.checkpoint_id;
    let apply = || -> io::Result<()> {
        check_parent(&scope, &parent, &final_path, &folder.id)?;
        fs::renameat_with(
            &payload,
            leaf,
            &parent,
            chosen.as_str(),
            RenameFlags::NOREPLACE,
        )?;
        Ok(())
    };
    if let Err(error) = apply() {
        discard_checkpoint(&history, &id_cp)?;
        return Err(error);
    }
    fs::fsync(&parent)?;
    fs::fsync(&payload)?;
    fs::unlinkat(&dir, "payload", AtFlags::REMOVEDIR)?;
    fs::unlinkat(&dir, "manifest.json", AtFlags::empty())?;
    fs::unlinkat(&entries, id, AtFlags::REMOVEDIR)?;
    fs::fsync(&entries)?;
    Ok(RestoredEntry {
        entry: view(&m, &registry),
        restored: json!({"kind":m["kind"],"connectedFolder":{"id":folder.id,"name":folder.name},"path":final_path,"renamed":chosen!=name,"safetyCheckpointId":id_cp}),
    })
}
