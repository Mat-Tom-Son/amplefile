use crate::{
    CheckpointSummary, ConnectedFolder, Registry,
    connect::state_key,
    folder::{always_hidden, folded, path_reserved},
    portable::{
        atomic_file, atomic_json, child_dir, ensure_dir_at, file_at, filenames, invalid, json_at,
        optional, root_dir,
    },
    registry::{MANIFEST, identity_from, registry_data},
};
use chrono::{DateTime, SecondsFormat, Utc};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rustix::fs::{self, AtFlags, FileType as DiskType, FlockOperation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    fs::{File, Metadata},
    io::{self, BufReader, Read, Seek, SeekFrom},
    os::{
        fd::OwnedFd,
        unix::fs::{MetadataExt, PermissionsExt},
    },
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCheckpoint {
    pub checkpoint: CheckpointSummary,
    pub created: bool,
    #[serde(skip)]
    skipped_by_reason: Vec<(String, u64)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnCheckpointCoverage {
    pub checkpoint_id: String,
    pub file_count: u64,
    pub skipped_file_count: u64,
    #[serde(serialize_with = "serialize_skip_counts")]
    pub skipped_by_reason: Vec<(String, u64)>,
}

fn serialize_skip_counts<S: serde::Serializer>(
    counts: &[(String, u64)],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(counts.iter().map(|(reason, count)| (reason, count)))
}

fn skip_counts(skipped: &[Skipped]) -> Vec<(String, u64)> {
    let mut counts: Vec<(String, u64)> = Vec::new();
    for file in skipped {
        if let Some((_, count)) = counts.iter_mut().find(|(reason, _)| *reason == file.reason) {
            *count += 1;
        } else {
            counts.push((file.reason.clone(), 1));
        }
    }
    counts
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileVersion {
    pub path: String,
    pub hash_sha256: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub captured_at: String,
    pub checkpoint_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkpoint_label: Option<String>,
    pub source: &'static str,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoredFile {
    pub restored: bool,
    pub path: String,
    pub hash_sha256: String,
    pub previous_hash_sha256: Option<String>,
    pub safety_checkpoint_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct RecordedFile {
    path: String,
    hash_sha256: String,
    size_bytes: u64,
    modified_at: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Skipped {
    path: String,
    size_bytes: u64,
    reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    descendants_omitted: Option<bool>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Checkpoint {
    schema_version: String,
    #[serde(flatten)]
    summary: CheckpointSummary,
    manifest_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    observation_order: Option<i64>,
    #[serde(default)]
    skipped_large_files: Vec<String>,
    #[serde(default)]
    skipped_files: Vec<Skipped>,
    #[serde(default)]
    capture_roots: Vec<String>,
    #[serde(default)]
    delete_on_restore: Vec<String>,
    #[serde(default)]
    moves_on_restore: Vec<serde_json::Value>,
    #[serde(default)]
    directories: Vec<String>,
    files: Vec<RecordedFile>,
}

fn date(time: SystemTime) -> String {
    DateTime::<Utc>::from(time).to_rfc3339_opts(SecondsFormat::Millis, true)
}
fn limit() -> u64 {
    env::var("AMPLEFILE_HISTORY_MAX_FILE_BYTES")
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|v| *v > 0)
        .unwrap_or(100 * 1024 * 1024)
}
fn path_text(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| invalid("History requires a UTF-8 path."))
}
fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
pub fn check_history_path(path: &Path) -> io::Result<()> {
    relative(path)
        .map(|_| ())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
}
fn relative(path: &Path) -> io::Result<&str> {
    let text = path_text(path)?;
    if text.is_empty()
        || path.is_absolute()
        || text.contains('\\')
        || text
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
        || path_reserved(path)
    {
        return Err(invalid(
            "Choose a content path inside this Connected Folder.",
        ));
    }
    Ok(text)
}

#[path = "chat_file_links.rs"]
mod chat_file_links;
pub use chat_file_links::{exact_chat_files, resolve_chat_file_links};

#[path = "history_retention.rs"]
mod retention;

#[path = "history_handoff.rs"]
mod handoff;
pub use handoff::{CheckpointHandoff, checkpoint_handoff};

#[path = "search.rs"]
mod search;
pub use search::{
    ChatMatch, EncounteredFolder, NameMatch, SearchCoverage, SearchOptions, SearchPage, TextMatch,
    search_connected_folder, search_files, search_standard_folder,
};

#[path = "restore.rs"]
mod restore;
pub use restore::{
    CheckpointGuard, RestoredCheckpoint, checkpoint_guard, restore_checkpoint,
    restore_guarded_checkpoint, undo_worker_changes, worker_changes,
};

#[path = "recovery.rs"]
mod recovery;
pub use recovery::{
    DeletedEntry, MoveParents, RecentlyDeletedListing, RecoveryMove, RestoredEntry, RetentionPurge,
    delete_agent_chat, delete_chat, delete_entry, delete_recently_deleted, list_recently_deleted,
    move_recovery_payload, purge_expired_recently_deleted, recreate_move_parents,
    restore_deleted_file_checkpoint, restore_recently_deleted, set_recently_deleted_retention,
    with_put_back_checkpoint,
};

#[cfg(target_os = "linux")]
#[path = "image_publication.rs"]
mod image_publication;
#[cfg(target_os = "linux")]
pub use image_publication::ImagePublication;

#[path = "entries.rs"]
mod entries;
pub(crate) use entries::clear_stage;
pub use entries::safe_name as check_entry_name;
pub use entries::{
    AddedFiles, CreatedEntry, MovedPath, RenamedEntry, add_files, copy_from_checkpoint,
    copy_from_connected_folder, copy_to_plain, create_entry, move_entry, move_path, rename_entry,
};
pub(crate) use entries::{
    Stage, VerifiedPair, discard_duplicate_with_verification, fingerprint, prepare_verified_copy,
};
pub use entries::{entry_tree_stamp, move_back};

struct Scope {
    _state_lease: Option<OwnedFd>,
    root: OwnedFd,
    nested: Vec<PathBuf>,
    nested_ids: HashSet<(u64, u64)>,
    id: String,
    path: PathBuf,
    folder_state: Option<OwnedFd>,
}
impl Scope {
    fn new(state: &Path, folder: &ConnectedFolder, write: bool) -> io::Result<Self> {
        let lease = root_dir(state)?;
        fs::flock(&lease, FlockOperation::LockShared)?;
        let registry = Registry::load(state)?;
        let registered = registry.select(&folder.id)?;
        if registered.root != folder.root {
            return Err(invalid("This Connected Folder moved."));
        }
        let raw = registry_data(state)?.1;
        if raw
            .pending_removals
            .iter()
            .any(|r| folder.root.starts_with(&r.connected_folder_root))
        {
            return Err(invalid("Connected Folder ownership is changing."));
        }
        let nested: Vec<PathBuf> = raw
            .connected_folders
            .iter()
            .filter_map(|f| {
                f.root
                    .strip_prefix(&folder.root)
                    .ok()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(Path::to_owned)
            })
            .collect();
        let nested_ids = raw
            .connected_folders
            .iter()
            .filter(|f| f.id != folder.id)
            .filter_map(|f| {
                let meta = std::fs::metadata(&f.root).ok()?;
                Some((meta.dev(), meta.ino()))
            })
            .collect();
        let root = crate::portable::root_dir_no_link(&folder.root)?;
        crate::connect::ensure_identity(&root, registered)?;
        let open = if write { ensure_dir_at } else { child_dir };
        let folder_state = optional((|| {
            open(
                &open(&open(&lease, "state")?, "connected-folders")?,
                &state_key(&folder.root),
            )
        })())?;
        Ok(Self {
            _state_lease: Some(lease),
            root,
            nested,
            nested_ids,
            id: folder.id.clone(),
            path: folder.root.clone(),
            folder_state,
        })
    }
    fn contains(&self, path: &Path) -> io::Result<()> {
        if self.nested.iter().any(|p| path.starts_with(p)) {
            return Err(invalid("That path belongs to a nested Connected Folder."));
        }
        Ok(())
    }
    fn assert_own_dir(&self, dir: &OwnedFd) -> io::Result<()> {
        let info = fs::fstat(dir)?;
        if self
            .nested_ids
            .contains(&(crate::portable::device(&info), info.st_ino))
        {
            return Err(invalid("That path belongs to another Connected Folder."));
        }
        Ok(())
    }
    fn verify_root(&self) -> io::Result<()> {
        let current = crate::portable::root_dir_no_link(&self.path)?;
        let a = fs::fstat(&self.root)?;
        let b = fs::fstat(&current)?;
        if a.st_dev != b.st_dev
            || a.st_ino != b.st_ino
            || identity_from(json_at(
                &child_dir(&current, ".amplefile")?,
                MANIFEST,
                1024 * 1024,
            )?)?
            .id != self.id
        {
            return Err(invalid(
                "The Connected Folder changed during this operation.",
            ));
        }
        Ok(())
    }
    fn check_read_path(&self, path: &Path) -> io::Result<()> {
        self.contains(path)?;
        let mut folder = rustix::io::dup(&self.root)?;
        for c in path.parent().unwrap_or_else(|| Path::new("")).components() {
            let Component::Normal(name) = c else {
                return Err(invalid("Invalid file path."));
            };
            let Some(next) = optional(child_dir(&folder, path_text(Path::new(name))?))? else {
                return Ok(());
            };
            self.assert_own_dir(&next)?;
            folder = next;
        }
        Ok(())
    }
    fn history(&self, write: bool) -> io::Result<Option<OwnedFd>> {
        self.folder_state
            .as_ref()
            .map(|f| {
                optional(if write {
                    ensure_dir_at(f, "history")
                } else {
                    child_dir(f, "history")
                })
            })
            .transpose()
            .map(Option::flatten)
    }
    fn write_history(&self) -> io::Result<OwnedFd> {
        self.history(true)?.ok_or_else(|| invalid("History is unavailable for this Connected Folder."))
    }
    fn state_lease(&self) -> io::Result<&OwnedFd> {
        self._state_lease.as_ref().ok_or_else(|| invalid("The Connected Folder profile is unavailable."))
    }
    fn parent(&self, path: &Path) -> io::Result<(OwnedFd, String)> {
        relative(path)?;
        self.contains(path)?;
        let mut dir = rustix::io::dup(&self.root)?;
        for c in path.parent().ok_or_else(|| invalid("Invalid file path."))?.components() {
            let Component::Normal(name) = c else {
                return Err(invalid("Invalid file path."));
            };
            dir = child_dir(&dir, path_text(Path::new(name))?)?;
            self.assert_own_dir(&dir)?;
        }
        Ok((dir, path.file_name().and_then(OsStr::to_str)
            .ok_or_else(|| invalid("Invalid file path."))?.to_owned()))
    }
}

fn checkpoints(history: &OwnedFd) -> io::Result<Vec<Checkpoint>> {
    let Some(dir) = optional(child_dir(history, "checkpoints"))? else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for name in filenames(&dir)? {
        if !name.ends_with(".json") {
            continue;
        }
        let Ok(file) = file_at(&dir, &name) else {
            continue;
        };
        let Ok(mut cp) = serde_json::from_reader::<_, Checkpoint>(BufReader::new(file)) else {
            continue;
        };
        cp.summary.skipped_file_count = cp.skipped_files.len() as u64;
        if cp.schema_version == "0.2.0"
            && cp
                .summary
                .checkpoint_id
                .strip_prefix("cp-")
                .is_some_and(|id| {
                    (10..=80).contains(&id.len())
                        && id.bytes().all(|b| b == b'-' || b.is_ascii_alphanumeric())
                })
        {
            rows.push(cp)
        }
    }
    rows.sort_by(|a, b| {
        b.summary
            .created_at
            .cmp(&a.summary.created_at)
            .then_with(|| b.summary.checkpoint_id.cmp(&a.summary.checkpoint_id))
    });
    Ok(rows)
}

const BEFORE_RECOVERY: &str = "pre_recently_deleted_restore";

fn observation_order(checkpoint: &Checkpoint) -> i64 {
    checkpoint.observation_order.unwrap_or_else(|| {
        DateTime::parse_from_rfc3339(&checkpoint.summary.created_at)
            .ok()
            .and_then(|at| at.timestamp_nanos_opt())
            .unwrap_or_default()
    })
}

/// A successful additive restore carries its exact destination (including a
/// conflict rename) in its inverse. Both the inverse and the turn snapshots
/// are recorded under the same History lock.
fn restored_during<'a>(
    ledger: &'a [Checkpoint],
    before: &Checkpoint,
    after: &Checkpoint,
) -> Vec<&'a Path> {
    let first = observation_order(before);
    let last = observation_order(after);
    ledger
        .iter()
        .filter(|cp| {
            cp.summary.reason == BEFORE_RECOVERY
                && (first < observation_order(cp))
                && observation_order(cp) < last
        })
        .flat_map(|cp| cp.delete_on_restore.iter().map(Path::new))
        .collect()
}

fn object(history: &OwnedFd, hash: &str) -> io::Result<File> {
    if !valid_hash(hash) {
        return Err(invalid("Invalid file version digest."));
    }
    file_at(
        &child_dir(&child_dir(history, "objects")?, &hash[..2])?,
        &hash[2..],
    )
}
fn sha(file: &mut File) -> io::Result<String> {
    file.rewind()?;
    let mut hash = Sha256::new();
    io::copy(file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}
fn same(a: &Metadata, b: &Metadata) -> bool {
    a.dev() == b.dev()
        && a.ino() == b.ino()
        && a.len() == b.len()
        && a.ctime() == b.ctime()
        && a.ctime_nsec() == b.ctime_nsec()
        && a.mtime() == b.mtime()
        && a.mtime_nsec() == b.mtime_nsec()
}

fn capture_file(
    history: &OwnedFd,
    parent: &OwnedFd,
    name: &str,
    path: &str,
) -> io::Result<(RecordedFile, Metadata)> {
    let source = file_at(parent, name)?;
    let before = source.metadata()?;
    capture_open_file(history, parent, name, path, source, before)
}

fn capture_open_file(
    history: &OwnedFd,
    parent: &OwnedFd,
    name: &str,
    path: &str,
    mut source: File,
    before: Metadata,
) -> io::Result<(RecordedFile, Metadata)> {
    if before.len() > limit() {
        return Err(invalid("The file exceeds the History size limit."));
    }
    let hash = sha(&mut source)?;
    let objects = ensure_dir_at(history, "objects")?;
    let bucket = ensure_dir_at(&objects, &hash[..2])?;
    let stored = optional(file_at(&bucket, &hash[2..]))?;
    let intact = if let Some(mut blob) = stored {
        blob.metadata()?.len() == before.len() && sha(&mut blob)? == hash
    } else {
        false
    };
    if !intact {
        // Commit only the bytes whose digest this manifest records.
        atomic_file(&bucket, &hash[2..], true, |temp| {
            source.rewind()?;
            let mut hash_copy = Sha256::new();
            let mut reader = BufReader::new(&mut source);
            use std::io::{BufRead, Write};
            loop {
                let chunk = reader.fill_buf()?;
                if chunk.is_empty() {
                    break;
                }
                temp.write_all(chunk)?;
                hash_copy.update(chunk);
                let n = chunk.len();
                reader.consume(n);
            }
            if format!("{:x}", hash_copy.finalize()) != hash {
                return Err(invalid("File changed during History capture."));
            }
            Ok(())
        })?;
    }
    if !same(&before, &file_at(parent, name)?.metadata()?) {
        return Err(invalid("File changed during History capture."));
    }
    Ok((
        RecordedFile {
            path: path.into(),
            hash_sha256: hash,
            size_bytes: before.len(),
            modified_at: date(before.modified()?),
        },
        before,
    ))
}

fn versions(history: &OwnedFd, path: &str) -> io::Result<Vec<FileVersion>> {
    let mut seen = HashSet::new();
    let mut versions = Vec::new();
    for cp in checkpoints(history)? {
        if let Some(file) = cp.files.into_iter().find(|f| f.path == path)
            && !seen.contains(&file.hash_sha256)
            && object(history, &file.hash_sha256).is_ok()
        {
            seen.insert(file.hash_sha256.clone());
            versions.push(FileVersion {
                path: file.path,
                hash_sha256: file.hash_sha256,
                size_bytes: file.size_bytes,
                modified_at: file.modified_at,
                captured_at: cp.summary.created_at,
                checkpoint_id: cp.summary.checkpoint_id,
                checkpoint_label: cp.summary.label,
                source: "checkpoint",
            });
        }
    }
    Ok(versions)
}
/// Compare History rows with the selected ordinary file without hydrating
/// online-only placeholders or reading beyond the capture policy.
pub fn current_version_hash(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
) -> io::Result<Option<String>> {
    let scope = Scope::new(state, folder, false)?;
    relative(path)?;
    scope.check_read_path(path)?;
    let (dir, name) = scope.parent(path)?;
    let st = fs::statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
    if DiskType::from_raw_mode(st.st_mode) != DiskType::RegularFile
        || st.st_size < 0
        || st.st_size as u64 > limit()
    {
        return Ok(None);
    }
    #[cfg(target_os = "macos")]
    if st.st_flags & 0x40000000 != 0 {
        return Ok(None);
    }
    let mut file = file_at(&dir, &name)?;
    let before = file.metadata()?;
    if before.ino() != st.st_ino as u64
        || before.dev() != st.st_dev as u64
        || before.len() > limit()
    {
        return Ok(None);
    }
    let mut digest = Sha256::new();
    let bytes = io::copy(
        &mut (&mut file).take(before.len().saturating_add(1)),
        &mut digest,
    )?;
    if bytes != before.len() || !same(&before, &file.metadata()?) {
        return Ok(None);
    }
    Ok(Some(format!("{:x}", digest.finalize())))
}
pub fn list_file_versions(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
) -> io::Result<Vec<FileVersion>> {
    let scope = Scope::new(state, folder, false)?;
    let path = relative(path)?;
    scope.check_read_path(Path::new(path))?;
    match scope.history(false)? {
        Some(history) => versions(&history, path),
        None => Ok(Vec::new()),
    }
}
fn verified(history: &OwnedFd, path: &str, hash: &str) -> io::Result<(File, bool)> {
    let checkpoints = checkpoints(history)?;
    let mut versions = checkpoints.iter().filter_map(|checkpoint| {
        checkpoint
            .files
            .iter()
            .find(|file| file.path == path && file.hash_sha256 == hash)
            .map(|file| (file, checkpoint.summary.reason == "pre_delete"))
    });
    let (version, from_deletion) = versions.next().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "No such version recorded for this file.",
        )
    })?;
    let mut file = object(history, hash)?;
    if file.metadata()?.len() != version.size_bytes || sha(&mut file)? != hash {
        return Err(invalid(
            "The stored file does not match its History digest.",
        ));
    }
    file.rewind()?;
    Ok((file, from_deletion || versions.any(|(_, deleted)| deleted)))
}
pub fn read_file_version(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    hash: &str,
) -> io::Result<File> {
    let scope = Scope::new(state, folder, false)?;
    let path = relative(path)?;
    scope.check_read_path(Path::new(path))?;
    let history = scope
        .history(false)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No History."))?;
    verified(&history, path, hash).map(|(file, _)| file)
}

