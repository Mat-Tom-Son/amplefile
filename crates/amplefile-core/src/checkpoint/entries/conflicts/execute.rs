//! Transfer coordination, receipt settlement and completion of direct and staged moves.

use super::super::{transfer::Endpoint, *};
use super::{
    ConflictPolicy, DepartureJournal, FileOperation, TransferAnswer, TransferReview, history::*,
    pins::*, plan::*, review_transfer, staging::Staged,
};
use serde_json::json;
use std::ffi::CString;

pub(super) fn sync_move(
    source: (&Path, &OwnedFd),
    destination: (&Path, &OwnedFd),
    answer: &mut TransferAnswer,
) {
    for (path, directory) in [source, destination] {
        if let Err(error) = fs::fsync(directory) {
            answer.warn_after_effect(
                path,
                "Could not sync the folder after moving the item",
                error.into(),
            );
        }
    }
}

pub fn execute_transfer(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    receipt: &str,
    dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    execute(state, review, policy, receipt, None, None, dispose_plain)
}

pub fn execute_transfer_with_progress(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    receipt: &str,
    progress: &FileOperation,
    dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    execute(
        state,
        review,
        policy,
        receipt,
        None,
        Some(progress),
        dispose_plain,
    )
}
pub(super) fn execute(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    receipt: &str,
    generated: Option<&str>,
    progress: Option<&FileOperation>,
    dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    execute_transfer_plan(
        state,
        review,
        policy,
        Execution {
            receipt,
            generated,
            progress,
            departures: None,
        },
        dispose_plain,
    )
}

pub fn execute_receipted_transfer(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    receipt: &str,
    progress: &FileOperation,
    departures: &mut dyn DepartureJournal,
    dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    execute_transfer_plan(
        state,
        review,
        policy,
        Execution {
            receipt,
            generated: None,
            progress: Some(progress),
            departures: Some(departures),
        },
        dispose_plain,
    )
}

struct Execution<'a> {
    receipt: &'a str,
    generated: Option<&'a str>,
    progress: Option<&'a FileOperation>,
    departures: Option<&'a mut dyn DepartureJournal>,
}

