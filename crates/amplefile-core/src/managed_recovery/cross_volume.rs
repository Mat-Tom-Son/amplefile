//! Publish and verify the cross-volume copy before retiring the original.
use super::*;

pub(super) struct TransferEndpoints<'a> {
    pub(super) from: &'a OwnedFd,
    pub(super) source: &'a str,
    pub(super) source_parent: &'a Path,
    pub(super) to: &'a OwnedFd,
    pub(super) dest: &'a str,
}

pub(super) fn transfer_folder(
    locks: &TransferLocks<'_>,
    endpoints: TransferEndpoints<'_>,
    workspace: &OwnedFd,
    change: &Change,
    verify_release: impl FnOnce(&dyn Fn() -> io::Result<VerifiedPair>) -> io::Result<VerifiedPair>,
    recheck_scope: impl Fn() -> io::Result<()>,
) -> crate::CoreResult<Option<Retained>> {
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
        #[cfg(test)]
        step(Step::BeforePublish)?;
        check_original(source, &source_c)?;
        let stage = checked_stage(workspace, copy)?
            .ok_or_else(|| invalid("The verified folder copy is missing."))?;
        if fingerprint(&stage, &dest_c)? != copy.copy_stamp {
            return Err(invalid("The staged folder copy changed.").into());
        }
        transfer(&stage, dest, to, dest, &copy.root)?;
        #[cfg(test)]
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
            #[cfg(test)]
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
                    #[cfg(test)]
                    step(Step::Discarded)?;
                    Ok(())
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
) -> crate::CoreResult<String> {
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

pub(super) fn checked_stage(
    workspace: &OwnedFd,
    copy: &CrossCopy,
) -> crate::CoreResult<Option<OwnedFd>> {
    if !copy
        .stage_name
        .strip_prefix(".amplefile-copy-")
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
    {
        return Err(invalid("The saved folder copy has an invalid staging location.").into());
    }
    let stage = optional(child_dir(workspace, &copy.stage_name))?;
    if let Some(stage) = &stage
        && pin(stage)? != copy.stage
    {
        return Err(invalid("The saved folder copy’s staging location changed.").into());
    }
    Ok(stage)
}

pub(super) fn clean_copy_stage(workspace: &OwnedFd, copy: &CrossCopy) -> crate::CoreResult<()> {
    if let Some(stage) = checked_stage(workspace, copy)? {
        clear_stage(&stage)?;
        if checked_stage(workspace, copy)?.is_some() {
            remove_if_present(workspace, &copy.stage_name, AtFlags::REMOVEDIR)?;
            fs::fsync(workspace)?;
        }
    }
    Ok(())
}
