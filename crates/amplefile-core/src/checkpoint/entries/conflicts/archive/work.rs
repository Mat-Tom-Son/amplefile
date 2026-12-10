//! Archive staging is disposable. Persist its exact identity before streaming
//! so a process exit cannot strand a multi-gigabyte partial archive.
use super::*;

const STORE: &str = "native-archive-work";
#[derive(Serialize, Deserialize)]
struct Note {
    parent: PathBuf,
    parent_id: (u64, u64),
    stage_id: (u64, u64),
}
pub(in super::super) fn archive_stage(
    state: &Path,
    base: &Path,
    dir: &OwnedFd,
) -> crate::CoreResult<Stage> {
    let store = ensure_dir_at(&root_dir(state)?, STORE)?;
    let mut stage = Stage::new(dir)?;
    fs::flock(&stage.dir, FlockOperation::LockExclusive)?;
    let record = format!("{}.json", stage.name);
    let note = Note {
        parent: base.into(),
        parent_id: dir_pin(dir)?,
        stage_id: dir_pin(&stage.dir)?,
    };
    fs::fsync(dir)?;
    atomic_json(&store, &record, &note, false)?;
    stage.cleanup_note = Some((store, record));
    Ok(stage)
}
fn discard_checked(parent: &OwnedFd, work: &OwnedFd, n: &str) -> crate::CoreResult<()> {
    let pinned = dir_pin(work)?;
    if dir_pin(&child_dir(parent, n)?)? != pinned {
        return Err(invalid("An archive's working directory changed.").into());
    }
    clear_stage(work)?;
    if dir_pin(&child_dir(parent, n)?)? != pinned {
        return Err(invalid("An archive's working directory changed.").into());
    }
    fs::unlinkat(parent, n, AtFlags::REMOVEDIR)?;
    fs::fsync(parent)?;
    Ok(())
}
/// Called by the host after acquiring its single-process lock. Offline media
/// and replaced paths retain their notes. No action or archive is replayed.
pub fn recover_archive_work(state: &Path) -> crate::CoreResult<usize> {
    let Some(store) = optional(child_dir(&root_dir(state)?, STORE))? else {
        return Ok(0);
    };
    let mut removed = 0;
    for record in filenames(&store)? {
        let Some(n) = record.strip_suffix(".json") else {
            continue;
        };
        if n.strip_prefix(".amplefile-copy-")
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .is_none()
        {
            continue;
        }
        let Ok(note) = json_at::<Note>(&store, &record, 64 * 1024) else {
            continue;
        };
        if !note.parent.is_absolute() {
            continue;
        }
        let Ok(dir) = crate::portable::root_dir_no_link(&note.parent) else {
            continue;
        };
        if dir_pin(&dir)? != note.parent_id {
            continue;
        }
        let work = match child_dir(&dir, n) {
            Ok(fd) => Some(fd),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => continue,
        };
        if let Some(work) = work {
            if dir_pin(&work)? != note.stage_id
                || fs::flock(&work, FlockOperation::NonBlockingLockExclusive).is_err()
            {
                continue;
            }
            if discard_checked(&dir, &work, n).is_err() {
                continue;
            }
            removed += 1;
        }
        fs::unlinkat(&store, record.as_str(), AtFlags::empty())?;
    }
    fs::fsync(&store)?;
    Ok(removed)
}
