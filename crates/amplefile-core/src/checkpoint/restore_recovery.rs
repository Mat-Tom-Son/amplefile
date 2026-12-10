use super::{entries::Stage, recovery::archive_restore_stage};
use crate::{ConnectedFolder, connect::state_key, portable::*};
use rustix::fs::{self, AtFlags};
use std::{os::fd::OwnedFd, path::Path};

const STAGING: &str = "restore-staging";
const OWNER: &str = "restore-owner.json";

pub(super) fn mark(stage: &Stage, folder_id: &str) -> crate::CoreResult<()> {
    atomic_json(&stage.dir, OWNER, &folder_id, false)?;
    stage.sync_parent()
}

fn is_stage(name: &str) -> bool {
    name.strip_prefix(".amplefile-copy-")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
}

fn archive(
    state: &Path,
    folder: &ConnectedFolder,
    parent: &OwnedFd,
    name: &str,
) -> crate::CoreResult<()> {
    let stage = child_dir(parent, name)?;
    if !same_mount(parent, &stage)? {
        return Err(invalid("History restore staging is on a different mount.").into());
    }
    match fs::unlinkat(parent, name, AtFlags::REMOVEDIR) {
        Ok(()) => Ok(fs::fsync(parent)?),
        Err(rustix::io::Errno::NOTEMPTY | rustix::io::Errno::EXIST) => {
            archive_restore_stage(state, folder, parent, name)
        }
        Err(error) => Err(error.into()),
    }
}

// The exclusive profile lease excludes live restores. Remove the staging
// directory with rmdir so disconnect's recursive cleanup can never reach
// unrecognized or unarchived originals, including stages from older builds.
pub(crate) fn recover_cache(
    state: &Path,
    folder: &ConnectedFolder,
    cache: &OwnedFd,
) -> crate::CoreResult<()> {
    let Some(history) = optional(child_dir(cache, "history"))? else {
        return Ok(());
    };
    let Some(parent) = optional(child_dir(&history, STAGING))? else {
        return Ok(());
    };
    if !same_mount(cache, &parent)? {
        return Err(invalid("History restore staging is on a different mount.").into());
    }
    for name in filenames(&parent)?.into_iter().filter(|n| is_stage(n)) {
        archive(state, folder, &parent, &name)?;
    }
    fs::unlinkat(&history, STAGING, AtFlags::REMOVEDIR)?;
    fs::fsync(&history)?;
    Ok(())
}

// When History lives on another volume, the stage stays on the content mount.
// Only stages bearing the portable identity belong to restore recovery.
pub(crate) fn recover_content(state: &Path, folder: &ConnectedFolder) -> crate::CoreResult<()> {
    let Some(root) = optional(root_dir_no_link(&folder.root))? else {
        return Ok(());
    };
    for name in filenames(&root)?.into_iter().filter(|n| is_stage(n)) {
        let Ok(stage) = child_dir(&root, &name) else {
            continue;
        };
        if same_mount(&root, &stage)?
            && json_at::<String>(&stage, OWNER, 1024).is_ok_and(|id| id == folder.id)
        {
            crate::registrations::pinned(folder)?;
            archive(state, folder, &root, &name)?;
        }
    }
    Ok(())
}

pub(crate) fn recover(
    state: &Path,
    lease: &OwnedFd,
    folder: &ConnectedFolder,
) -> crate::CoreResult<()> {
    let cache = optional(child_dir(lease, "state").and_then(|s| {
        child_dir(&s, "connected-folders").and_then(|b| child_dir(&b, &state_key(&folder.root)))
    }))?;
    let cache_result = cache.map_or(Ok(()), |cache| recover_cache(state, folder, &cache));
    let content_result = recover_content(state, folder);
    cache_result.and(content_result)
}

#[cfg(test)]
const FIXTURE: &str = "AMPLEFILE_RESTORE_CRASH_FIXTURE";
#[cfg(test)]
pub(super) fn crash_after_withdrawal() {
    if std::env::var_os(FIXTURE).is_some() {
        std::process::exit(93);
    }
}

#[cfg(test)]
mod tests;
