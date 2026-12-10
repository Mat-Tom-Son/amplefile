//! History is best effort and its coverage is visible in the owning Chat.
use crate::{Engine, TurnRecord, invalid};
use amplefile_core::{ConnectedFolder, Registry, TurnCheckpointCoverage, capture_turn_checkpoint};
use std::io;

type Captured = (ConnectedFolder, TurnCheckpointCoverage);

impl Engine {
    pub(super) fn capture_turn_history(&self, turn: &TurnRecord, after: bool) -> Option<Captured> {
        if turn.compaction {
            return None;
        }
        let id = turn.connected_folder_id.as_deref()?;
        let state = &self.inner.store.base;
        let capture = || -> io::Result<Captured> {
            let folder = Registry::load(state)?.select(id)?.clone();
            if !folder.is_root(&turn.request.cwd) {
                return Err(invalid("The Connected Folder moved before the checkpoint."));
            }
            let coverage = capture_turn_checkpoint(state, &folder, after)?;
            Ok((folder, coverage))
        };
        let captured = capture();
        let notice = match &captured {
            Ok((_, coverage)) => coverage
                .skipped_by_reason
                .iter()
                .find(|(reason, _)| reason == "too_large")
                .map(|(_, count)| {
                    let plural = if *count == 1 { "" } else { "s" };
                    format!("History skipped {count} oversized file{plural}.")
                }),
            Err(error) => Some(format!("History checkpoint warning: {error}")),
        };
        if let Some(notice) = notice {
            let _ = self.update(turn.request.id, true, |record| {
                if !record.history_notices.contains(&notice) {
                    record.history_notices.push(notice);
                }
            });
        }
        captured.ok()
    }

    pub(super) fn capture_turn_result_history(
        &self,
        turn: &TurnRecord,
        before: Option<Captured>,
    ) -> crate::EngineResult<()> {
        let Some((folder, after)) = self.capture_turn_history(turn, true) else {
            return Ok(());
        };
        if let Some((_, before)) = before {
            match amplefile_core::turn_checkpoint_changes(
                &self.inner.store.base,
                &folder,
                &before.checkpoint_id,
                &after.checkpoint_id,
            ) {
                Ok(changes) => {
                    self.update(turn.request.id, true, |r| r.file_changes = Some(changes))?
                }
                Err(error) => eprintln!("Could not compare turn History: {error}"),
            }
        }
        Ok(())
    }
}
