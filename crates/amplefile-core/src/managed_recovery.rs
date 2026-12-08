//! Reversible removal of a managed Connected Folder. The transfer is recorded
//! before either directory moves. On another volume it also pins the verified
//! copy before publishing it and claiming the original for release.
use crate::{
    ConnectedFolder, FolderLocation,
    checkpoint::{
        Stage, VerifiedPair, clear_stage, discard_duplicate_with_verification, fingerprint,
        prepare_verified_copy,
    },
    connect::state_key,
    portable::*,
    registrations::{locked, managed_base, pinned},
    registry::{MANIFEST, REGISTRY, identity_from, registry_data, valid_id},
};
use chrono::{DateTime, SecondsFormat, Utc};
use rustix::fs::{self as fs, AtFlags, FlockOperation, Mode, OFlags, RenameFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    ffi::CString,
    io,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    time::SystemTime,
};
const INTENT: &str = "native-managed-transfer.json";
const RECOVERY_PREFIX: &str = "native-managed-recovery-";
pub(crate) const RECOVERY_HOLD: &str = "managed-transfer-pending";
pub(crate) const ACTIVE_HOLD: &str = "managed-transfer-active";

fn transfer_lock(lease: &OwnedFd) -> io::Result<OwnedFd> {
    let lock = fs::openat(
        lease,
        "native-managed-transfer.lock",
        OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?;
    match fs::flock(&lock, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {}
        Err(rustix::io::Errno::WOULDBLOCK) => {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Another Connected Folder transfer is in progress. Try again when it finishes.",
            ));
        }
        Err(error) => return Err(error.into()),
    }
    Ok(lock)
}

struct TransferLocks<'a> {
    registry: &'a OwnedFd,
    store: &'a OwnedFd,
}

impl TransferLocks<'_> {
    // The per-transfer lease still pins the intent. Drop shared application
    // locks only for verification, then take them in their normal order.
    fn without_application_locks<T>(
        &self,
        verify: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        fs::flock(self.store, FlockOperation::Unlock)?;
        let result = fs::flock(self.registry, FlockOperation::Unlock)
            .map_err(io::Error::from)
            .and_then(|()| verify());
        fs::flock(self.registry, FlockOperation::LockExclusive)?;
        fs::flock(self.store, FlockOperation::LockExclusive)?;
        result
    }
}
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retained: Option<Retained>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manifest: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    released_claim: Option<String>,
}

mod released;

#[derive(Serialize, Deserialize)]
struct CrossCopy {
    stage_name: String,
    stage: Pin,
    root: Pin,
    original_stamp: Vec<u8>,
    copy_stamp: Vec<u8>,
    #[serde(default)]
    incoming: bool,
    #[serde(default, skip_serializing_if = "release_not_started")]
    release_started: Cell<bool>,
}

