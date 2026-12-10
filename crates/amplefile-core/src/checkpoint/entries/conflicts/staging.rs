//! Reversible staging, replacement, publication and cross-volume source release.

use super::super::recovery::DeletionVerification;
use super::super::{transfer::Endpoint, *};
use super::{
    DepartureJournal, FileOperation, TransferAnswer, archive, pins::*, plan::Unit,
    recovery_notes::Note,
};
use crate::DeletedEntry;
use serde_json::{Value, json};
use std::ffi::CString;

pub(super) struct Staged {
    pub(super) unit: Unit,
    pub(super) stage: Stage,
    pub(super) path: PathBuf,
    stamp: Vec<u8>,
    pub(super) moved: Option<transfer::Transfer>,
    deferred_departure: Option<Vec<u8>>,
    pub(super) released: bool,
    pub(super) departure_receipt: Option<String>,
    pub(super) departure_result: Option<Value>,
    pub(super) placed: bool,
    journal: Option<Note>,
    pub(super) landed: Option<PathBuf>,
}
impl Staged {
    pub(super) fn make(
        state: &Path,
        reg: &Registry,
        unit: Unit,
        cut: bool,
        receipt: &str,
        generated: bool,
        progress: Option<&FileOperation>,
    ) -> crate::CoreResult<Self> {
        let src = Endpoint::new(state, reg, &unit.source, cut)?;
        let dest = Endpoint::new(state, reg, &unit.target, unit.existing.is_some())?;
        let check = || {
            src.check()?;
            dest.check()?;
            check_dir(&src.dir, unit.source_parent)?;
            check_dir(&dest.dir, unit.target_parent)?;
            unit.source_pin
                .same_entry(&src.dir, &src.name)
                .map_err(io::Error::from)
        };
        check()?;
        let mut stage = if generated {
            archive::archive_stage(
                state,
                dest.path
                    .parent()
                    .ok_or_else(|| invalid("Invalid transfer destination parent."))?,
                &dest.dir,
            )?
        } else {
            Stage::new(&dest.dir)?
        };
        let path = dest
            .path
            .parent()
            .ok_or_else(|| invalid("Invalid transfer destination parent."))?
            .join(&stage.name)
            .join("item");
        let mut journal = if cut && !generated {
            Some(Note::begin(state, &unit, &src, &dest, &stage, receipt)?)
        } else {
            None
        };
        let mut deferred_departure = None;
        let moved = if cut && unit.release_after_copy() {
            let copy = transfer::prepare_verified_copy_with_progress(
                &src.dir, &src.name, &stage.dir, c"item", progress, false,
            );
            let (source_stamp, copy_stamp) = match copy {
                Ok(stamps) => stamps,
                Err(error) => {
                    if let Some(note) = &journal {
                        note.finish()?;
                    }
                    return Err(error);
                }
            };
            check()?;
            if let Some(note) = &mut journal {
                note.copied(&copy_stamp)?;
            }
            deferred_departure = Some(source_stamp);
            None
        } else if cut {
            stage.preserve = true;
            match transfer::move_witnessed(
                state,
                (&src.dir, &src.name),
                (&stage.dir, c"item"),
                check,
                || {
                    src.check()?;
                    dest.check().map_err(Into::into)
                },
                (progress, false, |side, stamp| match &mut journal {
                    Some(note) => note.cross(side, stamp).map_err(Into::into),
                    None => Err(invalid("The archive cannot be placed across a mount.")),
                }),
            ) {
                Ok(v) => Some(v),
                Err(err) => {
                    if child_pin(&stage.dir, c"item")?.is_some() {
                        return Err(crate::CoreError::failure(format!(
                            "{err}. The staged material was preserved at {}.",
                            path.display()
                        )));
                    }
                    stage.preserve = false;
                    if let Some(note) = &journal {
                        note.finish()?
                    }
                    return Err(err);
                }
            }
        } else {
            let pin = fs::fstat(&dest.dir)?;
            let policy = CopyPolicy {
                source_owner: src.scope.as_ref(),
                allow_top_link: true,
                preserve_whole_tree: false,
                preserve_attributes: false,
                destination: (crate::portable::device(&pin), pin.st_ino),
                progress,
            };
            copy_tree(&policy, &src.dir, &src.name, &stage.dir, c"item", 0)?;
            check()?;
            None
        };
        let stamp =
            fingerprint(&stage.dir, c"item").map_err(|e| crate::error::StagedItemError {
                source: e,
                path: path.clone(),
            })?;
        Ok(Self {
            unit,
            stage,
            path,
            stamp,
            moved,
            deferred_departure,
            released: false,
            departure_receipt: None,
            departure_result: None,
            placed: false,
            journal,
            landed: None,
        })
    }
    pub(super) fn put_back(&mut self, state: &Path, reg: &Registry) -> crate::CoreResult<()> {
        if self.placed {
            return Ok(());
        }
        if fingerprint(&self.stage.dir, c"item")? != self.stamp {
            self.stage.preserve = true;
            return Err(invalid("A staged item changed during rollback.").into());
        }
        if let Some(e) = &self.moved {
            if !e.original_removed {
                // A partially removed original still needs the complete staged copy.
                if e.partly_removed {
                    self.stage.preserve = true;
                    return Err(
                        invalid("The staged copy preserves a partly removed source.").into(),
                    );
                }
                self.stage.preserve = false;
                if let Some(note) = &self.journal {
                    note.finish()?
                }
                return Ok(());
            }
            let src = Endpoint::new(state, reg, &self.unit.source, true)?;
            let dest = Endpoint::new(state, reg, &self.unit.target, false)?;
            let check = || {
                src.check()?;
                dest.check()?;
                check_dir(&src.dir, self.unit.source_parent)?;
                check_dir(&dest.dir, self.unit.target_parent)?;
                if fingerprint(&self.stage.dir, c"item")? != self.stamp {
                    return Err(invalid("The staged item changed."));
                }
                Ok(())
            };
            let back = move_checked(
                state,
                &self.stage.dir,
                c"item",
                &src.dir,
                &src.name,
                check,
                || {
                    src.check()?;
                    dest.check().map_err(Into::into)
                },
            )?;
            if !back.original_removed {
                return Err(invalid("The staged copy is still needed.").into());
            }
        }
        self.stage.preserve = false;
        if let Some(note) = &self.journal {
            note.finish()?;
        }
        Ok(())
    }
    pub(super) fn commit(
        &mut self,
        state: &Path,
        reg: &Registry,
        receipt: &str,
        journal: &mut Option<&mut dyn DepartureJournal>,
        dispose: &mut impl FnMut(&Path, u64, u64) -> io::Result<String>,
        answer: &mut TransferAnswer,
    ) -> crate::CoreResult<()> {
        let dest = Endpoint::new(state, reg, &self.unit.target, self.unit.existing.is_some())?;
        dest.check()?;
        if fingerprint(&self.stage.dir, c"item")? != self.stamp {
            return Err(invalid("A staged item changed before it could be placed.").into());
        }
        check_dir(&dest.dir, self.unit.target_parent)?;
        if let Some(pin) = self.unit.existing {
            if self.unit.target_tree.as_ref() != Some(&fingerprint(&dest.dir, &dest.name)?) {
                return Err(invalid("The item being replaced changed during staging.").into());
            }
            pin.same_entry(&dest.dir, &dest.name)?;
            let record = if let Some(scope) = &dest.scope {
                let folder = reg.select(&scope.id)?;
                let relative = scope.physical_relative(&dest.path)?;
                let replacement = journal
                    .as_deref_mut()
                    .map(|journal| journal.begin(&dest.path, Some(&scope.id), None))
                    .transpose()?;
                let deleted = super::super::super::recovery::delete_pinned(
                    state,
                    folder,
                    relative,
                    replacement.as_deref().unwrap_or(receipt),
                    DeletionVerification {
                        pin: Some((pin.device, pin.inode, pin.ctime, pin.ctime_ns)),
                        ..Default::default()
                    },
                    || Ok(()),
                );
                let settlement = match &deleted {
                    Ok(row) if row.deleted => Ok(json!({
                        "connectedFolderId": scope.id,
                        "path": row.path,
                        "safetyCheckpointId": row.safety_checkpoint_id,
                        "recovery": row.recovery,
                    })),
                    Ok(_) => Err(invalid(
                        "The prior item was only partly moved to Recently Deleted.",
                    )),
                    Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
                };
                let settled = answer.settle_departure(
                    journal,
                    replacement.as_deref(),
                    &dest.path,
                    settlement,
                );
                let r = deleted?;
                let mut record = r.recovery;
                record["recovery"] = record["kind"].take();
                record["path"] = json!(&dest.path);
                record["checkpointId"] = json!(&r.safety_checkpoint_id);
                record["connectedFolderId"] = json!(&scope.id);
                if let Some(replacement) = replacement {
                    record["receiptId"] = json!(replacement);
                }
                answer.restore_points.push(
                    json!({"connectedFolderId":scope.id,"checkpointId":r.safety_checkpoint_id}),
                );
                if !r.deleted {
                    answer.replaced.push(record);
                    return Err(invalid(
                        "The prior item was only partly moved to Recently Deleted.",
                    )
                    .into());
                }
                settled?;
                record
            } else {
                let recovery = dispose(&dest.path, pin.device, pin.inode)?;
                if !matches!(recovery.as_str(), "trash" | "gone") {
                    return Err(
                        invalid("The system Trash returned an unknown disposal outcome.").into(),
                    );
                }
                json!({"path":dest.path,"recovery":recovery})
            };
            answer.replaced.push(record);
            dest.check()?;
        }
        let folder = dest
            .path
            .parent()
            .ok_or_else(|| invalid("Invalid transfer destination parent."))?;
        let original = dest.name.to_str().map_err(io::Error::other)?;
        let mut written = None;
        for _ in 0..128 {
            let available = fresh_name(&dest.dir, &HashSet::new(), original)?;
            let leaf = CString::new(available.as_str())?;
            match rename_exclusive(state, &self.stage.dir, c"item", &dest.dir, &leaf, || {
                dest.check()?;
                if fingerprint(&self.stage.dir, c"item")? != self.stamp {
                    return Err(invalid("A staged item changed before it could be placed."));
                }
                Ok(())
            }) {
                Ok(()) => {
                    written = Some(folder.join(available));
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        let written = written.ok_or_else(|| invalid("The destination kept changing."))?;
        self.placed = true;
        self.landed = Some(written.clone());
        self.stage.preserve = false;
        answer.written.push(written.clone());
        if let Some(result) = &self.moved {
            let movement = json!({"from":self.unit.source,"to":written});
            if result.original_removed {
                answer.moves.push(movement);
                if let Some(note) = &result.note {
                    answer
                        .warnings
                        .push(json!({"path":self.unit.source,"message":note}));
                }
            } else {
                answer.partial = true;
                if result.partly_removed {
                    answer.moves.push(movement);
                    answer.partly_removed.push(json!({
                        "path": self.unit.source,
                        "error": result.note,
                        "retained": result.retained
                    }));
                } else {
                    answer.copies.push(movement);
                    answer.not_removed.push(self.unit.source.clone());
                }
            }
        }
        if let Err(error) = fs::fsync(&dest.dir) {
            if self.deferred_departure.is_some() {
                answer
                    .copies
                    .push(json!({"from":self.unit.source,"to":written}));
                answer.not_removed.push(self.unit.source.clone());
                return Err(error.into());
            }
            answer.warn_after_effect(
                &written,
                "Could not sync the destination after placement",
                error.into(),
            );
        }
        if let Some(source_stamp) = &self.deferred_departure {
            let departure = self.release_connected_source(
                state,
                reg,
                self.departure_receipt.as_deref().unwrap_or(receipt),
                &written,
                source_stamp,
            );
            let movement = json!({"from": self.unit.source, "to": written});
            match departure {
                Ok(removed) => {
                    answer.restore_points.push(json!({
                        "connectedFolderId": self.unit.source_owner,
                        "checkpointId": removed.safety_checkpoint_id,
                    }));
                    let recovery = &removed.recovery;
                    if recovery["kind"] == "recently-deleted" {
                        answer.recently_deleted.push(json!({
                            "path": removed.path,
                            "entryId": recovery["entryId"],
                            "restoreBy": recovery["restoreBy"],
                        }));
                    }
                    if removed.deleted {
                        self.released = true;
                        let mut data = self.unit.departure_data();
                        data["safetyCheckpointId"] = json!(removed.safety_checkpoint_id);
                        data["recovery"] = removed.recovery;
                        self.departure_result = Some(data);
                        answer.moves.push(movement);
                    } else if recovery["sourceRemoval"] == "partial" {
                        answer.partial = true;
                        answer.moves.push(movement);
                        answer.partly_removed.push(json!({
                            "path": self.unit.source,
                            "error": recovery["note"],
                            "retained": recovery["retainedOriginal"],
                        }));
                    } else {
                        answer.partial = true;
                        answer.copies.push(movement);
                        answer.not_removed.push(self.unit.source.clone());
                    }
                }
                Err(error) => {
                    answer.copies.push(movement);
                    answer.not_removed.push(self.unit.source.clone());
                    if let Some(note) = &self.journal
                        && let Err(error) = note.finish()
                    {
                        answer.warn_after_effect(
                            &written,
                            "Could not finish the transfer record",
                            error.into(),
                        );
                    }
                    return Err(error);
                }
            }
        }
        if let Some(note) = &self.journal
            && let Err(error) = note.finish()
        {
            answer.warn_after_effect(
                &written,
                "Could not finish the transfer record",
                error.into(),
            );
        }
        Ok(())
    }

    fn release_connected_source(
        &self,
        state: &Path,
        reg: &Registry,
        receipt: &str,
        landed: &Path,
        source_stamp: &[u8],
    ) -> crate::CoreResult<DeletedEntry> {
        let source = Endpoint::new(state, reg, &self.unit.source, true)?;
        let destination = Endpoint::new(state, reg, landed, false)?;
        source.check()?;
        check_dir(&source.dir, self.unit.source_parent)?;
        let copy_pin = Pin::get(&destination.dir, &destination.name)?;
        let check_copy = || {
            destination.check()?;
            check_dir(&destination.dir, self.unit.target_parent)?;
            copy_pin.same_entry(&destination.dir, &destination.name)?;
            if fingerprint(&destination.dir, &destination.name)? != self.stamp {
                return Err(invalid(
                    "The destination copy changed. The original stays where it was.",
                ));
            }
            Ok(())
        };
        check_copy()?;
        let verify_attributes = || {
            transfer::verify_complete_copy(
                (&source.dir, &source.name),
                (&destination.dir, &destination.name),
            )
            .map_err(io::Error::from)
        };
        let owner = source
            .scope
            .as_ref()
            .ok_or_else(|| invalid("The source Connected Folder changed."))?;
        if self.unit.source_owner.as_deref() != Some(&owner.id) {
            return Err(invalid("The source Connected Folder changed.").into());
        }
        let path = owner.physical_relative(&source.path)?;
        let pin = self.unit.source_pin;
        super::super::super::recovery::delete_pinned(
            state,
            reg.select(&owner.id)?,
            path,
            receipt,
            DeletionVerification {
                pin: Some((pin.device, pin.inode, pin.ctime, pin.ctime_ns)),
                tree: Some(source_stamp),
                before_erasing: Some(&verify_attributes),
            },
            check_copy,
        )
    }
}