fn execute_transfer_plan(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
    Execution {
        receipt,
        generated,
        progress,
        mut departures,
    }: Execution<'_>,
    mut dispose_plain: impl FnMut(&Path, u64, u64) -> io::Result<String>,
) -> crate::CoreResult<TransferAnswer> {
    let lease = root_dir(state)?;
    fs::flock(&lease, FlockOperation::LockShared)?;
    let live = review_transfer(state, &review.sources, &review.destination, review.cut)?;
    if live.token != review.token {
        return Err(invalid(
            "The selected files or destination changed. Review the transfer again.",
        )
        .into());
    }
    let reg = Registry::load(state)?;
    let (plan, cut) = plan_transfer(state, &reg, &live, policy)?;
    let Placement {
        mut units,
        merged,
        skipped,
        ..
    } = plan;
    if generated.is_some() {
        for unit in &mut units {
            unit.source_owner = None;
        }
    }
    if generated.is_some() && units.iter().any(|u| !u.same_mount) {
        return Err(invalid("A mounted folder prevents safe archive placement.").into());
    }
    let mut answer = TransferAnswer {
        mode: generated
            .unwrap_or(if cut { "move" } else { "copy" })
            .into(),
        copied_instead: generated.is_none() && live.cut && !cut,
        skipped,
        ..Default::default()
    };
    if units.is_empty() && merged.is_empty() {
        return Ok(answer);
    }
    if let Some(progress) = progress {
        let total_bytes = units.iter().try_fold(0u64, |total, unit| {
            if cut && unit.same_mount || unit.source_pin.kind() == "link" {
                Some(total)
            } else if unit.source_pin.kind() == "file" {
                total.checked_add(unit.source_pin.len as u64)
            } else {
                None
            }
        });
        progress.update(|status| {
            status.stage = if cut { "moving" } else { "copying" }.into();
            status.total_items = Some(units.len() as u64);
            status.total_bytes = total_bytes;
            status.current = units.first().map(|unit| transfer_name(&unit.source));
        })?;
    }
    if cut && generated.is_none() {
        capture_departures(
            state,
            &reg,
            units.iter().filter(|unit| !unit.release_after_copy()),
            &mut answer,
        )?;
    }
    // Most desktop moves are a rename on one mount. Preserve the original
    // inode atomically, with no staging, byte walk or recovery journal.
    if cut && units.iter().all(|u| u.existing.is_none() && u.same_mount) {
        let mut arrivals = Vec::new();
        for (index, u) in units.iter().enumerate() {
            let mut child = None;
            let result = (|| -> io::Result<PathBuf> {
                begin_unit(progress, index, &u.source)?;
                child = u.begin_departure(&mut departures)?;
                let source = Endpoint::new(state, &reg, &u.source, true)?;
                let to = Endpoint::new(state, &reg, &u.target, false)?;
                source.check()?;
                to.check()?;
                check_dir(&source.dir, u.source_parent)?;
                check_dir(&to.dir, u.target_parent)?;
                u.source_pin.same_entry(&source.dir, &source.name)?;
                let base = to.name.to_str().map_err(io::Error::other)?;
                for _ in 0..128 {
                    let available = fresh_name(&to.dir, &HashSet::new(), base)?;
                    source.check()?;
                    to.check()?;
                    u.source_pin.same_entry(&source.dir, &source.name)?;
                    let name = CString::new(available.as_str())?;
                    match rename_exclusive(state, &source.dir, &source.name, &to.dir, &name, || {
                        source.check()?;
                        to.check()?;
                        u.source_pin
                            .same_entry(&source.dir, &source.name)
                            .map_err(Into::into)
                    }) {
                        Ok(()) => {
                            let path = to
                                .path
                                .parent()
                                .ok_or_else(|| invalid("Invalid transfer destination parent."))?
                                .join(available);
                            arrivals.push(Arrival::from_unit(u, &path, true));
                            answer.written.push(path.clone());
                            answer.moves.push(json!({"from":u.source,"to":path}));
                            sync_move((&u.source, &source.dir), (&path, &to.dir), &mut answer);
                            return Ok(path);
                        }
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                        Err(e) => return Err(e.into()),
                    }
                }
                Err(invalid("The destination kept changing."))
            })();
            let result =
                result.map(|_| {
                    let mut data = u.departure_data();
                    if let Some(point) = answer.restore_points.iter().find(|point| {
                        point["connectedFolderId"].as_str() == u.source_owner.as_deref()
                    }) {
                        data["safetyCheckpointId"] = point["checkpointId"].clone();
                    }
                    data
                });
            if let Err(e) =
                answer.settle_departure(&mut departures, child.as_deref(), &u.source, result)
            {
                answer.partial = true;
                answer
                    .failed
                    .get_or_insert_with(|| json!({"path":u.source,"error":e.to_string()}));
                if child.is_none() || progress.is_some_and(|progress| progress.status().stopping) {
                    break;
                }
            }
        }
        finish_direct_move(state, &reg, &arrivals, merged, progress, &mut answer);
        return Ok(answer);
    }
    let mut staged = Vec::new();
    for (index, unit) in units.into_iter().enumerate() {
        let path = unit.source.clone();
        let mut child = None;
        let ready = begin_unit(progress, index, &path).and_then(|()| {
            if cut {
                child = unit.begin_departure(&mut departures)?;
            }
            Staged::make(
                state,
                &reg,
                unit,
                cut,
                child.as_deref().unwrap_or(receipt),
                generated.is_some(),
                progress,
            )
        });
        match ready {
            Ok(mut v) => {
                v.departure_receipt = child;
                staged.push(v);
            }
            Err(e) => {
                let result = answer.settle_departure(
                    &mut departures,
                    child.as_deref(),
                    &path,
                    Err(e.into()),
                );
                if let Err(e) = result {
                    answer.failed = Some(json!({"path":path,"error":e.to_string()}));
                }
                break;
            }
        }
    }
    if publish_staged(
        state,
        &reg,
        (receipt, &mut departures),
        progress,
        &mut staged,
        &mut dispose_plain,
        &mut answer,
    ) && let Err(e) = finish_merges(state, &reg, merged, cut, &mut answer)
    {
        answer.partial = true;
        answer.failed = Some(json!({"error":e.to_string()}));
    }
    for item in &mut staged {
        let Some(child) = &item.departure_receipt else {
            continue;
        };
        let result = if let Some(data) = item.departure_result.take() {
            Ok(data)
        } else if item.placed && item.moved.as_ref().is_some_and(|m| m.original_removed) {
            Ok(item.unit.departure_data())
        } else {
            let reason = answer
                .failed
                .as_ref()
                .and_then(|failed| failed["error"].as_str())
                .or_else(|| item.moved.as_ref().and_then(|m| m.note.as_deref()))
                .unwrap_or("The original could not be moved.");
            Err(io::Error::other(reason))
        };
        if let Err(error) =
            answer.settle_departure(&mut departures, Some(child), &item.unit.source, result)
        {
            answer.partial = true;
            answer
                .failed
                .get_or_insert_with(|| json!({"path":item.unit.source,"error":error.to_string()}));
        }
    }
    finish_arrivals(state, &reg, &staged_arrivals(&staged), &mut answer);
    Ok(answer)
}