fn release_not_started(started: &Cell<bool>) -> bool {
    !started.get()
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
fn at_pin(dir: &OwnedFd, name: &str, wanted: &Pin) -> io::Result<bool> {
    Ok(
        optional(fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from))?
            .is_some_and(|stat| {
                fs::FileType::from_raw_mode(stat.st_mode) == fs::FileType::Directory
                    && device(&stat) == wanted.dev
                    && stat.st_ino == wanted.ino
            }),
    )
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
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Retained {
    path: PathBuf,
    note: String,
    #[serde(default)]
    partly_removed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    BeforePublish,
    BeforeClaim,
    Published,
    Discarded,
    VerifiedRelease,
    CopyPrepared,
}

#[cfg(test)]
thread_local! {
    static FAULT: std::cell::RefCell<Option<TestFault>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
type TestFault = Box<dyn FnMut(Step) -> io::Result<()>>;

fn step(step: Step) -> io::Result<()> {
    #[cfg(test)]
    FAULT.with_borrow_mut(|hook| match hook {
        Some(hook) => hook(step),
        None => Ok(()),
    })?;
    #[cfg(not(test))]
    let _ = step;
    Ok(())
}

fn remove_if_present(dir: &OwnedFd, name: &str, flags: AtFlags) -> io::Result<()> {
    match fs::unlinkat(dir, name, flags) {
        Ok(()) | Err(rustix::io::Errno::NOENT) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

struct TransferEndpoints<'a> {
    from: &'a OwnedFd,
    source: &'a str,
    source_parent: &'a Path,
    to: &'a OwnedFd,
    dest: &'a str,
}

fn transfer_folder(
    locks: &TransferLocks<'_>,
    endpoints: TransferEndpoints<'_>,
    workspace: &OwnedFd,
    change: &Change,
    verify_release: impl FnOnce(&dyn Fn() -> io::Result<VerifiedPair>) -> io::Result<VerifiedPair>,
    recheck_scope: impl Fn() -> io::Result<()>,
) -> io::Result<Option<Retained>> {
    let TransferEndpoints {
        from,
        source,
        source_parent,
        to,
        dest,
    } = endpoints;
    let Some(copy) = &change.cross else {
        transfer(from, source, to, dest, &change.root)?;
        return Ok(None);
    };
    let source_c = CString::new(source)?;
    let dest_c = CString::new(dest)?;
    let held = format!(".amplefile-{}", change.entry);
    let held_c = CString::new(held.as_str())?;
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
    if !at_pin(to, dest, &copy.root)? {
        step(Step::BeforePublish)?;
        check_original(source, &source_c)?;
        let stage = checked_stage(workspace, copy)?
            .ok_or_else(|| invalid("The verified folder copy is missing."))?;
        if fingerprint(&stage, &dest_c)? != copy.copy_stamp {
            return Err(invalid("The staged folder copy changed."));
        }
        transfer(&stage, dest, to, dest, &copy.root)?;
        step(Step::Published)?;
    }

    let check_copy = || {
        if checked_at(to, dest)?.as_ref() != Some(&copy.root)
            || fingerprint(to, &dest_c)? != copy.copy_stamp
        {
            return Err(invalid("The published folder copy changed."));
        }
        Ok(())
    };
    // Snapshot the persisted phase. In this invocation the unlink callback
    // tells us what happened. After a crash, compare the remaining tree with
    // the verified original because the callback may never have run.
    let interrupted_release = copy.release_started.get();
    let removed = Cell::new(false);
    let changed_remainder = |name: &str| {
        interrupted_release
            && CString::new(name).is_ok_and(|name| {
                !fingerprint(from, &name).is_ok_and(|stamp| stamp == copy.original_stamp)
            })
    };
    let release = || {
        if checked_at(from, source)?.as_ref() == Some(&change.root) {
            step(Step::BeforeClaim)?;
            transfer(from, source, from, &held, &change.root)?;
        }
        if checked_at(from, &held)?.as_ref() == Some(&change.root) {
            discard_duplicate_with_verification(
                from,
                &held_c,
                to,
                &dest_c,
                verify_release,
                || {
                    recheck_scope()?;
                    check_original(&held, &held_c)?;
                    check_copy()?;
                    if !copy.release_started.replace(true) {
                        atomic_json(locks.registry, INTENT, change, true)?;
                    }
                    Ok(())
                },
                |_| {
                    removed.set(true);
                    step(Step::Discarded)
                },
            )?;
        }
        Ok::<_, io::Error>(())
    };

    let saved = if let Some(saved) = &change.retained {
        Some(saved.clone())
    } else if let Err(error) = release() {
        let name = reveal_original(from, source, &held, change)?;
        let partly_removed = removed.get() || changed_remainder(&name);
        let mut retained = retained_at(source_parent.join(name), partly_removed);
        retained.note.push_str(&format!(" {error}"));
        Some(retained)
    } else {
        // A replay may find the remainder exposed under its reserved name
        // after an interruption between renaming it and saving the decision.
        let remainder = retained_name(source, &change.entry);
        (checked_at(from, &remainder)?.as_ref() == Some(&change.root)).then(|| {
            let partly_removed = changed_remainder(&remainder);
            retained_at(source_parent.join(remainder), partly_removed)
        })
    };
    if let Err(error) = clean_copy_stage(workspace, copy) {
        eprintln!("AmpleFile could not clear managed folder staging: {error}");
    }
    Ok(saved)
}

fn retained_at(path: PathBuf, partly_removed: bool) -> Retained {
    let status = if partly_removed {
        "The original was partly removed. Remaining material is at"
    } else {
        "Original material remains at"
    };
    let note = format!("{status} {}.", path.display());
    Retained {
        path,
        note,
        partly_removed,
    }
}

fn retained_name(source: &str, entry: &str) -> String {
    format!(
        "Transfer Remainder {entry} ({})",
        source.chars().take(35).collect::<String>()
    )
}

fn reveal_original(
    from: &OwnedFd,
    source: &str,
    held: &str,
    change: &Change,
) -> io::Result<String> {
    if checked_at(from, held)?.as_ref() != Some(&change.root) {
        return Ok(source.into());
    }
    if transfer(from, held, from, source, &change.root).is_ok() {
        return Ok(source.into());
    }
    let remainder = retained_name(source, &change.entry);
    if transfer(from, held, from, &remainder, &change.root).is_ok() {
        return Ok(remainder);
    }
    // If the filesystem no longer permits a rename, keep the pinned
    // material and return its exact path in the receipt and recovery entry.
    Ok(held.into())
}

fn checked_stage(workspace: &OwnedFd, copy: &CrossCopy) -> io::Result<Option<OwnedFd>> {
    if !copy
        .stage_name
        .strip_prefix(".amplefile-copy-")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
    {
        return Err(invalid(
            "The saved folder copy has an invalid staging location.",
        ));
    }
    let stage = optional(child_dir(workspace, &copy.stage_name))?;
    if let Some(stage) = &stage
        && pin(stage)? != copy.stage
    {
        return Err(invalid("The saved folder copy’s staging location changed."));
    }
    Ok(stage)
}

fn clean_copy_stage(workspace: &OwnedFd, copy: &CrossCopy) -> io::Result<()> {
    if let Some(stage) = checked_stage(workspace, copy)? {
        clear_stage(&stage)?;
        if checked_stage(workspace, copy)?.is_some() {
            remove_if_present(workspace, &copy.stage_name, AtFlags::REMOVEDIR)?;
            fs::fsync(workspace)?;
        }
    }
    Ok(())
}

fn record(
    lease: &OwnedFd,
    mut change: Change,
    prepared: Option<(Stage, CrossCopy)>,
) -> io::Result<Change> {
    if deferred(lease)?
        .iter()
        .any(|(_, pending)| pending.folder.id == change.folder.id || pending.entry == change.entry)
    {
        return Err(invalid(
            "This Connected Folder has a pending transfer. See Settings → Recently Deleted.",
        ));
    }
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
pub(super) fn managed_parent_path(state: &Path, root: &Path) -> io::Result<PathBuf> {
    let base = managed_base(state)?.canonicalize()?;
    let outside = || invalid("The managed folder is outside its registered content directory.");
    if !root.is_absolute()
        || root
            .components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return Err(outside());
    }
    let parent = root.parent().ok_or_else(outside)?.canonicalize()?;
    // An earlier release may have written the root through a symlinked
    // configuration ancestor. The host itself uses the physical profile path.
    if parent != base {
        return Err(outside());
    }
    Ok(parent)
}

fn registered(state: &Path, change: &Change) -> io::Result<(Value, bool)> {
    let f = &change.folder;
    let (raw, data) = registry_data(state)?;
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
    let transaction = change
        .released_claim
        .as_deref()
        .map(released::transaction)
        .transpose()?;
    if raw["pendingRemovals"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|intent| {
            intent["connectedFolderId"] == f.id
                && (change.restore
                    || transaction
                        .as_ref()
                        .is_none_or(|id| intent["transactionId"] != *id))
        })
    {
        return Err(invalid(
            "A previous release has a pending removal for this folder.",
        ));
    }
    Ok((raw, existing.is_some()))
}

fn finish(
    state: &Path,
    locks: &TransferLocks<'_>,
    entries: &OwnedFd,
    change: &mut Change,
) -> io::Result<()> {
    let lease = locks.registry;
    let f = &change.folder;
    let physical_parent = managed_parent_path(state, &f.root)?;
    if !valid_id(&f.id)
        || f.location.storage != "managed"
        || leaf(Path::new(&change.leaf))? != change.leaf
    {
        return Err(invalid(
            "The managed folder is outside its registered content directory.",
        ));
    }
    let transfer_parent = if change.released_claim.is_some() {
        managed_base(state)?.canonicalize()?
    } else {
        physical_parent.clone()
    };
    let parent = root_dir_no_link(&transfer_parent)?;
    let parent_pin = pin(&parent)?;
    let (_, existing) = registered(state, change)?;
    let transaction = change
        .released_claim
        .as_deref()
        .map(released::transaction)
        .transpose()?;
    let entry = if let Some(entry) = optional(child_dir(entries, &change.entry))? {
        entry
    } else if !change.restore && change.manifest.is_some() {
        ensure_dir_at(entries, &change.entry)?
    } else {
        let restored = change
            .cross
            .as_ref()
            .map_or(&change.root, |copy| &copy.root);
        if change.restore
            && existing
            && (checked_at(&parent, leaf(&f.root)?)?.as_ref() == Some(restored))
        {
            fs::unlinkat(lease, INTENT, AtFlags::empty())?;
            fs::fsync(lease)?;
            return Ok(());
        }
        return Err(invalid("The managed folder recovery entry is missing."));
    };
    if let Some(manifest) = change.manifest.as_ref()
        && !change.restore
        && matches!(
            fs::statat(&entry, "manifest.json", AtFlags::SYMLINK_NOFOLLOW),
            Err(rustix::io::Errno::NOENT)
        )
    {
        atomic_json(&entry, "manifest.json", manifest, false)?;
        fs::fsync(entries)?;
    }
    let restored = change
        .cross
        .as_ref()
        .map_or(&change.root, |copy| &copy.root);
    if change.restore
        && existing
        && at_pin(&parent, leaf(&f.root)?, restored)?
        && matches!(
            fs::statat(&entry, "manifest.json", AtFlags::SYMLINK_NOFOLLOW),
            Err(rustix::io::Errno::NOENT)
        )
    {
        remove_if_present(&entry, "payload", AtFlags::REMOVEDIR)?;
        remove_if_present(entries, &change.entry, AtFlags::REMOVEDIR)?;
        fs::fsync(entries)?;
        return finish_intent(lease);
    }
    let payload = ensure_dir_at(&entry, "payload")?;
    let archive = states(lease)?;
    let key = state_key(&f.root);
    let physical = leaf(&f.root)?;
    let (from, source, to, dest, source_parent) = if change.restore {
        (
            &payload,
            change.leaf.as_str(),
            &parent,
            physical,
            state
                .join("recently-deleted/entries")
                .join(&change.entry)
                .join("payload"),
        )
    } else {
        (
            &parent,
            change.released_claim.as_deref().unwrap_or(physical),
            &payload,
            change.leaf.as_str(),
            transfer_parent.clone(),
        )
    };
    hold_manifest(
        &entry,
        change,
        ACTIVE_HOLD,
        "A Connected Folder transfer is in progress.",
    )?;
    let incoming = if change.cross.as_ref().is_some_and(|copy| copy.incoming) {
        Some(staging::incoming(lease)?)
    } else {
        None
    };
    let workspace = incoming.as_ref().unwrap_or(to);
    let released = transfer_folder(
        locks,
        TransferEndpoints {
            from,
            source,
            source_parent: &source_parent,
            to,
            dest,
        },
        workspace,
        change,
        |verify| {
            locks.without_application_locks(|| {
                let verified = verify()?;
                step(Step::VerifiedRelease)?;
                Ok(verified)
            })
        },
        || {
            if managed_parent_path(state, &f.root)? != physical_parent
                || pin(&root_dir_no_link(&transfer_parent)?)? != parent_pin
            {
                return Err(invalid("The managed folder's parent changed."));
            }
            registered(state, change).map(|_| ())
        },
    );
    match released {
        Ok(Some(retained)) => {
            change.retained = Some(retained);
            atomic_json(lease, INTENT, change, true)?;
        }
        Ok(None) => {}
        Err(error) => {
            if let Some(copy) = &change.cross
                && at_pin(to, dest, &copy.root).is_ok_and(|published| !published)
                && at_pin(from, source, &change.root).unwrap_or(false)
                && checked_stage(workspace, copy).is_ok_and(|stage| {
                    stage.is_some_and(|stage| at_pin(&stage, dest, &copy.root).unwrap_or(false))
                })
            {
                // Publication never happened. Keep the live original, or the
                // complete recovery entry when preparing a restore.
                let cleanup = || -> io::Result<()> {
                    clean_copy_stage(workspace, copy)?;
                    if !change.restore {
                        remove_if_present(&entry, "manifest.json", AtFlags::empty())?;
                        remove_if_present(&entry, "payload", AtFlags::REMOVEDIR)?;
                        remove_if_present(entries, &change.entry, AtFlags::REMOVEDIR)?;
                        fs::fsync(entries)?;
                    } else {
                        let mut manifest = json_at::<Value>(&entry, "manifest.json", 1024 * 1024)?;
                        clear_transfer_hold(&mut manifest);
                        atomic_json(&entry, "manifest.json", &manifest, true)?;
                    }
                    Ok(())
                };
                if let Err(cleanup) = cleanup() {
                    eprintln!("AmpleFile could not clear a refused managed folder copy: {cleanup}");
                }
                if let Err(cleanup) = finish_intent(lease) {
                    eprintln!(
                        "AmpleFile could not clear a refused managed folder intent: {cleanup}"
                    );
                }
            }
            return Err(error);
        }
    }
    let (mut raw, existing) = registered(state, change)?;
    if change.restore {
        pinned(f)?;
        if let Some(identity) = &change.state {
            transfer(&entry, "state", &archive, &key, identity)?;
        }
        if !existing {
            raw["connectedFolders"]
                .as_array_mut()
                .ok_or_else(|| invalid("Invalid Connected Folder registry."))?
                .push(json!(f));
            atomic_json(lease, REGISTRY, &raw, true)?;
        }
        if let Some(retained) = &change.retained {
            let mut manifest: Value = json_at(&entry, "manifest.json", 1024 * 1024)?;
            manifest["stateDir"] = json!(false);
            manifest["held"] = json!({"reason":"original-retained"});
            manifest["note"] = json!(&retained.note);
            manifest["partlyRemoved"] = json!(retained.partly_removed);
            atomic_json(&entry, "manifest.json", &manifest, true)?;
        } else {
            for (name, flags) in [
                ("payload", AtFlags::REMOVEDIR),
                ("manifest.json", AtFlags::empty()),
            ] {
                remove_if_present(&entry, name, flags)?;
            }
            remove_if_present(entries, &change.entry, AtFlags::REMOVEDIR)?;
            fs::fsync(entries)?;
        }
    } else {
        let mut m: Value = json_at(&entry, "manifest.json", 1024 * 1024)?;
        data_limits(&m, &change.entry)?;
        let meta = child_dir(&child_dir(&payload, &change.leaf)?, ".amplefile")?;
        if identity_from(json_at(&meta, MANIFEST, 1024 * 1024)?)?.id != f.id {
            return Err(invalid("The claimed folder identity changed."));
        }
        if let Some(identity) = &change.state {
            transfer(&archive, &key, &entry, "state", identity)?;
            m["stateDir"] = json!(true);
        }
        if let Err(error) = crate::appearance::retire(lease, &f.id) {
            eprintln!(
                "AmpleFile could not retire the appearance of {}: {error}",
                f.name
            );
        }
        m["complete"] = json!(true);
        clear_transfer_hold(&mut m);
        if let Some(retained) = &change.retained {
            m["note"] = json!(&retained.note);
            m["partlyRemoved"] = json!(retained.partly_removed);
        }
        atomic_json(&entry, "manifest.json", &m, true)?;
        if existing {
            raw["connectedFolders"]
                .as_array_mut()
                .ok_or_else(|| invalid("Invalid Connected Folder registry."))?
                .retain(|r| r["id"] != f.id);
            if let Some(transaction) = transaction
                && let Some(removals) = raw["pendingRemovals"].as_array_mut()
            {
                removals.retain(|intent| intent["transactionId"] != transaction);
            }
            atomic_json(lease, REGISTRY, &raw, true)?;
        }
    }
    finish_intent(lease)?;
    staging::collect(state, lease);
    Ok(())
}

fn finish_intent(lease: &OwnedFd) -> io::Result<()> {
    remove_if_present(lease, INTENT, AtFlags::empty())?;
    fs::fsync(lease)?;
    Ok(())
}

fn deferred(lease: &OwnedFd) -> io::Result<Vec<(String, Change)>> {
    let mut changes = Vec::new();
    for item in fs::Dir::read_from(lease)? {
        let item = item?;
        let Ok(name) = item.file_name().to_str() else {
            continue;
        };
        if name
            .strip_prefix(RECOVERY_PREFIX)
            .and_then(|name| name.strip_suffix(".json"))
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            && let Ok(change) = json_at::<Change>(lease, name, 128 * 1024)
        {
            changes.push((name.to_owned(), change));
        }
    }
    Ok(changes)
}

fn clear_transfer_hold(manifest: &mut Value) {
    if matches!(
        manifest["held"]["reason"].as_str(),
        Some(RECOVERY_HOLD | ACTIVE_HOLD)
    ) && let Some(fields) = manifest.as_object_mut()
    {
        fields.remove("held");
        fields.remove("note");
    }
}

fn hold_manifest(entry: &OwnedFd, change: &Change, reason: &str, note: &str) -> io::Result<()> {
    let mut manifest: Value = json_at(entry, "manifest.json", 1024 * 1024)?;
    data_limits(&manifest, &change.entry)?;
    if manifest["connectedFolderId"] != change.folder.id
        || manifest["payload"]["name"] != change.leaf
    {
        return Err(invalid("The managed folder recovery entry changed."));
    }
    match manifest["held"]["reason"].as_str() {
        Some("original-retained") if change.restore && change.retained.is_some() => return Ok(()),
        Some(RECOVERY_HOLD | ACTIVE_HOLD) => {}
        _ if manifest["held"].is_null() => {}
        _ => return Err(invalid("The managed folder recovery hold changed.")),
    }
    manifest["held"] = json!({"reason": reason});
    manifest["note"] = json!(note);
    atomic_json(entry, "manifest.json", &manifest, true)
}

fn run_new_transfer(
    state: &Path,
    lease: &OwnedFd,
    store: OwnedFd,
    entries: &OwnedFd,
    change: Change,
    prepared: Option<(Stage, CrossCopy)>,
) -> io::Result<Change> {
    let mut change = record(lease, change, prepared)?;
    let result = finish(
        state,
        &TransferLocks {
            registry: lease,
            store: &store,
        },
        entries,
        &mut change,
    );
    drop(store);
    if let Err(error) = result {
        defer(state, lease, &next_deferred_name(), &error)?;
        return Err(error);
    }
    Ok(change)
}

fn hold_entry(lease: &OwnedFd, change: &Change, error: &io::Error) -> io::Result<()> {
    validate_entry_id(&change.entry)?;
    let (_lock, entries) = store(lease)?;
    let Some(entry) = optional(child_dir(&entries, &change.entry))? else {
        return Ok(());
    };
    let action = if change.restore {
        "restore"
    } else {
        "deletion"
    };
    let note = format!(
        "Connected Folder {action} needs recovery. Make sure the volumes containing {} and Recently Deleted are available, then choose Try Again. {error}",
        change.folder.root.display()
    );
    hold_manifest(&entry, change, RECOVERY_HOLD, &note)
}

fn defer(state: &Path, lease: &OwnedFd, name: &str, error: &io::Error) -> io::Result<()> {
    if optional(fs::statat(lease, INTENT, AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from))?
        .is_some()
    {
        if let Ok(change) = json_at::<Change>(lease, INTENT, 128 * 1024)
            && let Err(hold_error) = hold_entry(lease, &change, error)
        {
            eprintln!("AmpleFile could not mark a pending Recently Deleted entry: {hold_error}");
        }
        fs::renameat_with(lease, INTENT, lease, name, RenameFlags::NOREPLACE)?;
        fs::fsync(lease)?;
        eprintln!(
            "AmpleFile retained a managed folder recovery record at {}: {error}",
            state.join(name).display()
        );
    } else {
        eprintln!("AmpleFile rolled back a managed folder transfer: {error}");
    }
    Ok(())
}

fn replay(state: &Path, lease: &OwnedFd, on_failure: &str) -> io::Result<()> {
    let attempt = || {
        if let Some(mut change) = optional(json_at::<Change>(lease, INTENT, 128 * 1024))? {
            validate_entry_id(&change.entry)?;
            let (store, entries) = store(lease)?;
            finish(
                state,
                &TransferLocks {
                    registry: lease,
                    store: &store,
                },
                &entries,
                &mut change,
            )?;
        }
        Ok::<_, io::Error>(())
    };
    let result = attempt();
    if let Err(error) = &result {
        defer(state, lease, on_failure, error)?;
    }
    result
}

fn next_deferred_name() -> String {
    format!("{RECOVERY_PREFIX}{}.json", uuid::Uuid::new_v4())
}

fn resume_deferred(state: &Path, lease: &OwnedFd, name: &str) -> io::Result<()> {
    fs::renameat_with(lease, name, lease, INTENT, RenameFlags::NOREPLACE)?;
    fs::fsync(lease)?;
    replay(state, lease, name)
}

fn retry_transfers(state: &Path, lease: &OwnedFd) -> io::Result<()> {
    // Startup attempts each saved transfer once, including records set aside
    // by earlier previews. A blocked entry does not hold up unrelated edits.
    let pending = deferred(lease)?;
    if let Err(error) = replay(state, lease, &next_deferred_name())
        && active_intent(lease)?
    {
        return Err(error);
    }
    for (name, _) in pending {
        if let Err(error) = resume_deferred(state, lease, &name)
            && active_intent(lease)?
        {
            return Err(error);
        }
    }
    Ok(())
}

fn active_intent(lease: &OwnedFd) -> io::Result<bool> {
    Ok(
        optional(fs::statat(lease, INTENT, AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from))?
            .is_some(),
    )
}

pub fn retry_managed_folder_transfer(
    state: &Path,
    id: &str,
    expected_folder: &str,
) -> io::Result<()> {
    validate_entry_id(id)?;
    let lease = locked(state)?;
    let _transfer = transfer_lock(&lease)?;
    if let Some(change) = optional(json_at::<Change>(&lease, INTENT, 128 * 1024))? {
        if change.entry == id && change.folder.id == expected_folder {
            return replay(state, &lease, &next_deferred_name());
        }
        return Err(invalid(
            "Another Connected Folder transfer is pending recovery.",
        ));
    }
    let name = deferred(&lease)?
        .into_iter()
        .find(|(_, change)| change.entry == id && change.folder.id == expected_folder)
        .map(|(name, _)| name)
        .ok_or_else(|| invalid("This Connected Folder transfer no longer needs recovery."))?;
    resume_deferred(state, &lease, &name)
}

// A missing recovery manifest can itself be why the transfer is held.
// The durable transfer record still supplies the identity for Try Again.
pub(crate) fn pending_entries(lease: &OwnedFd) -> io::Result<Vec<Value>> {
    let mut changes = deferred(lease)?;
    if let Ok(change) = json_at::<Change>(lease, INTENT, 128 * 1024) {
        changes.push((String::new(), change));
    }
    Ok(changes
        .into_iter()
        .filter(|(_, change)| validate_entry_id(&change.entry).is_ok() && valid_id(&change.folder.id))
        .map(|(name, change)| {
            let active = name.is_empty();
            json!({
                "id":change.entry,
                "name":change.folder.name,
                "kind":"connected-folder",
                "reason":"connected-folders.delete",
                "connectedFolderId":change.folder.id,
                "originalPath":change.folder.root,
                "held":{"reason":if active { ACTIVE_HOLD } else { RECOVERY_HOLD }},
                "managedTransferRetry":!active,
                "restorable":"blocked",
                "note":if active {
                    "A Connected Folder transfer is in progress."
                } else {
                    "The transfer is incomplete. Make sure both volumes are available, then choose Try Again."
                },
            })
        })
        .collect())
}

pub(crate) fn recover(state: &Path, lease: &OwnedFd) {
    let _transfer = match transfer_lock(lease) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
        Err(error) => {
            eprintln!("AmpleFile could not lock managed folder recovery: {error}");
            return;
        }
    };
    if let Err(error) = retry_transfers(state, lease) {
        eprintln!("AmpleFile kept a pending managed folder transfer: {error}");
        return;
    }
    staging::collect(state, lease);
    if let Err(error) = released::resume(state, lease) {
        eprintln!("AmpleFile kept a pending Connected Folder removal: {error}");
    }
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
fn deletable(state: &Path, f: &ConnectedFolder) -> io::Result<OwnedFd> {
    let (_, data) = registry_data(state)?;
    let parent = managed_parent_path(state, &f.root)?;
    let physical = parent.join(leaf(&f.root)?);
    if f.location.storage != "managed"
        || !data
            .connected_folders
            .iter()
            .any(|r| r.id == f.id && r.root == f.root && r.location.storage == "managed")
        || data
            .pending_removals
            .iter()
            .any(|r| r.connected_folder_id == f.id)
    {
        return Err(invalid(
            "Choose a managed Connected Folder with no nested registrations or pending removals.",
        ));
    }
    if data.connected_folders.iter().any(|r| {
        r.id != f.id
            && (r.root.starts_with(&f.root)
                || r.root
                    .canonicalize()
                    .is_ok_and(|path| path.starts_with(&physical)))
    }) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Remove the nested Connected Folder registrations before deleting this Connected Folder.",
        ));
    }
    let root = child_dir(&root_dir_no_link(&parent)?, leaf(&f.root)?)?;
    if identity_from(json_at(
        &child_dir(&root, ".amplefile")?,
        MANIFEST,
        1024 * 1024,
    )?)?
    .id != f.id
    {
        return Err(invalid("The managed folder identity changed."));
    }
    Ok(root)
}

