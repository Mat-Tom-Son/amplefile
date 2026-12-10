//! Browse, verify and restore the saved versions of one ordinary file.
use super::*;
use crate::error::HistoryProblem;
use std::io::SeekFrom;

fn versions(history: &OwnedFd, path: &str) -> crate::CoreResult<Vec<FileVersion>> {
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
) -> crate::CoreResult<Option<String>> {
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
        Some(history) => versions(&history, path).map_err(std::io::Error::from),
        None => Ok(Vec::new()),
    }
}
fn verified(history: &OwnedFd, path: &str, hash: &str) -> crate::CoreResult<(File, bool)> {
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
        return Err(invalid("The stored file does not match its History digest.").into());
    }
    file.rewind()?;
    Ok((file, from_deletion || versions.any(|(_, deleted)| deleted)))
}
pub fn read_file_version(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    hash: &str,
) -> crate::CoreResult<File> {
    let scope = Scope::new(state, folder, false)?;
    let path = relative(path)?;
    scope.check_read_path(Path::new(path))?;
    let history = scope
        .history(false)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No History."))?;
    verified(&history, path, hash).map(|(file, _)| file)
}

pub fn restore_file_version(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    hash: &str,
) -> crate::CoreResult<RestoredFile> {
    let unavailable = || {
        io::Error::new(
            io::ErrorKind::NotFound,
            "This version is unavailable for the selected file. Refresh Version History and choose a listed version.",
        )
    };
    let scope = Scope::new(state, folder, false)?;
    let history = scope.history(false)?.ok_or_else(unavailable)?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let text = relative(path)?;
    let (parent, name) = scope.parent(path)?;
    let (mut source, from_deletion) = verified(&history, text, hash).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            unavailable().into()
        } else {
            error
        }
    })?;
    if fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)
        .is_ok_and(|stat| DiskType::from_raw_mode(stat.st_mode) == DiskType::Directory)
    {
        return Err(HistoryProblem::RestoreFileOverFolder(text.to_owned()).into());
    }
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