fn finish_direct_move(
    state: &Path,
    registry: &Registry,
    arrivals: &[Arrival],
    merged: Vec<(PathBuf, PathBuf, Pin)>,
    progress: Option<&FileOperation>,
    answer: &mut TransferAnswer,
) {
    if answer.failed.is_none() {
        // The last rename has landed. A late Stop cannot undo those effects
        // or bypass cleanup of the merged source folders.
        if let Some(progress) = progress {
            progress.finish_completed_items(arrivals.len());
        }
        if let Err(error) = finish_merges(state, registry, merged, true, answer) {
            answer.partial = true;
            answer.failed = Some(json!({"error":error.to_string()}));
        }
    }
    finish_arrivals(state, registry, arrivals, answer);
}

fn publish_staged(
    state: &Path,
    reg: &Registry,
    (receipt, journal): (&str, &mut Option<&mut dyn DepartureJournal>),
    progress: Option<&FileOperation>,
    staged: &mut [Staged],
    dispose_plain: &mut impl FnMut(&Path, u64, u64) -> io::Result<String>,
    answer: &mut TransferAnswer,
) -> bool {
    if answer.failed.is_none() {
        // Complete every copy and verify every prior occupant before disposing of any replacement.
        for s in staged.iter() {
            if let Some(pin) = s.unit.existing {
                let result = Endpoint::new(state, reg, &s.unit.target, true).and_then(|e| {
                    e.check()?;
                    check_dir(&e.dir, s.unit.target_parent)?;
                    if s.unit.target_tree.as_ref() != Some(&fingerprint(&e.dir, &e.name)?) {
                        return Err(
                            invalid("The item being replaced changed during staging.").into()
                        );
                    }
                    pin.same_entry(&e.dir, &e.name)
                });
                if let Err(e) = result {
                    answer.failed = Some(json!({"path":s.unit.target,"error":e.to_string()}));
                    break;
                }
            }
        }
    }
    if answer.failed.is_none()
        && let Some(progress) = progress
        && let Err(error) = progress.update(|status| {
            status.stage = "finishing".into();
            status.items_done = staged.len() as u64;
        })
    {
        answer.failed = Some(json!({"error":error.to_string()}));
    }
    if answer.failed.is_none() {
        staged.sort_by_key(|s| s.unit.existing.is_some());
        for s in staged.iter_mut() {
            if let Err(e) = s.commit(state, reg, receipt, journal, dispose_plain, answer) {
                answer.failed = Some(json!({"path":s.unit.target,"error":e.to_string()}));
                break;
            }
        }
    }
    if answer.failed.is_some() {
        for s in staged.iter_mut().rev().filter(|s| !s.placed) {
            if s.put_back(state, reg).is_err() {
                s.stage.preserve = true;
                answer.left_in_target.push(s.path.clone());
            }
        }
        answer.partial = true;
        return false;
    }
    true
}

fn transfer_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn begin_unit(progress: Option<&FileOperation>, done: usize, path: &Path) -> crate::CoreResult<()> {
    if let Some(progress) = progress {
        progress.update(|status| {
            status.items_done = done as u64;
            status.current = Some(transfer_name(path));
        })?;
    }
    Ok(())
}

fn finish_merges(
    state: &Path,
    reg: &Registry,
    merged: Vec<(PathBuf, PathBuf, Pin)>,
    cut: bool,
    answer: &mut TransferAnswer,
) -> crate::CoreResult<()> {
    for (source, target, pin) in merged.into_iter().rev() {
        if cut {
            let ep = Endpoint::new(state, reg, &source, true)?;
            ep.check()?;
            if let Ok(now) = Pin::get(&ep.dir, &ep.name)
                && now.same(pin)
            {
                match fs::unlinkat(&ep.dir, ep.name.as_c_str(), AtFlags::REMOVEDIR) {
                    Ok(()) => {}
                    Err(rustix::io::Errno::NOTEMPTY) | Err(rustix::io::Errno::EXIST) => {}
                    Err(e) => {
                        answer.partial = true;
                        answer.failed = Some(json!({"path":source,"error":e.to_string()}));
                    }
                }
            }
        }
        answer.merged.push(target);
    }

    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