#[derive(Default, Clone)]
struct Capture {
    dirs: Vec<String>,
    files: Vec<RecordedFile>,
    skipped: Vec<Skipped>,
}
impl Capture {
    fn skip(&mut self, path: &str, size: u64, reason: &str) {
        self.skipped.push(Skipped {
            path: path.into(),
            size_bytes: size,
            reason: reason.into(),
            descendants_omitted: (reason == "unreadable").then_some(false),
        });
    }
    fn skip_unreadable_subtree(&mut self, path: &str) {
        self.skipped.push(Skipped {
            path: path.into(),
            size_bytes: 0,
            reason: "unreadable".into(),
            descendants_omitted: Some(true),
        });
    }
    fn sort(&mut self) {
        self.dirs.sort();
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        self.skipped.sort_by(|a, b| a.path.cmp(&b.path));
    }
}

fn excluded(name: &str) -> bool {
    matches!(
        folded(name).as_str(),
        ".git"
            | ".hg"
            | ".svn"
            | ".jj"
            | "node_modules"
            | "__pycache__"
            | ".pytest_cache"
            | ".mypy_cache"
            | ".ruff_cache"
            | ".tox"
            | ".nox"
    ) || path_reserved(Path::new(name))
}
fn office_lock(name: &str) -> bool {
    name.starts_with("~$") || (name.starts_with(".~lock.") && name.ends_with('#'))
}
fn configured_rules(folder_state: &OwnedFd, base: &Path) -> io::Result<Gitignore> {
    let mut builder = GitignoreBuilder::new(base);
    let data: Option<serde_json::Value> =
        optional(json_at(folder_state, "ignore.json", 1024 * 1024))?;
    if let Some(data) = data
        && let Some(patterns) = data["patterns"].as_array()
    {
        for rule in patterns.iter().filter_map(serde_json::Value::as_str) {
            builder.add_line(None, rule).map_err(io::Error::other)?;
        }
    }
    builder.build().map_err(io::Error::other)
}
fn read_gitignore(dir: &OwnedFd, base: &Path) -> io::Result<Option<Gitignore>> {
    let Some(file) = optional(file_at(dir, ".gitignore"))? else {
        return Ok(None);
    };
    let mut text = String::new();
    if file.take(1024 * 1024 + 1).read_to_string(&mut text)? > 1024 * 1024 {
        return Err(invalid("The .gitignore exceeds the History policy limit."));
    }
    let mut builder = GitignoreBuilder::new(base);
    for line in text.lines() {
        builder.add_line(None, line).map_err(io::Error::other)?;
    }
    Ok(Some(builder.build().map_err(io::Error::other)?))
}
struct Walker<'a> {
    scope: &'a Scope,
    history: &'a OwnedFd,
    configured: Gitignore,
    git: Vec<Gitignore>,
    capture: Capture,
    cache: Option<capture_cache::Cache>,
}
impl Walker<'_> {
    fn visit(&mut self, dir: &OwnedFd, path: &Path) -> io::Result<()> {
        // A local ignore file is optional policy for ordinary History. An
        // unreadable or oversized one must leave this subtree capturable.
        let local = read_gitignore(dir, &self.scope.path.join(path))
            .ok()
            .flatten();
        let pushed = local.is_some();
        if let Some(rule) = local {
            self.git.push(rule)
        }
        for entry in fs::Dir::read_from(dir)? {
            let entry = entry?;
            let raw = entry.file_name();
            let Some(name) = raw.to_str().ok().filter(|name| !name.contains('\\')) else {
                let display = path.join(raw.to_string_lossy().as_ref());
                let display = display.to_string_lossy();
                match fs::statat(dir, raw, AtFlags::SYMLINK_NOFOLLOW) {
                    Ok(info) if DiskType::from_raw_mode(info.st_mode) != DiskType::Directory => {
                        self.capture
                            .skip(&display, info.st_size.max(0) as u64, "unreadable");
                    }
                    _ => self.capture.skip_unreadable_subtree(&display),
                }
                continue;
            };
            if matches!(name, "." | "..") {
                continue;
            }
            let relative = path.join(name);
            let text = path_text(&relative)?;
            if office_lock(name) || self.scope.contains(&relative).is_err() {
                self.capture.skip(text, 0, "excluded");
                continue;
            }
            let info = match fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(info) => info,
                Err(rustix::io::Errno::NOENT) => continue,
                Err(_) => {
                    self.capture.skip_unreadable_subtree(text);
                    continue;
                }
            };
            let size = info.st_size.max(0) as u64;
            match DiskType::from_raw_mode(info.st_mode) {
                DiskType::Symlink => self.capture.skip(text, 0, "symbolic_link"),
                DiskType::Directory => {
                    let full = self.scope.path.join(&relative);
                    let git_ignored = self
                        .git
                        .iter()
                        .rev()
                        .map(|g| g.matched(&full, true))
                        .find(|m| !m.is_none())
                        .is_some_and(|m| m.is_ignore());
                    if excluded(name)
                        || always_hidden(name)
                        || git_ignored
                        || self.configured.matched(&full, true).is_ignore()
                    {
                        self.capture.skip(text, 0, "excluded");
                        continue;
                    }
                    let Ok(child) = child_dir(dir, name) else {
                        self.capture.skip_unreadable_subtree(text);
                        continue;
                    };
                    if self.scope.assert_own_dir(&child).is_err() {
                        self.capture.skip(text, 0, "excluded");
                        continue;
                    }
                    if ["pyvenv.cfg", "CACHEDIR.TAG"].iter().any(|marker| {
                        fs::statat(&child, *marker, AtFlags::SYMLINK_NOFOLLOW).is_ok()
                    }) {
                        self.capture.skip(text, 0, "excluded");
                        continue;
                    }
                    self.capture.dirs.push(text.into());
                    self.visit(&child, &relative)?;
                }
                DiskType::RegularFile => {
                    if excluded(name) {
                        self.capture.skip(text, size, "excluded");
                        continue;
                    }
                    if size > limit() {
                        self.capture.skip(text, size, "too_large");
                        continue;
                    }
                    #[cfg(target_os = "macos")]
                    if info.st_flags & 0x40000000 != 0 {
                        self.capture.skip(text, size, "not_downloaded");
                        continue;
                    }
                    let captured = match &mut self.cache {
                        Some(cache) => cache.capture(self.scope, self.history, dir, name, text),
                        None => {
                            capture_file(self.history, dir, name, text).map(|(record, _)| record)
                        }
                    };
                    match captured {
                        Ok(record) => self.capture.files.push(record),
                        Err(_) => self.capture.skip(text, size, "unreadable"),
                    }
                }
                _ => self.capture.skip(text, 0, "excluded"),
            }
        }
        if pushed {
            self.git.pop();
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileDigest<'a> {
    path: &'a str,
    hash_sha256: &'a str,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Material<'a> {
    scope: &'a str,
    capture_roots: &'a [String],
    delete_on_restore: &'a [String],
    moves_on_restore: &'a [serde_json::Value],
    directories: &'a [String],
    files: Vec<FileDigest<'a>>,
    skipped_files: &'a [Skipped],
}
fn digest(
    kind: &str,
    capture: &Capture,
    roots: &[String],
    delete: &[String],
    moves: &[serde_json::Value],
) -> io::Result<String> {
    // Field order is significant: released manifests hash JSON.stringify.
    let data = Material {
        scope: kind,
        capture_roots: roots,
        delete_on_restore: delete,
        moves_on_restore: moves,
        directories: &capture.dirs,
        files: capture
            .files
            .iter()
            .map(|f| FileDigest {
                path: &f.path,
                hash_sha256: &f.hash_sha256,
            })
            .collect(),
        skipped_files: &capture.skipped,
    };
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&data)?)))
}
struct Plan<'a> {
    kind: &'a str,
    reason: &'a str,
    label: Option<&'a str>,
    roots: Vec<String>,
    delete: Vec<String>,
    moves: Vec<serde_json::Value>,
}
fn persist(
    scope: &Scope,
    history: &OwnedFd,
    mut capture: Capture,
    plan: Plan,
) -> io::Result<SavedCheckpoint> {
    scope.verify_root()?;
    capture.sort();
    let hash = digest(plan.kind, &capture, &plan.roots, &plan.delete, &plan.moves)?;
    if plan.kind == "full"
        && let Some(latest) = checkpoints(history)?.into_iter().next()
        && latest.summary.scope == "full"
    {
        let mut old = Capture {
            dirs: latest.directories,
            files: latest.files,
            skipped: latest.skipped_files,
        };
        old.sort();
        if hash
            == digest(
                "full",
                &old,
                &latest.capture_roots,
                &latest.delete_on_restore,
                &latest.moves_on_restore,
            )?
        {
            return Ok(SavedCheckpoint {
                checkpoint: latest.summary,
                created: false,
                skipped_by_reason: skip_counts(&old.skipped),
            });
        }
    }
    let now = DateTime::<Utc>::from(SystemTime::now());
    // Preserve capture order for operations within the same wall-clock tick,
    // including a backwards clock adjustment while this Engine is running.
    use std::sync::atomic::{AtomicI64, Ordering};
    static OBSERVATION: AtomicI64 = AtomicI64::new(0);
    let wall_time = now.timestamp_nanos_opt().unwrap_or_default();
    let next = |last: i64| last.saturating_add(1).max(wall_time);
    let order = OBSERVATION.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
        Some(next(last))
    });
    let summary = CheckpointSummary {
        checkpoint_id: format!(
            "cp-{}-{}",
            now.format("%Y%m%d%H%M%S"),
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        ),
        created_at: now.to_rfc3339_opts(SecondsFormat::Millis, true),
        label: plan
            .label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(160).collect()),
        reason: plan.reason.into(),
        scope: plan.kind.into(),
        skipped_file_count: capture.skipped.len() as u64,
        file_count: capture.files.len() as u64,
        total_bytes: capture.files.iter().map(|f| f.size_bytes).sum(),
    };
    let cp = Checkpoint {
        schema_version: "0.2.0".into(),
        summary: summary.clone(),
        manifest_hash: hash,
        observation_order: Some(next(order.unwrap_or_default())),
        skipped_large_files: capture
            .skipped
            .iter()
            .filter(|f| f.reason == "too_large")
            .map(|f| f.path.clone())
            .collect(),
        skipped_files: capture.skipped,
        capture_roots: plan.roots,
        delete_on_restore: plan.delete,
        moves_on_restore: plan.moves,
        directories: capture.dirs,
        files: capture.files,
    };
    if optional(file_at(history, "meta.json"))?.is_none() {
        atomic_json(
            history,
            "meta.json",
            &serde_json::json!({
                "schemaVersion": "0.2.0",
                "connectedFolderRoot": scope.path,
                "createdAt": summary.created_at
            }),
            false,
        )?;
    }
    let dir = ensure_dir_at(history, "checkpoints")?;
    let name = format!("{}.json", summary.checkpoint_id);
    atomic_json(&dir, &name, &cp, false)?;
    if plan.reason != "pre_delete" {
        prune_history(history, &summary.checkpoint_id);
    }
    Ok(SavedCheckpoint {
        checkpoint: summary,
        created: true,
        skipped_by_reason: skip_counts(&cp.skipped_files),
    })
}

