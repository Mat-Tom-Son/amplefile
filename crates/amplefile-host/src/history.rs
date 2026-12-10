//! History cursors bind a page to the profile's current session, selection and contents.
use crate::Server;
use amplefile_core::ConnectedFolder;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io, path::PathBuf};

#[derive(Default, Serialize, Deserialize)]
pub struct Page {
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub enum HistoryAct {
    List(Page),
    Read {
        path: PathBuf,
        checkpoint: String,
        offset: Option<u64>,
        length: Option<usize>,
        expected_sha256: Option<String>,
    },
    Diff {
        path: PathBuf,
        from: String,
        to: Option<String>,
    },
    Restore(String),
    Save(Option<String>),
    Versions {
        path: PathBuf,
        page: Page,
    },
    RestoreFile {
        path: PathBuf,
        version: String,
    },
}
impl HistoryAct {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Read { .. } => "history.read",
            Self::Diff { .. } => "history.diff",
            Self::Restore(_) => "history.restore",
            Self::List(_) => "history.list",
            Self::Save(_) => "history.save",
            Self::Versions { .. } => "history.versions",
            Self::RestoreFile { .. } => "history.restore-file",
        }
    }
}
fn conflict() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "History changed or the cursor expired. Start the listing again.",
    )
}
impl Server {
    fn page<T: Serialize>(
        &self,
        scope: &[u8],
        items: &[T],
        opts: Page,
        field: &str,
    ) -> crate::HostResult<Value> {
        let limit = opts.limit.unwrap_or(50);
        if !(1..=1000).contains(&limit) {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::InvalidInput,
                "History page limit must be between 1 and 1000.",
            ));
        }
        let mut hash = Sha256::new();
        for item in items {
            serde_json::to_writer(&mut hash, item)?;
            hash.update(b"\n");
        }
        let version = format!("{:x}", hash.finalize());
        let tag = |offset: usize| {
            let mut mac = Hmac::<Sha256>::new_from_slice(self.token.as_bytes())
                .expect("HMAC accepts arbitrary key lengths");
            mac.update(scope);
            mac.update(version.as_bytes());
            mac.update(&offset.to_be_bytes());
            format!("{offset}.{:x}", mac.finalize().into_bytes())
        };
        let offset = if let Some(cursor) = opts.cursor {
            let (raw, _) = cursor.split_once('.').ok_or_else(conflict)?;
            let offset = raw.parse().map_err(|_| conflict())?;
            if cursor != tag(offset) || offset > items.len() {
                return Err(conflict().into());
            }
            offset
        } else {
            0
        };
        let end = offset.saturating_add(limit).min(items.len());
        Ok(json!({
            field: &items[offset..end],
            "total": items.len(),
            "sourceVersion": version,
            "nextCursor": (end < items.len()).then(|| tag(end))
        }))
    }
    pub(crate) fn history(
        &self,
        f: &ConnectedFolder,
        act: HistoryAct,
        parent: Option<uuid::Uuid>,
    ) -> crate::HostResult<Value> {
        match &act {
            HistoryAct::Read { path, .. }
            | HistoryAct::Diff { path, .. }
            | HistoryAct::Versions { path, .. }
            | HistoryAct::RestoreFile { path, .. } => amplefile_core::check_history_path(path)?,
            _ => {}
        }
        match act {
            HistoryAct::Read {
                path,
                checkpoint,
                offset,
                length,
                expected_sha256,
            } => {
                let range = amplefile_core::HistoryRange {
                    offset,
                    length,
                    expected_sha256: expected_sha256.as_deref(),
                };
                let review =
                    amplefile_core::read_history_file(&self.root, f, &path, &checkpoint, range)?;
                Ok(json!({"review":review}))
            }
            HistoryAct::Diff { path, from, to } => {
                let comparison = amplefile_core::compare_history_file(
                    &self.root,
                    f,
                    &path,
                    &from,
                    to.as_deref(),
                )?;
                Ok(json!({"comparison":comparison}))
            }
            HistoryAct::Restore(id) => {
                let r = self.with_settled(f, || {
                    amplefile_core::restore_checkpoint(&self.root, f, &id).map_err(Into::into)
                })?;
                let paths = r
                    .restored_files
                    .iter()
                    .map(|p| f.root.join(p))
                    .collect::<Vec<_>>();
                self.automations
                    .note_placed_files(Some(&f.id), parent, &paths);
                Ok(json!({
                    "restored": r.restored,
                    "checkpointId": r.checkpoint_id,
                    "safetyCheckpointId": r.safety_checkpoint_id,
                    "restoredFileCount": r.restored_files.len(),
                    "deletedFileCount": r.deleted_files.len(),
                    "movedEntryCount": r.moved_entries.len(),
                    "unchangedFileCount": r.unchanged_files,
                    "skippedLargeFileCount": r.skipped_large_files.len()
                }))
            }
            HistoryAct::List(page) => {
                let rows = amplefile_core::list_checkpoints(&self.root, &f.root)?;
                let projected = rows
                    .iter()
                    .map(|row| {
                        let mut v = json!(row);
                        v["skippedFileCount"] = row.skipped_file_count.into();
                        if row.label.is_none()
                            && let Some(checkpoint) = v.as_object_mut()
                        {
                            checkpoint.remove("label");
                        }
                        v
                    })
                    .collect::<Vec<_>>();
                self.page(f.id.as_bytes(), &projected, page, "checkpoints")
            }
            HistoryAct::Save(label) => {
                let saved = amplefile_core::save_checkpoint(&self.root, f, label.as_deref())?;
                let mut view = json!(saved);
                view["checkpoint"]["skippedFileCount"] = saved.checkpoint.skipped_file_count.into();
                if saved.checkpoint.label.is_none()
                    && let Some(checkpoint) = view["checkpoint"].as_object_mut()
                {
                    checkpoint.remove("label");
                }
                Ok(view)
            }
            HistoryAct::Versions { path, page } => {
                let rows = amplefile_core::list_file_versions(&self.root, f, &path)?;
                let projected: Vec<_> = rows
                    .iter()
                    .map(|r| {
                        let mut v = json!(r);
                        if let Some(version) = v.as_object_mut() {
                            version.remove("source");
                        }
                        v
                    })
                    .collect();
                let mut v = self.page(
                    &serde_json::to_vec(&(&f.id, &path))?,
                    &projected,
                    page,
                    "versions",
                )?;
                v["path"] = json!(path);
                Ok(v)
            }
            HistoryAct::RestoreFile { path, version } => {
                let value = self.with_settled(f, || {
                    amplefile_core::restore_file_version(&self.root, f, &path, &version)
                        .map_err(Into::into)
                })?;
                self.automations
                    .note_placed_files(Some(&f.id), parent, &[f.root.join(path)]);
                Ok(json!(value))
            }
        }
    }
    pub(crate) fn with_settled<T>(
        &self,
        folder: &ConnectedFolder,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::HostResult<T> {
        self.with_settled_check(
            folder,
            || self.assert_settled(folder).map_err(Into::into),
            effect,
        )
    }

    pub(crate) fn with_settled_deletion<T>(
        &self,
        folder: &ConnectedFolder,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::HostResult<T> {
        self.with_settled_check(
            folder,
            || self.assert_settled_to_delete(folder).map_err(Into::into),
            effect,
        )
    }

    fn with_settled_check<T>(
        &self,
        folder: &ConnectedFolder,
        check: impl Fn() -> io::Result<()>,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::HostResult<T> {
        let _fence = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other(crate::error::HostProblem::WorkReservationUnavailable))?;
        check()?;
        self.automations
            .while_folder_idle(&folder.id, || {
                check()?;
                effect()
            })
            .map_err(Into::into)
    }

    pub(crate) fn assert_settled_to_delete(
        &self,
        folder: &ConnectedFolder,
    ) -> crate::HostResult<()> {
        self.assert_settled_with(folder, || {
            "Finish or stop this Connected Folder's outstanding work before deleting.".into()
        })
    }

    pub(crate) fn assert_settled_to_move_out(
        &self,
        folder: &ConnectedFolder,
    ) -> crate::HostResult<()> {
        self.assert_settled_with(folder, || {
            format!(
                "Finish or stop {}’s outstanding work before moving items out of it.",
                folder.name
            )
        })
    }

    pub(crate) fn remove_connected_folder_when_settled<T>(
        &self,
        folder: &ConnectedFolder,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> crate::HostResult<T> {
        // An already-busy request refuses removal before Automation
        // cancellation. Recheck after the drain with the host work fence.
        self.assert_settled(folder)?;
        let mut stop = None;
        let result = self.automations.with_folder_removal(&folder.id, || {
            let _fence = self
                .work_fence
                .write()
                .map_err(|_| io::Error::other("Connected Folder reservation unavailable."))?;
            self.assert_settled(folder)?;
            stop = Some(self.engine.revoke_computer_sharing(Some(&folder.id), None));
            effect()
        });
        if let Some(stop) = stop {
            stop();
        }
        result.map_err(Into::into)
    }
    pub(crate) fn assert_settled(&self, folder: &ConnectedFolder) -> crate::HostResult<()> {
        self.assert_settled_with(folder, || {
            "This Connected Folder has unfinished work.".into()
        })
    }

    fn assert_settled_with(
        &self,
        folder: &ConnectedFolder,
        wording: impl FnOnce() -> String,
    ) -> crate::HostResult<()> {
        check_settled(
            || self.engine.has_unsettled_requests(&folder.id),
            || self.engine.background_job_blocker(&folder.id),
            wording,
        )
    }
}

fn check_settled(
    has_requests: impl Fn() -> bool,
    blocker: impl FnOnce() -> Option<String>,
    wording: impl FnOnce() -> String,
) -> crate::HostResult<()> {
    let message = if has_requests() {
        Some(wording())
    } else if let Some(blocker) = blocker() {
        Some(blocker)
    } else {
        has_requests().then(wording)
    };
    match message {
        Some(message) => Err(crate::HostError::with_kind(
            io::ErrorKind::WouldBlock,
            message,
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn history_checks_requests_again_after_reading_blockers() {
        let waiting = Cell::new(false);
        let result = check_settled(
            || waiting.get(),
            || {
                waiting.set(true);
                None
            },
            || "The folder has outstanding work.".into(),
        );
        let error = result.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(error.to_string(), "The folder has outstanding work.");
    }
}
