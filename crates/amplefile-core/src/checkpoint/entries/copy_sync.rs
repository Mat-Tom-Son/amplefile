//! Only a private stage may defer the drive flush. Transfers that can
//! remove a source continue to sync each entry independently.
use super::*;

impl Stage {
    pub(super) fn copy_and_sync<T>(
        &self,
        copy: impl FnOnce(&FileSync) -> crate::CoreResult<T>,
    ) -> crate::CoreResult<T> {
        FileSync::batch(&self.dir, |sync| {
            let result = copy(sync)?;
            self.verify_location()?;
            Ok(result)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_stage_cannot_finish_a_batch() -> crate::CoreResult<()> {
        let folder = tempfile::tempdir()?;
        let parent = root_dir(folder.path())?;
        let stage = Stage::new(&parent)?;
        let old = folder.path().join(&stage.name);
        let moved = folder.path().join("moved");
        let result = stage.copy_and_sync(|sync| {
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
