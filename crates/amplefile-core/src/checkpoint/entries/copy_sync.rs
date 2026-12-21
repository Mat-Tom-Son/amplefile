//! Only a private stage may defer the drive flush. Transfers that can
//! remove a source continue to sync each entry independently.
use super::*;
use rustix::io::Errno;

fn may_be_offline(error: &io::Error) -> bool {
    // On macOS, a force-unmounted APFS file can also fail with EBADF.
    matches!(
        error.raw_os_error().map(Errno::from_raw_os_error),
        Some(
            Errno::IO
                | Errno::BADF
                | Errno::NXIO
                | Errno::NODEV
                | Errno::STALE
                | Errno::NOTCONN
                | Errno::NOENT
                | Errno::NOTDIR
        )
    )
}

// An I/O error can come from either end of a copy, including the final flush.
// Give the person a next step without attributing it to the wrong drive.
pub(super) fn copy_error(error: crate::CoreError) -> crate::CoreError {
    let crate::CoreError::Io(cause) = error else {
        return error;
    };
    // A detached volume can also appear as a missing directory entry.
    // Only translate raw system errors. Keep domain messages for named items.
    if may_be_offline(&cause)
        || matches!(
            cause.raw_os_error().map(Errno::from_raw_os_error),
            Some(Errno::NOSPC | Errno::DQUOT | Errno::ROFS)
        )
    {
        EntryProblem::CopyStorage(cause).into()
    } else {
        cause.into()
    }
}

impl Stage {
    pub(super) fn for_copy(parent: &OwnedFd) -> crate::CoreResult<Self> {
        Self::new(parent).map_err(copy_error)
    }

    pub(super) fn copy_and_sync<T>(
        &mut self,
        destination: Option<(&Path, &Path)>,
        copy: impl FnOnce(&Stage, &FileSync, Option<&interrupted::Witness>) -> crate::CoreResult<T>,
    ) -> crate::CoreResult<T> {
        // Failure to track a removable volume shouldn't prevent the copy.
        let watch = destination.and_then(|(state, parent)| {
            interrupted::Watch::start(state, parent, self)
                .ok()
                .flatten()
        });
        let result = FileSync::batch(&self.dir, |sync| {
            let result = copy(self, sync, watch.as_ref().map(|w| &w.witness))?;
            self.verify_location()?;
            Ok(result)
        });
        if result.is_ok() {
            // Only interrupted copies can carry a recovery record. A transfer
            // may hold many successfully staged items until publication.
            self.copy_lock = None;
        }
        result.map_err(|error| {
            if let Some(watch) = watch {
                let disconnected =
                    matches!(&error, crate::CoreError::Io(cause) if may_be_offline(cause));
                if watch.interrupted(self, disconnected).is_err() {
                    // The copy error remains the cause. Neither the private
                    // staging name nor the profile path belongs in the UI.
                    return EntryProblem::UnrecordedCopy(copy_error(error)).into();
                }
            }
            copy_error(error)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_stage_preserves_the_io_cause_and_discards_its_copy() -> crate::CoreResult<()> {
        use rustix::io::Errno;
        use std::error::Error;

        let folder = tempfile::tempdir()?;
        let parent = root_dir(folder.path())?;
        for (code, detail) in [
            (Errno::IO, "source and destination drives"),
            (Errno::NXIO, "source and destination drives"),
            (Errno::BADF, "source and destination drives"),
            (Errno::NODEV, "source and destination drives"),
            (Errno::STALE, "source and destination drives"),
            (Errno::NOTCONN, "source and destination drives"),
            (Errno::NOENT, "still in place"),
            (Errno::NOTDIR, "still in place"),
            (Errno::NOSPC, "Free up space"),
            (Errno::DQUOT, "Free up space"),
            (Errno::ROFS, "read-only"),
        ] {
            let mut stage = Stage::new(&parent)?;
            let path = folder.path().join(&stage.name);
            let error = stage
                .copy_and_sync::<()>(None, |_, _, _| {
                    std::fs::write(path.join("part"), b"unfinished")?;
                    Err(code.into())
                })
                .unwrap_err();
            assert!(error.to_string().contains(detail), "{code:?}: {error}");
            assert_eq!(error.kind(), io::Error::from(code).kind());
            let cause = error
                .source()
                .and_then(Error::source)
                .and_then(|source| source.downcast_ref::<io::Error>());
            assert_eq!(
                cause.and_then(io::Error::raw_os_error),
                Some(code.raw_os_error())
            );
            drop(stage);
            assert!(!path.exists());
        }
        Ok(())
    }

    #[test]
    fn unrelated_copy_errors_keep_their_specific_diagnostic() {
        use rustix::io::Errno;
        for code in [Errno::ACCESS, Errno::XDEV, Errno::EXIST] {
            let error = copy_error(code.into());
            assert_eq!(error.raw_os_error(), Some(code.raw_os_error()));
        }
        let named =
            crate::CoreError::with_kind(io::ErrorKind::NotFound, "Cannot find “Roster.csv”.");
        assert_eq!(copy_error(named).to_string(), "Cannot find “Roster.csv”.");
        let cancelled = crate::CoreError::with_kind(io::ErrorKind::Interrupted, "Stopped.");
        assert_eq!(copy_error(cancelled).to_string(), "Stopped.");
    }

    #[test]
    fn a_replaced_stage_cannot_finish_a_batch() -> crate::CoreResult<()> {
        let folder = tempfile::tempdir()?;
        let parent = root_dir(folder.path())?;
        let mut stage = Stage::new(&parent)?;
        let old = folder.path().join(&stage.name);
        let moved = folder.path().join("moved");
        let result = stage.copy_and_sync(None, |_, sync, _| {
            let file = File::create_new(old.join("part"))?;
            sync.entry(&file)?;
            std::fs::rename(&old, &moved)?;
            std::fs::create_dir(&old)?;
            std::fs::write(old.join("keep"), b"new")?;
            Ok(())
        });
        assert!(result.is_err());
        drop(stage);
        assert_eq!(std::fs::read(old.join("keep"))?, b"new");
        assert!(moved.join("part").is_file());
        Ok(())
    }
}
