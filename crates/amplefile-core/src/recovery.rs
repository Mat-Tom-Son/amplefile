use super::entries::{
    Stage, check_parent, clear_stage, discard_checkpoint, fingerprint, move_checked,
};
use super::*;
use rustix::fs::{Mode, RenameFlags};
use serde_json::{Value, json};
use std::ffi::CString;

const AGENT_SCOPE: &str = "amplefile-agent";
const RECOVERY_WALK_LIMIT: usize = 64 * 1024;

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
// A crash may land the atomic payload move before the completed manifest.
fn read_entry(dir: &OwnedFd, id: &str, repair: bool) -> io::Result<Value> {
    read_entry_payload(dir, entry_manifest(dir, id)?, repair)
}

fn read_entry_payload(dir: &OwnedFd, mut m: Value, repair: bool) -> io::Result<Value> {
    let payload = child_dir(dir, "payload")?;
    let name = value_text(&m["payload"], "name")?;
    fs::statat(&payload, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if !crate::portable::same_mount(dir, &payload)? {
        return Err(invalid("The recovery payload is on a different mount."));
    }
    let state = optional(child_dir(dir, "state"))?;
    if (state.is_some() && m["kind"] != "connected-folder")
        || (state.is_none() && m["stateDir"] == true)
    {
        return Err(invalid(
            "The carried Connected Folder state does not match its recovery record.",
        ));
    }
    let mut changed = false;
    if m["complete"] == false {
        let (bytes, partial) = tree_size(&payload, name);
        m["complete"] = json!(true);
        m["sizeBytes"] = json!(bytes);
        if partial {
            m["sizeApproximate"] = json!(true)
        }
        changed = true
    }
    if state.is_some() && m["stateDir"] != true {
        m["stateDir"] = json!(true);
        changed = true
    }
    if changed && repair {
        atomic_json(dir, "manifest.json", &m, true)?;
    }
    Ok(m)
}
fn view(manifest: &Value, registry: &Registry) -> Value {
    let mut data = manifest.clone();
    let row = data.as_object_mut().expect("The manifest reader validates the object before building its view");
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
    let registered = registry
        .folders()
        .iter()
        .any(|f| f.id == manifest["connectedFolderId"]);
    let ready = (deleted_chat_id(manifest).is_some()
        && (registered || agent_chat_entry(manifest))
        && manifest["held"].is_null())
        || (manifest["reason"] == "connected-folders.delete"
            && manifest["kind"] == "connected-folder"
            && manifest["complete"] == true
            && manifest["held"].is_null()
            && !registered)
        || manifest["reason"] == "files.delete"
            && manifest["held"].is_null()
            && registry
                .select(manifest["connectedFolderId"].as_str().unwrap_or(""))
                .is_ok()
            && relative(Path::new(manifest["originalPath"].as_str().unwrap_or(""))).is_ok();
    row.insert(
        "restorable".into(),
        json!(if ready { "in-place" } else { "blocked" }),
    );
    if !ready && row.get("note").is_none_or(Value::is_null) {
        row.insert(
            "note".into(),
            json!("The original scope must be available for this type of recovery."),
        );
    }
    data
}
pub fn list_recently_deleted(state: &Path) -> io::Result<RecentlyDeletedListing> {
    use crate::managed_recovery::{ACTIVE_HOLD, RECOVERY_HOLD, pending_entries};
    use std::collections::HashMap;

    let registry = Registry::load(state)?;
    let mut result = RecentlyDeletedListing {
        entries: vec![],
        damaged: vec![],
        retention_days: 30,
    };
    let Some(lease) = optional(root_dir(state))? else {
        return Ok(result);
    };
    let Some(store) = optional(child_dir(&lease, "recently-deleted"))? else {
        result.entries = pending_entries(&lease)?;
        return Ok(result);
    };
    fs::flock(&store, FlockOperation::LockExclusive)?;
    result.retention_days = retention(&store)?;
    let Some(entries) = optional(child_dir(&store, "entries"))? else {
        result.entries = pending_entries(&lease)?;
        return Ok(result);
    };
    let mut pending: HashMap<_, _> = pending_entries(&lease)?
        .into_iter()
        .filter_map(|entry| Some((entry["id"].as_str()?.to_owned(), entry)))
        .collect();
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
            if matches!(
                m["held"]["reason"].as_str(),
                Some(ACTIVE_HOLD | RECOVERY_HOLD)
            ) {
                return Ok(view(&m, &registry));
            }
            let m = read_entry_payload(&dir, m, true)?;
            Ok(view(&m, &registry))
        };
        match (read(), pending.remove(&id)) {
            (Ok(mut row), Some(transfer))
                if row["connectedFolderId"] == transfer["connectedFolderId"] =>
            {
                row["managedTransferRetry"] = transfer["managedTransferRetry"].clone();
                row["held"] = transfer["held"].clone();
                row["restorable"] = json!("blocked");
                if row["note"].is_null() {
                    row["note"] = transfer["note"].clone();
                }
                result.entries.push(row);
            }
            (Ok(row), _) => result.entries.push(row),
            (Err(_), Some(transfer)) => result.entries.push(transfer),
            (Err(error), None) => result
                .damaged
                .push(json!({"id":id,"error":error.to_string()})),
        }
    }
    result.entries.extend(pending.into_values());
    result
        .entries
        .sort_by(|a, b| b["deletedAt"].as_str().cmp(&a["deletedAt"].as_str()));
    Ok(result)
}