pub fn delete_managed_folder(
    state: &Path,
    f: &ConnectedFolder,
    receipt: &str,
) -> io::Result<Value> {
    let lease = locked(state)?;
    let _transfer = transfer_lock(&lease)?;
    let root = deletable(state, f)?;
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
    let mut m = json!({
        "version": 1,
        "id": id,
        "kind": "connected-folder",
        "reason": "connected-folders.delete",
        "connectedFolderId": f.id,
        "connectedFolderName": f.name,
        "originalPath": f.root,
        "sizeBytes": size.bytes,
        "deletedAt": now.to_rfc3339_opts(SecondsFormat::Millis,true),
        "restoreBy": restore_by,
        "receiptId": receipt,
        "payload": {
            "kind": "tree",
            "name": base
        },
        "complete": false
    });
    if !size.complete {
        m["sizeApproximate"] = json!(true);
    }
    let root_pin = pin(&root)?;
    let parent = root_dir_no_link(&managed_parent_path(state, &f.root)?)?;
    let (lease, store, entries, prepared) = if same_mount(&entries, &root)? {
        (lease, store, entries, None)
    } else {
        let prepared =
            staging::Prepare::new(&lease, staging::Area::Incoming, staging::incoming(&lease)?)?;
        drop(entries);
        drop(store);
        drop(lease);
        let copy = prepared.copy(&parent, base, base)?;
        let lease = locked(state)?;
        if pin(&deletable(state, f)?)? != root_pin {
            return Err(invalid(
                "The managed folder changed during the cross-volume transfer.",
            ));
        }
        let (store, entries) = self::store(&lease)?;
        (lease, store, entries, Some(copy))
    };
    let change = Change {
        restore: false,
        folder: f.clone(),
        entry: id.clone(),
        leaf: base.into(),
        root: root_pin,
        state: checked_at(&states(&lease)?, &state_key(&f.root))?,
        cross: None,
        retained: None,
        manifest: Some(m),
        released_claim: None,
    };
    let change = run_new_transfer(state, &lease, store, &entries, change, prepared)?;
    Ok(delete_result(&change, &restore_by))
}