fn prune_history(history: &OwnedFd, checkpoint: &str) {
    let result = child_dir(history, "checkpoints")
        .and_then(|dir| retention::prune(history, &dir, &format!("{checkpoint}.json")));
    if let Err(error) = result {
        eprintln!("AmpleFile could not prune History: {error}");
    }
}

pub fn save_checkpoint(
    state: &Path,
    folder: &ConnectedFolder,
    label: Option<&str>,
) -> io::Result<SavedCheckpoint> {
    full_checkpoint(state, folder, "manual", label)
}

pub fn start_turn_checkpoint(state: &Path, folder: &ConnectedFolder) -> io::Result<String> {
    Ok(start_turn_checkpoint_with_coverage(state, folder)?.checkpoint_id)
}

pub fn start_turn_checkpoint_with_coverage(
    state: &Path,
    folder: &ConnectedFolder,
) -> io::Result<TurnCheckpointCoverage> {
    let saved = full_checkpoint(state, folder, "pre_turn", Some("Before turn"))?;
    Ok(TurnCheckpointCoverage {
        checkpoint_id: saved.checkpoint.checkpoint_id,
        file_count: saved.checkpoint.file_count,
        skipped_file_count: saved.checkpoint.skipped_file_count,
        skipped_by_reason: saved.skipped_by_reason,
    })
}