fn tree_size(dir: &OwnedFd, name: &str) -> (u64, bool) {
    struct Measure {
        bytes: u64,
        count: usize,
        partial: bool,
    }
    fn walk(measure: &mut Measure, dir: &OwnedFd, name: &std::ffi::CStr) -> io::Result<()> {
        if measure.count >= RECOVERY_WALK_LIMIT {
            measure.partial = true;
            return Ok(());
        }
        measure.count += 1;
        let s = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        match DiskType::from_raw_mode(s.st_mode) {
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
                    if measure.count >= RECOVERY_WALK_LIMIT && measure.partial {
                        break;
                    }
                }
            }
            _ => measure.bytes = measure.bytes.saturating_add(s.st_size.max(0) as u64),
        }
        Ok(())
    }
    let mut measure = Measure {
        bytes: 0,
        count: 0,
        partial: false,
    };
    if std::ffi::CString::new(name)
        .map_err(io::Error::from)
        .and_then(|name| walk(&mut measure, dir, &name))
        .is_err() {
        measure.partial = true
    }
    (measure.bytes, measure.partial)
}

struct DeleteSource<'a> {
    check_parent: &'a dyn Fn() -> io::Result<()>,
    chat_title: Option<&'a str>,
    parent: &'a OwnedFd,
    path: &'a Path,
    name: &'a str,
    kind: &'a str,
    original: fs::Stat,
}
impl DeleteSource<'_> {
    fn pin(&self) -> io::Result<()> {
        (self.check_parent)()?;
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

#[derive(Clone, Copy)]
struct RecoveryOwner<'a> {
    id: &'a str,
    name: &'a str,
    root: &'a Path,
}

impl<'a> From<&'a ConnectedFolder> for RecoveryOwner<'a> {
    fn from(folder: &'a ConnectedFolder) -> Self {
        Self {
            id: &folder.id,
            name: &folder.name,
            root: &folder.root,
        }
    }
}

fn keep_in_recently_deleted(
    state: &Path,
    owner: RecoveryOwner<'_>,
    src: &DeleteSource,
    receipt: &str,
    uncovered: &[Value],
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
    let mut manifest = json!({
        "version": 1,
        "id": id,
        "kind": src.kind,
        "reason": "files.delete",
        "connectedFolderId": owner.id,
        "connectedFolderName": owner.name,
        "originalPath": src.path,
        "sizeBytes": 0,
        "deletedAt": now.to_rfc3339_opts(SecondsFormat::Millis,true),
        "restoreBy": restore_by,
        "receiptId": receipt,
        "payload": {
            "kind": "tree",
            "name": src.name
        },
        "complete": false
    });
    if let Some(title) = src.chat_title {
        manifest["reason"] = json!(if owner.id == AGENT_SCOPE {
            "agent.chat.delete"
        } else {
            "chats.delete"
        });
        manifest["displayName"] = json!(title);
    } else {
        manifest["uncovered"] = json!(uncovered);
    }
    let name = CString::new(src.name).map_err(io::Error::other)?;
    let transfer = (|| {
        atomic_json(&dir, "manifest.json", &manifest, false)?;
        move_checked(
            src.parent,
            &name,
            &payload,
            &name,
            || src.pin(),
            src.check_parent,
        )
    })();
    let transfer = match transfer {
        Ok(result) => result,
        Err(error) => {
            // A landed payload and its manifest always stay together, including
            // when a filesystem fails a post-rename directory sync.
            if matches!(
                fs::statat(&payload, name.as_c_str(), AtFlags::SYMLINK_NOFOLLOW),
                Err(rustix::io::Errno::NOENT)
            ) {
                let _ = fs::unlinkat(&dir, "manifest.json", AtFlags::empty());
                let _ = fs::unlinkat(&dir, "payload", AtFlags::REMOVEDIR);
                let _ = fs::unlinkat(&entries, id.as_str(), AtFlags::REMOVEDIR);
            }
            return Err(error);
        }
    };
    fs::fsync(&payload)?;
    fs::fsync(src.parent)?;
    let (size, partial) = tree_size(&payload, src.name);
    manifest["sizeBytes"] = json!(size);
    if partial {
        manifest["sizeApproximate"] = json!(true);
    }
    manifest["complete"] = json!(true);
    atomic_json(&dir, "manifest.json", &manifest, true)?;
    let mut recovery = json!({"kind":"recently-deleted","entryId":id,"restoreBy":restore_by,"uncovered":uncovered});
    if !transfer.original_removed {
        recovery["sourceRemoval"] = json!(if transfer.partly_removed {
            "partial"
        } else {
            "kept"
        });
        recovery["note"] = json!(transfer.note);
        if let Some(r) = transfer.retained {
            recovery["retainedOriginal"] = json!(
                owner
                    .root
                    .join(src.path.parent().ok_or_else(|| invalid("Invalid Recently Deleted source parent."))?)
                    .join(r)
                    .join(src.name)
            );
        }
    }
    Ok(recovery)
}

