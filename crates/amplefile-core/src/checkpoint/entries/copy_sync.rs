//! Synchronization for unpublished copies. Only a private, single-volume stage
//! may defer the drive flush. Transfers that can remove a source use EachEntry.
use super::*;

pub(super) enum CopySync {
    EachEntry,
    #[cfg(target_os = "macos")]
    StagedApfs(u64),
}

impl CopySync {
    pub(super) fn entry(&self, file: &File) -> crate::CoreResult<()> {
        match self {
            Self::EachEntry => file.sync_all()?,
            #[cfg(target_os = "macos")]
            Self::StagedApfs(device) => {
                if crate::portable::device(&fs::fstat(file)?) != *device {
                    return Err(invalid("A staged copy crossed onto another volume.").into());
                }
                fs::fsync(file)?;
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn local_apfs(dir: &OwnedFd) -> bool {
    const MNT_LOCAL: u32 = 0x0000_1000; // Darwin <sys/mount.h>
    fs::fstatfs(dir).is_ok_and(|v| v.f_flags & MNT_LOCAL != 0 && crate::portable::is_apfs(&v))
}

impl Stage {
    /// On APFS, fcntl(2) guarantees that F_FULLFSYNC drains earlier fsyncs
    /// on the same device. Keep the barrier inside this scope so the caller
    /// cannot publish any name before the whole stage has reached it.
    pub(super) fn copy_and_sync<T>(
        &self,
        copy: impl FnOnce(&CopySync) -> crate::CoreResult<T>,
    ) -> crate::CoreResult<T> {
        #[cfg(target_os = "macos")]
        if local_apfs(&self.dir) {
            let device = crate::portable::device(&fs::fstat(&self.dir)?);
            let result = copy(&CopySync::StagedApfs(device))?;
            self.verify_location()?;
            fs::fcntl_fullfsync(&self.dir)?;
            return Ok(result);
        }
        copy(&CopySync::EachEntry)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn staged_flush_refuses_a_different_device() -> crate::CoreResult<()> {
        let file = tempfile::tempfile()?;
        let device = crate::portable::device(&fs::fstat(&file)?);
        CopySync::EachEntry.entry(&file)?;
        let error = CopySync::StagedApfs(device.wrapping_add(1))
            .entry(&file)
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        Ok(())
    }

    #[test]
    fn a_replaced_stage_cannot_finish_an_apfs_batch() -> crate::CoreResult<()> {
        let folder = tempfile::tempdir()?;
        let parent = root_dir(folder.path())?;
        if !local_apfs(&parent) {
            return Ok(());
        }
        let stage = Stage::new(&parent)?;
        let old = folder.path().join(&stage.name);
        let moved = folder.path().join("moved");
        let result = stage.copy_and_sync(|sync| {
            assert!(matches!(sync, CopySync::StagedApfs(_)));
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