pub fn finish_turn_checkpoint(
    state: &Path,
    folder: &ConnectedFolder,
    before: &str,
) -> io::Result<TurnFileChanges> {
    let after = full_checkpoint(state, folder, "post_turn", Some("After turn"))?
        .checkpoint
        .checkpoint_id;
    let mut files = checkpoint_file_delta(state, folder, before, &after, true)?;
    files.retain(|f| {
        f.path.encode_utf16().count() <= 2048
            && !f.path.contains('\\')
            && !f.path.chars().any(|c| c <= '\x1f' || c == '\x7f')
            && !f
                .path
                .split('/')
                .any(|s| s.eq_ignore_ascii_case(".amplefile") || s.eq_ignore_ascii_case(".pi"))
    });
    let truncated = files.len() > 64;
    files.truncate(64);
    Ok(TurnFileChanges {
        before_checkpoint_id: before.into(),
        after_checkpoint_id: after,
        files,
        truncated,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnFileChanges {
    pub before_checkpoint_id: String,
    pub after_checkpoint_id: String,
    pub files: Vec<ChangedFile>,
    pub truncated: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    pub hash_sha256: String,
    pub size_bytes: u64,
}

fn full_checkpoint(
    state: &Path,
    folder: &ConnectedFolder,
    reason: &'static str,
    label: Option<&str>,
) -> io::Result<SavedCheckpoint> {
    let started = SystemTime::now();
    let scope = Scope::new(state, folder, true)?;
    let history = scope.write_history()?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let mut walker = Walker {
        scope: &scope,
        history: &history,
        configured: configured_rules(scope.folder_state.as_ref()
            .ok_or_else(|| invalid("History is unavailable for this Connected Folder."))?, &scope.path)?,
        git: Vec::new(),
        capture: Capture::default(),
        cache: capture_cache::Cache::open(&scope, &history, started),
    };
    walker.visit(&scope.root, Path::new(""))?;
    let result = persist(
        &scope,
        &history,
        walker.capture,
        Plan {
            moves: vec![],
            kind: "full",
            reason,
            label,
            roots: vec![],
            delete: vec![],
        },
    )?;
    if let Some(cache) = walker.cache {
        cache.save(&history);
    }
    Ok(result)
}

#[path = "history_capture_cache.rs"]
mod capture_cache;

/// Callers hold the application's active-work reservation until this returns.
/// The registry read lease also prevents a nested registration from appearing
/// between the ownership check and the effect.
pub fn restore_file_version(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    hash: &str,
) -> io::Result<RestoredFile> {
    let scope = Scope::new(state, folder, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No History."))?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let text = relative(path)?;
    let (parent, name) = scope.parent(path)?;
    let (mut source, from_deletion) = verified(&history, text, hash)?;
    let current = optional(file_at(&parent, &name))?;
    let mut capture = Capture::default();
    let (before, previous, roots, delete) = if current.is_some() {
        let (record, info) = capture_file(&history, &parent, &name, text)?;
        let previous = record.hash_sha256.clone();
        capture.files.push(record);
        (Some(info), Some(previous), vec![text.into()], vec![])
    } else {
        (None, None, vec![], vec![text.into()])
    };
    let safety = persist(
        &scope,
        &history,
        capture,
        Plan {
            moves: vec![],
            kind: "targeted",
            reason: "pre_file_restore",
            label: Some(&format!("Before restoring {text}")),
            roots,
            delete,
        },
    )?;
    // Stage verified bytes privately; recheck target identity after copying.
    // renameat replaces one name only: a hardlinked original remains intact
    // everywhere else it was linked, as in the shipped atomic restore.
    atomic_file(&parent, &name, before.is_some(), |temp| {
        source.seek(SeekFrom::Start(0))?;
        let mut copied = Sha256::new();
        let mut reader = BufReader::new(&mut source);
        use std::io::{BufRead, Write};
        loop {
            let chunk = reader.fill_buf()?;
            if chunk.is_empty() {
                break;
            }
            temp.write_all(chunk)?;
            copied.update(chunk);
            let n = chunk.len();
            reader.consume(n);
        }
        if format!("{:x}", copied.finalize()) != hash {
            return Err(invalid("The History object changed during restore."));
        }
        if let Some(original) = before.as_ref() {
            // Preserve ordinary permission bits; a restored version makes no
            // file set-user-ID or set-group-ID.
            if !from_deletion {
                temp.set_permissions(std::fs::Permissions::from_mode(original.mode() & 0o777))?;
            }
            if !same(original, &file_at(&parent, &name)?.metadata()?) {
                return Err(invalid("The selected file changed during restore."));
            }
        }
        scope.verify_root()?;
        let (now, _) = scope.parent(path)?;
        let same_dir = |a: &OwnedFd, b: &OwnedFd| -> io::Result<bool> {
            let a = fs::fstat(a)?;
            let b = fs::fstat(b)?;
            Ok(a.st_dev == b.st_dev && a.st_ino == b.st_ino)
        };
        if !same_dir(&now, &parent)? || !same_dir(&scope.root, &root_dir(&folder.root)?)? {
            return Err(invalid("The destination folder changed during restore."));
        }
        Ok(())
    })?;
    Ok(RestoredFile {
        restored: true,
        path: text.into(),
        hash_sha256: hash.into(),
        previous_hash_sha256: previous,
        safety_checkpoint_id: safety.checkpoint.checkpoint_id,
    })
}

/// Files newly present in the after snapshot. Never infer creation from a
/// path omitted in an uncovered area of the before snapshot.
pub fn checkpoint_created_files(
    state: &Path,
    folder: &ConnectedFolder,
    before: &str,
    after: &str,
) -> io::Result<Vec<PathBuf>> {
    checkpoint_delta(state, folder, before, after, false)
}
pub fn checkpoint_changed_files(
    state: &Path,
    folder: &ConnectedFolder,
    before: &str,
    after: &str,
) -> io::Result<Vec<PathBuf>> {
    checkpoint_delta(state, folder, before, after, true)
}
fn checkpoint_delta(
    state: &Path,
    folder: &ConnectedFolder,
    before: &str,
    after: &str,
    include_edits: bool,
) -> io::Result<Vec<PathBuf>> {
    Ok(
        checkpoint_file_delta(state, folder, before, after, include_edits)?
            .into_iter()
            .map(|f| PathBuf::from(f.path))
            .collect(),
    )
}
fn checkpoint_file_delta(
    state: &Path,
    folder: &ConnectedFolder,
    before: &str,
    after: &str,
    include_edits: bool,
) -> io::Result<Vec<ChangedFile>> {
    let scope = Scope::new(state, folder, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No History."))?;
    let summaries = checkpoints(&history)?;
    let get = |id: &str| {
        summaries
            .iter()
            .find(|cp| cp.summary.checkpoint_id == id && cp.summary.scope == "full")
            .ok_or_else(|| invalid("Choose a full checkpoint in this Connected Folder."))
    };
    let before = get(before)?;
    let after = get(after)?;
    let restored = restored_during(&summaries, before, after);
    let prior: std::collections::HashMap<_, _> = before
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.hash_sha256.as_str()))
        .collect();
    let mut changed = Vec::new();
    for file in &after.files {
        let path = Path::new(&file.path);
        if restored.iter().any(|root| path.starts_with(root)) {
            continue;
        }
        relative(path)?;
        scope.check_read_path(path)?;
        if !valid_hash(&file.hash_sha256) {
            return Err(invalid("Damaged History checkpoint."));
        }
        if let Some(item) = before
            .skipped_files
            .iter()
            .find(|i| path.starts_with(&i.path))
        {
            let modified = DateTime::parse_from_rfc3339(&file.modified_at);
            let began = DateTime::parse_from_rfc3339(&before.summary.created_at);
            if item.reason != "not_downloaded"
                || !include_edits
                || (item.size_bytes == file.size_bytes
                    && matches!((modified,began),(Ok(m),Ok(b)) if m < b))
            {
                continue;
            }
        }
        if prior
            .get(file.path.as_str())
            .is_none_or(|hash| include_edits && **hash != file.hash_sha256)
        {
            changed.push(ChangedFile {
                path: file.path.clone(),
                hash_sha256: file.hash_sha256.clone(),
                size_bytes: file.size_bytes,
            });
        }
    }
    changed.sort_by(|a, b| a.path.cmp(&b.path));
    changed.dedup_by(|a, b| a.path == b.path);
    Ok(changed)
}

#[path = "smart_search.rs"]
mod smart_search;
pub use smart_search::{
    AcrossRecallResult, INDEX_ATTENTION_PAGE_SIZE, IndexAttention, IndexPhase, IndexProgress,
    RecallGroup, RecallHit, RecallOptions, RecallResult, SmartSearchService, SmartSearchStatus,
    folder_suggestion_context, order_across_hits, refresh_smart_search, related_files,
    set_smart_search_enabled, smart_search, smart_search_attention, smart_search_everywhere,
    smart_search_scoped, smart_search_status,
};

#[path = "recents.rs"]
mod recents;
pub use recents::list_recents;

#[path = "review.rs"]
mod review;
pub use review::{
    HistoryRange, checkpoint_skipped_reasons, compare_history_file, read_history_file,
};

pub use entries::{
    ConflictChoice, ConflictItemSummary, ConflictPolicy, InsideChoice, InterruptedTransfer,
    TransferAnswer, TransferConflict, TransferReview, execute_transfer, recover_pending_transfers,
    review_transfer, transfer_settled_folders,
};

pub use entries::{
    ArchiveReview, FileOperation, FileOperationStatus, PreparedArchive, prepare_compress,
    prepare_extract, review_extract,
};

pub use entries::recover_archive_work;

pub use smart_search::{
    SmartSearchMode, configure_smart_search, set_smart_search_master, smart_search_master_enabled,
};