fn chat_directory(scope: &Scope) -> io::Result<OwnedFd> {
    let metadata = crate::chats::pinned_metadata(&scope.path, &scope.id)?;
    child_dir(&metadata, "conversations")
}

fn agent_chat_directory(state: &Path, create: bool) -> io::Result<OwnedFd> {
    let open = if create { ensure_dir_at } else { child_dir };
    let management = open(&crate::portable::root_dir_no_link(state)?, "management")?;
    open(&open(&management, ".amplefile")?, "conversations")
}

fn verify_chat_directory(parent: &OwnedFd, live: OwnedFd) -> io::Result<()> {
    let a = fs::fstat(&live)?;
    let b = fs::fstat(parent)?;
    if (a.st_dev, a.st_ino) != (b.st_dev, b.st_ino) {
        return Err(invalid("The Chat directory changed."));
    }
    Ok(())
}

fn agent_chat_entry(m: &Value) -> bool {
    m["reason"] == "agent.chat.delete" && m["connectedFolderId"] == AGENT_SCOPE
}

fn deleted_chat_id(m: &Value) -> Option<&str> {
    let name = m["payload"]["name"].as_str()?;
    let chat = name.strip_suffix(".jsonl")?;
    let reason = if m["connectedFolderId"] == AGENT_SCOPE {
        "agent.chat.delete"
    } else {
        "chats.delete"
    };
    (m["reason"] == reason
        && m["kind"] == "file"
        && crate::valid_chat_id(chat)
        && m["originalPath"] == format!(".amplefile/conversations/{name}"))
    .then_some(chat)
}
pub fn delete_chat(
    state: &Path,
    folder: &ConnectedFolder,
    chat: &str,
    receipt: &str,
) -> io::Result<Value> {
    let scope = Scope::new(state, folder, true)?;
    delete_chat_at(state, folder.into(), chat, receipt, || {
        chat_directory(&scope)
    })
}

pub fn delete_agent_chat(state: &Path, chat: &str, receipt: &str) -> io::Result<Value> {
    let root = state.join("management");
    delete_chat_at(
        state,
        RecoveryOwner {
            id: AGENT_SCOPE,
            name: "AmpleFile Agent",
            root: &root,
        },
        chat,
        receipt,
        || agent_chat_directory(state, false),
    )
}

fn delete_chat_at(
    state: &Path,
    owner: RecoveryOwner<'_>,
    chat: &str,
    receipt: &str,
    open_parent: impl Fn() -> io::Result<OwnedFd>,
) -> io::Result<Value> {
    let parent = open_parent()?;
    let summary = crate::chats::chat_summary_at(&parent, chat)?;
    let name = format!("{chat}.jsonl");
    let path = Path::new(".amplefile/conversations").join(&name);
    let file = crate::portable::file_at(&parent, &name)?;
    fs::flock(&file, FlockOperation::LockExclusive)?;
    let original = fs::fstat(&file)?;
    if original.st_nlink != 1 {
        return Err(invalid("Expected a Chat transcript with one file link."));
    }
    let source = DeleteSource {
        check_parent: &|| verify_chat_directory(&parent, open_parent()?),
        chat_title: Some(&summary.title),
        parent: &parent,
        path: &path,
        name: &name,
        kind: "file",
        original,
    };
    let recovery = keep_in_recently_deleted(state, owner, &source, receipt, &[])?;
    Ok(json!({"conversationId":chat,"recentlyDeleted":recovery}))
}