fn delete_result(change: &Change, restore_by: &str) -> Value {
    json!({
        "storage": "managed",
        "removed": true,
        "cleanupPending": false,
        "recentlyDeleted": { "entryId": change.entry, "restoreBy": restore_by },
        "partlyRemoved": change.retained.as_ref().is_some_and(|r| r.partly_removed),
        "retainedOriginal": change.retained.as_ref().map(|r| &r.path),
        "note": change.retained.as_ref().map(|r| &r.note),
    })
}

pub fn restore_managed_folder(state: &Path, id: &str) -> io::Result<Value> {
    validate_entry_id(id)?;
    let lease = locked(state)?;
    let _transfer = transfer_lock(&lease)?;
    let (store_lock, entries) = store(&lease)?;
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
    let physical_parent = managed_parent_path(state, &original)?;
    let original_parent = original
        .parent()
        .ok_or_else(|| invalid("Missing managed folder parent."))?;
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
    let source = m["payload"]["name"]
        .as_str()
        .ok_or_else(|| invalid("Invalid managed folder payload name."))?;
    let archive = child_dir(&payload, source)?;
    let identity = identity_from(json_at(
        &child_dir(&archive, ".amplefile")?,
        MANIFEST,
        1024 * 1024,
    )?)?;
    if identity.id != m["connectedFolderId"] {
        return Err(invalid("The saved managed folder identity changed."));
    }
    let parent = root_dir_no_link(&physical_parent)?;
    let bucket = states(&lease)?;
    let stem = leaf(&original)?;
    let path = (1..=10000)
        .map(|i| {
            if i == 1 {
                original.clone()
            } else {
                original_parent.join(format!("{stem}-{i}"))
            }
        })
        .find(|p| {
            let absent = |dir: &OwnedFd, n: &str| {
                matches!(
                    fs::statat(dir, n, AtFlags::SYMLINK_NOFOLLOW),
                    Err(rustix::io::Errno::NOENT)
                )
            };
            leaf(p).is_ok_and(|name| absent(&parent, name))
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
    let initial = Change {
        restore: true,
        root: pin(&archive)?,
        state: state_pin,
        folder: f.clone(),
        entry: id.into(),
        leaf: source.into(),
        cross: None,
        retained: None,
        manifest: None,
        released_claim: None,
    };
    let expected_entry = pin(&dir)?;
    let restored = if same_mount(&parent, &archive)? {
        run_new_transfer(state, &lease, store_lock, &entries, initial, None)?
    } else {
        let prepared =
            staging::Prepare::new(&lease, staging::Area::Managed(physical_parent), parent)?;
        drop(entries);
        drop(store_lock);
        drop(lease);
        let copy = prepared.copy(&payload, source, leaf(&path)?)?;
        let lease = locked(state)?;
        let (store, entries) = store(&lease)?;
        let entry = child_dir(&entries, id)?;
        if pin(&entry)? != expected_entry
            || json_at::<Value>(&entry, "manifest.json", 1024 * 1024)? != m
            || checked_at(&entry, "state")? != initial.state
            || !at_pin(&child_dir(&entry, "payload")?, source, &initial.root)?
        {
            return Err(invalid("The saved managed folder changed during restore."));
        }
        run_new_transfer(state, &lease, store, &entries, initial, Some(copy))?
    };
    Ok(
        json!({
            "kind": "connected-folder",
            "entryId": id,
            "connectedFolder": {
                "id": f.id,
                "name": f.name,
                "connectedFolderRoot": path
            },
            "connectedFolderRoot": path,
            "renamed": path!=original,
            "partlyRemoved": restored.retained.as_ref().is_some_and(|r| r.partly_removed),
            "retainedOriginal": restored.retained.as_ref().map(|r| &r.path),
            "note": restored.retained.as_ref().map(|r| &r.note)
        }),
    )
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

mod staging;