pub fn delete_entry(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    receipt_id: &str,
) -> io::Result<DeletedEntry> {
    delete_pinned(state, folder, path, receipt_id, None)
}
pub(super) fn delete_pinned(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    receipt_id: &str,
    expected: Option<(u64, u64, i64, i64)>,
) -> io::Result<DeletedEntry> {
    let scope = Scope::new(state, folder, true)?;
    let text = relative(path)?;
    let (parent, name) = scope.parent(path)?;
    if scope.nested.iter().any(|nested| nested.starts_with(path)) {
        return Err(invalid("This item contains a Connected Folder."));
    }
    let history = scope.write_history()?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let stat = fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
    if expected.is_some_and(|p| {
        p != (
            crate::portable::device(&stat),
            stat.st_ino,
            stat.st_ctime,
            stat.st_ctime_nsec as i64,
        )
    }) {
        return Err(invalid("The item being replaced changed."));
    }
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
        chat_title: None,
        check_parent: &|| check_parent(&scope, &parent, path, &scope.id),
        parent: &parent,
        path,
        name: &name,
        kind,
        original: stat,
    };
    let leaf = CString::new(name.as_str()).map_err(io::Error::other)?;
    let tree_before = (disk_type == DiskType::Directory).then(|| fingerprint(&parent, &leaf));
    let mut capture = Capture::default();
    restore::capture_deletion(&scope, &history, text, &mut capture)?;
    capture.skipped.sort_by(|a, b| a.path.cmp(&b.path));
    let uncovered: Vec<_> = capture
        .skipped
        .iter()
        .map(|entry| json!({"path":entry.path,"reason":entry.reason}))
        .collect();
    let tree_pin = if uncovered.is_empty() {
        tree_before.transpose()?
    } else {
        None
    };
    let file_hash = capture
        .files
        .first()
        .filter(|record| record.path == text)
        .map(|record| record.hash_sha256.clone());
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
    let recovery = if !uncovered.is_empty() {
        match keep_in_recently_deleted(state, folder.into(), &src, receipt_id, &uncovered) {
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
        let mut stage = Stage::new(&parent).inspect_err(|_| {
            let _ = discard_checkpoint(&history, &id);
        })?;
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
            if let Some(expected) = &tree_pin {
                let staged = File::from(child_dir(&stage.dir, &name)?);
                if fingerprint(&stage.dir, &leaf)? != *expected
                    || !restore::deletion_metadata_is_plain(&scope, &staged, 0o755)?
                {
                    return Err(invalid("Content changed before deletion."));
                }
                return Ok(());
            }
            let mut original = file_at(&stage.dir, &name)?;
            let meta = original.metadata()?;
            let hash = file_hash
                .as_deref()
                .ok_or_else(|| invalid("History did not capture the selected file."))?;
            let mut archived = object(&history, hash)?;
            if meta.dev() != crate::portable::device(&stat)
                || meta.ino() != stat.st_ino
                || !restore::deletion_metadata_is_plain(&scope, &original, 0o644)?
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
        clear_stage(&stage.dir)?;
        stage.preserve = false;
        json!({"kind":"history"})
    };
    let deleted = recovery.get("sourceRemoval").is_none();
    if deleted {
        // The pre-delete checkpoint is durable before the effect, but it
        // only consumes a retention slot once the original has been removed.
        prune_history(&history, &id);
    }
    Ok(DeletedEntry {
        deleted,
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
        let record = cp.files.into_iter().next().ok_or_else(|| invalid("The checkpoint has no file to recover."))?;
        (record.path, record.hash_sha256)
    };
    restore_file_version(state, folder, Path::new(&path), &hash)
}

// A user can remove the original ancestors while an item is in Recently
// Deleted. Recreate each missing directory under its pinned ordinary parent.
// Failed restores remove only the empty directories this attempt installed.
#[derive(Default)]
struct RestoredParents(Vec<(OwnedFd, String, u64, u64)>);
impl Drop for RestoredParents {
    fn drop(&mut self) {
        for (parent, name, device, inode) in self.0.iter().rev() {
            if fs::statat(parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
                .is_ok_and(|s| crate::portable::device(&s) == *device && s.st_ino == *inode)
            {
                let _ = fs::unlinkat(parent, name.as_str(), AtFlags::REMOVEDIR);
            }
        }
    }
}
impl RestoredParents {
    fn open(
        &mut self,
        scope: &Scope,
        path: &Path,
        folder_id: &str,
    ) -> io::Result<(OwnedFd, String)> {
        relative(path)?;
        scope.contains(path)?;
        let mut parent = rustix::io::dup(&scope.root)?;
        let mut rel = PathBuf::new();
        for segment in path.parent().ok_or_else(|| invalid("Invalid recovery parent."))?.components() {
            let Component::Normal(part) = segment else {
                return Err(invalid("Invalid recovery parent."));
            };
            let name = part
                .to_str()
                .ok_or_else(|| invalid("Invalid recovery parent."))?;
            rel.push(part);
            parent = match child_dir(&parent, name) {
                Ok(child) => child,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    check_parent(scope, &parent, &rel, folder_id)?;
                    let stage = Stage::new(&parent)?;
                    fs::mkdirat(&stage.dir, "directory", Mode::from_raw_mode(0o777))?;
                    let held = child_dir(&stage.dir, "directory")?;
                    let stat = fs::fstat(&held)?;
                    let saved = rustix::io::dup(&parent)?;
                    check_parent(scope, &parent, &rel, folder_id)?;
                    match fs::renameat_with(
                        &stage.dir,
                        "directory",
                        &parent,
                        name,
                        RenameFlags::NOREPLACE,
                    ) {
                        Ok(()) => {
                            self.0.push((
                                saved,
                                name.to_owned(),
                                crate::portable::device(&stat),
                                stat.st_ino,
                            ));
                            fs::fsync(&parent)?;
                            held
                        }
                        Err(rustix::io::Errno::EXIST) => child_dir(&parent, name)?,
                        Err(e) => return Err(e.into()),
                    }
                }
                Err(e) => return Err(e),
            };
            scope.assert_own_dir(&parent)?;
        }
        Ok((
            parent,
            path.file_name().and_then(OsStr::to_str)
                .ok_or_else(|| invalid("Invalid recovery filename."))?.to_owned(),
        ))
    }
}

fn restore_chat_payload(
    entries: &OwnedFd,
    id: &str,
    initial: &Value,
    open_parent: impl Fn() -> io::Result<OwnedFd>,
) -> io::Result<bool> {
    let dir = child_dir(entries, id)?;
    if entry_manifest(&dir, id)? != *initial {
        return Err(invalid("The recovery record changed."));
    }
    let manifest = read_entry(&dir, id, true)?;
    if !manifest["held"].is_null() {
        return Err(invalid("The deleted Chat is held for recovery."));
    }
    let payload = child_dir(&dir, "payload")?;
    let leaf = value_text(&manifest["payload"], "name")?;
    let pinned = fs::statat(&payload, leaf, AtFlags::SYMLINK_NOFOLLOW)?;
    let parent = open_parent()?;
    let name = CString::new(leaf).map_err(io::Error::other)?;
    let verify = || {
        verify_chat_directory(&parent, open_parent()?)?;
        let item = fs::statat(&payload, leaf, AtFlags::SYMLINK_NOFOLLOW)?;
        if (item.st_dev, item.st_ino) != (pinned.st_dev, pinned.st_ino)
            || DiskType::from_raw_mode(item.st_mode) != DiskType::RegularFile
            || item.st_nlink != 1
        {
            return Err(invalid("The deleted Chat changed."));
        }
        Ok(())
    };
    verify()?;
    let transfer = move_checked(&payload, &name, &parent, &name, verify, || Ok(()))?;
    if transfer.original_removed {
        fs::fsync(&parent)?;
        fs::unlinkat(&dir, "payload", AtFlags::REMOVEDIR)?;
        fs::unlinkat(&dir, "manifest.json", AtFlags::empty())?;
        fs::unlinkat(entries, id, AtFlags::REMOVEDIR)?;
        fs::fsync(entries)?;
    }
    Ok(!transfer.original_removed)
}

pub fn restore_recently_deleted(state: &Path, id: &str) -> io::Result<RestoredEntry> {
    if !valid_id(id) {
        return Err(invalid("Invalid Recently Deleted entry id."));
    }
    let store = child_dir(&root_dir(state)?, "recently-deleted")?;
    let entries = child_dir(&store, "entries")?;
    let initial = entry_manifest(&child_dir(&entries, id)?, id)?;
    let restoring_chat = deleted_chat_id(&initial).is_some();
    if initial["reason"] != "files.delete" && !restoring_chat {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "This recovery record needs its original scope.",
        ));
    }
    let registry = Registry::load(state)?;
    if restoring_chat && agent_chat_entry(&initial) {
        fs::flock(&store, FlockOperation::LockExclusive)?;
        let retained =
            restore_chat_payload(&entries, id, &initial, || agent_chat_directory(state, true))?;
        return Ok(RestoredEntry {
            entry: view(&initial, &registry),
            restored: json!({
                "kind":"chat","conversationId":deleted_chat_id(&initial),"recoveryRetained":retained
            }),
        });
    }
    let folder = registry.select(value_text(&initial, "connectedFolderId")?)?;
    let scope = Scope::new(state, folder, true)?;
    let history = scope.write_history()?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    fs::flock(&store, FlockOperation::LockExclusive)?;
    if restoring_chat {
        let retained = restore_chat_payload(&entries, id, &initial, || chat_directory(&scope))?;
        return Ok(RestoredEntry {
            entry: view(&initial, &registry),
            restored: json!({
                "kind": "chat",
                "conversationId": deleted_chat_id(&initial),
                "connectedFolder": {
                    "id": folder.id,
                    "name": folder.name
                },
                "recoveryRetained": retained
            }),
        });
    }
    let dir = child_dir(&entries, id)?;
    let m = entry_manifest(&dir, id)?;
    if m != initial {
        return Err(invalid("The recovery record changed."));
    }
    // Validate and repair a landed record before recreating any ancestors.
    let m = read_entry(&dir, id, true)?;
    let path = Path::new(value_text(&m, "originalPath")?);
    let payload = child_dir(&dir, "payload")?;
    let leaf = value_text(&m["payload"], "name")?;
    let pinned = fs::statat(&payload, leaf, AtFlags::SYMLINK_NOFOLLOW)?;
    let record_id = fs::fstat(&dir)?;
    let mut recreated = RestoredParents::default();
    let (parent, name) = recreated.open(&scope, path, &folder.id)?;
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
    let final_path = path.parent().ok_or_else(|| invalid("Invalid recovery parent."))?.join(&chosen);
    scope.contains(&final_path)?;
    let cp = persist(
        &scope,
        &history,
        Capture::default(),
        Plan {
            kind: "targeted",
            reason: BEFORE_RECOVERY,
            label: Some("Before restoring from Recently Deleted"),
            roots: vec![],
            delete: vec![path_text(&final_path)?.into()],
            moves: vec![],
        },
    )?;
    let id_cp = cp.checkpoint.checkpoint_id;
    let leaf = CString::new(leaf).map_err(io::Error::other)?;
    let target = CString::new(chosen.as_str()).map_err(io::Error::other)?;
    let verify = || {
        check_parent(&scope, &parent, &final_path, &folder.id)?;
        let live = child_dir(&entries, id)?;
        let now = fs::fstat(&live)?;
        if record_id.st_dev != now.st_dev
            || record_id.st_ino != now.st_ino
            || entry_manifest(&live, id)? != m
        {
            return Err(invalid("The recovery record changed."));
        }
        let live_payload = child_dir(&live, "payload")?;
        let current = fs::fstat(&live_payload)?;
        let original = fs::fstat(&payload)?;
        if (current.st_dev, current.st_ino) != (original.st_dev, original.st_ino) {
            return Err(invalid("The recovery directory changed."));
        }
        Ok(())
    };
    let transfer = move_checked(
        &payload,
        &leaf,
        &parent,
        &target,
        || {
            verify()?;
            let now = fs::statat(&payload, leaf.as_c_str(), AtFlags::SYMLINK_NOFOLLOW)?;
            if now.st_dev != pinned.st_dev || now.st_ino != pinned.st_ino {
                return Err(invalid("The recovery payload changed."));
            }
            Ok(())
        },
        verify,
    );
    let transfer = match transfer {
        Ok(t) => t,
        Err(e) => {
            discard_checkpoint(&history, &id_cp)?;
            return Err(e);
        }
    };
    if !transfer.original_removed {
        return Ok(RestoredEntry {
            entry: view(&m, &registry),
            restored: json!({
                "kind": m["kind"],
                "connectedFolder": {
                    "id": folder.id,
                    "name": folder.name
                },
                "path": final_path,
                "safetyCheckpointId": id_cp,
                "recoveryRetained": true,
                "partlyRemoved": transfer.partly_removed,
                "note": transfer.note
            }),
        });
    }
    fs::fsync(&parent)?;
    fs::fsync(&payload)?;
    fs::unlinkat(&dir, "payload", AtFlags::REMOVEDIR)?;
    fs::unlinkat(&dir, "manifest.json", AtFlags::empty())?;
    fs::unlinkat(&entries, id, AtFlags::REMOVEDIR)?;
    fs::fsync(&entries)?;
    Ok(RestoredEntry {
        entry: view(&m, &registry),
        restored: json!({
            "kind": m["kind"],
            "connectedFolder": {
                "id": folder.id,
                "name": folder.name
            },
            "path": final_path,
            "renamed": chosen!=name,
            "safetyCheckpointId": id_cp
        }),
    })
}

/// Changing retention updates existing deadlines from the original deletion date.
pub fn set_recently_deleted_retention(state: &Path, days: u64) -> io::Result<()> {
    if !(1..=365).contains(&days) {
        return Err(invalid("Choose between 1 and 365 days."));
    }
    let root = root_dir(state)?;
    let store = ensure_dir_at(&root, "recently-deleted")?;
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let mut settings: Value = optional(json_at(&store, "settings.json", 1024 * 1024))?
        .unwrap_or_else(|| json!({"version":1,"retentionDays":30,"lastPurgeAt":null}));
    if settings["version"] != 1 {
        return Err(invalid("Invalid retention settings."));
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
) -> io::Result<Option<bool>> {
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
        return Err(invalid("Invalid recovery deadline."));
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
        return Err(invalid("This entry contains unrecognized records."));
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
        return Err(invalid(
            "The recovery entry changed during retention cleanup.",
        ));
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
pub fn delete_recently_deleted(state: &Path, id: &str) -> io::Result<Value> {
    if !valid_id(id) {
        return Err(io::Error::new(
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
        return Err(invalid("The recovery item changed mounts."));
    }
    match purge_record(&entries, id, Utc::now(), false) {
        Ok(Some(true)) => Ok(json!({"removed":true})),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            format!(
                "AmpleFile could not look through everything in this item, so it will not erase it. Open its folder to handle it yourself: {}",
                state.join("recently-deleted/entries").join(id).display()
            ),
        )),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && optional(child_dir(&entries, id))?.is_none() =>
        {
            Ok(json!({"removed":false}))
        }
        Err(error) => Err(error),
    }
}
/// Only recognized, complete entries with an expired deadline can be erased.
/// Unreadable, mounted, unknown or already held records remain available.
pub fn purge_expired_recently_deleted(state: &Path, now: SystemTime) -> io::Result<RetentionPurge> {
    let mut out = RetentionPurge::default();
    let Some(store) = optional(root_dir(state).and_then(|r| child_dir(&r, "recently-deleted")))?
    else {
        return Ok(out);
    };
    fs::flock(&store, FlockOperation::LockExclusive)?;
    let now = DateTime::<Utc>::from(now);
    if let Some(entries) = optional(child_dir(&store, "entries"))? {
        if !crate::portable::same_mount(&store, &entries)? {
            return Err(invalid("The retention store changed mounts."));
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

/// Journal the inverse before an interactive Put Back into a Connected Folder.
/// A newly restored ancestor (when present) owns the inverse for its whole tree.
pub fn with_put_back_checkpoint<T>(
    state: &Path,
    folder: &ConnectedFolder,
    first_written: &Path,
    destination: &Path,
    effect: impl FnOnce() -> io::Result<T>,
) -> io::Result<(T, String)> {
    let scope = Scope::new(state, folder, true)?;
    let history = scope.write_history()?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let first = first_written
        .strip_prefix(&scope.path)
        .map_err(io::Error::other)?;
    let final_path = destination
        .strip_prefix(&scope.path)
        .map_err(io::Error::other)?;
    relative(first)?;
    relative(final_path)?;
    scope.contains(first)?;
    scope.contains(final_path)?;
    if !final_path.starts_with(first) {
        return Err(invalid("The recovery target changed."));
    }
    let (parent, name) = scope.parent(first)?;
    check_parent(&scope, &parent, first, &folder.id)?;
    if !matches!(
        fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW),
        Err(rustix::io::Errno::NOENT)
    ) {
        return Err(invalid("The recovery target is occupied."));
    }
    let label = format!(
        "Before putting back {}",
        destination.file_name().ok_or_else(|| invalid("Invalid recovery filename."))?.to_string_lossy()
    );
    let cp = persist(
        &scope,
        &history,
        Capture::default(),
        Plan {
            kind: "targeted",
            reason: "pre_put_back",
            label: Some(&label),
            roots: vec![],
            delete: vec![path_text(first)?.into()],
            moves: vec![],
        },
    )?
    .checkpoint
    .checkpoint_id;
    match effect() {
        Ok(placed) => Ok((placed, cp)),
        Err(err) => {
            // A filesystem can fail its post-rename sync with the item already
            // restored. Preserve the inverse when any placement may have landed.
            if matches!(
                fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW),
                Err(rustix::io::Errno::NOENT)
            ) {
                discard_checkpoint(&history, &cp)?;
            }
            Err(err)
        }
    }
}
#[derive(Debug)]
pub struct RecoveryMove {
    pub original_removed: bool,
    pub partly_removed: bool,
    pub note: Option<String>,
}
pub fn move_recovery_payload(
    src: &OwnedFd,
    name: &std::ffi::CStr,
    dst: &OwnedFd,
    target: &std::ffi::CStr,
    check: &dyn Fn() -> io::Result<()>,
    locations: &dyn Fn() -> io::Result<()>,
) -> io::Result<RecoveryMove> {
    let moved = move_checked(src, name, dst, target, check, locations)?;
    Ok(RecoveryMove {
        original_removed: moved.original_removed,
        partly_removed: moved.partly_removed,
        note: moved.note,
    })
}

/// Recreate missing ordinary directories for a reviewed move back. A staged
/// empty directory is published with no replacement, so its identity is known
/// before it becomes visible. Dropping the guard removes only owned empty dirs.
pub struct MoveParents {
    rollback: RestoredParents,
    pub created: Vec<(PathBuf, (u64, u64))>,
}
impl MoveParents {
    pub fn keep(&mut self) {
        self.rollback.0.clear();
    }
}
pub fn recreate_move_parents(
    anchor: &Path,
    pin: (u64, u64),
    target_parent: &Path,
    check: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<MoveParents> {
    let rel = target_parent
        .strip_prefix(anchor)
        .map_err(io::Error::other)?;
    if rel.components().count() > 16 || rel.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(invalid("The original folder has too many missing parents."));
    }
    let mut guard = MoveParents {
        rollback: RestoredParents::default(),
        created: vec![],
    };
    let mut name = anchor.to_owned();
    let mut parent = crate::portable::root_dir_no_link(anchor)?;
    let identity = |fd: &OwnedFd| -> io::Result<(u64, u64)> {
        let st = fs::fstat(fd)?;
        Ok((crate::portable::device(&st), st.st_ino))
    };
    if identity(&parent)? != pin {
        return Err(invalid("The original folder changed."));
    }
    for part in rel.iter() {
        let verify = || -> io::Result<()> {
            if name.canonicalize()? != name
                || identity(&crate::portable::root_dir_no_link(&name)?)? != identity(&parent)?
            {
                return Err(invalid("The original folder changed."));
            }
            check(&name.join(part))
        };
        verify()?;
        let part = part
            .to_str()
            .ok_or_else(|| invalid("The original folder name cannot be restored."))?;
        let stage = Stage::new(&parent)?;
        fs::mkdirat(&stage.dir, "directory", Mode::from_raw_mode(0o777))?;
        let next = child_dir(&stage.dir, "directory")?;
        let id = identity(&next)?;
        verify()?;
        let held = rustix::io::dup(&parent)?;
        fs::renameat_with(
            &stage.dir,
            "directory",
            &parent,
            part,
            RenameFlags::NOREPLACE,
        )?;
        guard.rollback.0.push((held, part.into(), id.0, id.1));
        fs::fsync(&parent)?;
        parent = next;
        name.push(part);
        guard.created.push((name.clone(), id));
    }
    Ok(guard)
}

#[cfg(test)]
mod agent_recovery_tests {
    use super::*;
    use crate::{ChatMessage, append_agent_chat_message, read_chat};

    #[test]
    fn agent_chat_delete_restores_to_machine_local_storage_without_touching_worker_chats()
    -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let state_root = scratch.path().join("state");
        std::fs::create_dir(&state_root)?;
        let state = state_root.as_path();
        let chat = "conversation-agenda";
        let message = ChatMessage::turn("user-1".into(), "user", "Keep these notes".into(), 1);
        append_agent_chat_message(state, chat, &message)?;
        let after_delete = delete_agent_chat(state, chat, "receipt-1")?;
        let id = after_delete["recentlyDeleted"]["entryId"]
            .as_str()
            .ok_or_else(|| invalid("Missing recovery receipt"))?;
        let listed = list_recently_deleted(state)?;
        assert_eq!(listed.entries[0]["reason"], "agent.chat.delete");
        assert_eq!(listed.entries[0]["connectedFolderId"], AGENT_SCOPE);
        assert_eq!(listed.entries[0]["restorable"], "in-place");
        assert_eq!(
            read_chat(&state.join("management"), chat)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        let worker = scratch.path().join("Worker");
        std::fs::create_dir(&worker)?;
        let worker = Registry::connect(state, &worker)?;
        let other = ChatMessage::turn("other-1".into(), "user", "Worker copy".into(), 2);
        crate::append_chat_message_pinned(&worker.root, &worker.id, chat, &other)?;
        let result = restore_recently_deleted(state, id)?;
        assert_eq!(result.restored["conversationId"], chat);
        assert_eq!(
            read_chat(&state.join("management"), chat)?[0].content,
            "Keep these notes"
        );
        assert_eq!(read_chat(&worker.root, chat)?[0].content, "Worker copy");
        assert!(list_recently_deleted(state)?.entries.is_empty());
        Ok(())
    }

    #[test]
    fn released_agent_chat_recovery_preserves_an_existing_chat_and_restores_after_conflict_clears()
    -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let state = scratch.path();
        let id = "trash-20261201130501-1234abcd";
        let chat = "conversation-release";
        let entry = state.join("recently-deleted/entries").join(id);
        let leaf = format!("{chat}.jsonl");
        std::fs::create_dir_all(entry.join("payload"))?;
        let released = ChatMessage::turn("released-1".into(), "user", "Released Chat".into(), 1);
        let mut bytes = serde_json::to_vec(&released)?;
        bytes.push(b'\n');
        std::fs::write(entry.join("payload").join(&leaf), &bytes)?;
        std::fs::write(
            entry.join("manifest.json"),
            serde_json::to_vec(&json!({
                "version": 1, "id": id, "kind": "file", "reason": "agent.chat.delete",
                "connectedFolderId": "amplefile-agent", "connectedFolderName": "AmpleFile Agent",
                "originalPath": format!(".amplefile/conversations/{leaf}"), "displayName": "Released Chat",
                "deletedAt": "2026-12-01T13:05:01Z", "restoreBy": "2026-12-31T13:05:01Z",
                "sizeBytes": bytes.len(), "payload": { "kind": "tree", "name": leaf }, "complete": true
            }))?,
        )?;
        let current = ChatMessage::turn("current-1".into(), "user", "Current Chat".into(), 2);
        append_agent_chat_message(state, chat, &current)?;
        assert!(restore_recently_deleted(state, id).is_err());
        assert_eq!(
            read_chat(&state.join("management"), chat)?[0].content,
            "Current Chat"
        );
        std::fs::remove_dir_all(state.join("management"))?;
        restore_recently_deleted(state, id)?;
        assert_eq!(
            read_chat(&state.join("management"), chat)?[0].content,
            "Released Chat"
        );
        assert!(list_recently_deleted(state)?.entries.is_empty());
        Ok(())
    }
}
