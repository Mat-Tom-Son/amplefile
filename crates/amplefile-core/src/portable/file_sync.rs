//! A staged copy or a set of new History objects has a single publication
//! point. Keep the device flush inside this scope, before that point.
use super::*;

pub(crate) struct FileSync {
    #[cfg(target_os = "macos")]
    batch_device: Option<u64>,
}

impl FileSync {
    pub(crate) const EACH_ENTRY: Self = Self {
        #[cfg(target_os = "macos")]
        batch_device: None,
    };

    /// On local APFS, F_FULLFSYNC drains the earlier fsyncs on this device
    /// (Darwin fcntl(2)). A caller can only borrow the batch inside `write`.
    /// A failed flush discards the result, so neither a manifest nor a copy
    /// can be published on the strength of that result.
    pub(crate) fn batch<T>(
        dir: &OwnedFd,
        write: impl FnOnce(&Self) -> crate::CoreResult<T>,
    ) -> crate::CoreResult<T> {
        #[cfg(target_os = "macos")]
        if local_apfs(dir) {
            let sync = Self {
                batch_device: Some(device(&fs::fstat(dir)?)),
            };
            let result = write(&sync)?;
            #[cfg(test)]
            if tests::REFUSE_FLUSH.replace(false) {
                return Err(io::Error::other("Simulated device flush failure").into());
            }
            fs::fcntl_fullfsync(dir)?;
            return Ok(result);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = dir;
        write(&Self::EACH_ENTRY)
    }

    pub(crate) fn entry(&self, file: &File) -> io::Result<()> {
        self.observe_entry(file, |_| {})
    }

    /// Reuse the device check to witness the last metadata written to this
    /// object. A successful APFS batch cannot silently skip an observation.
    pub(crate) fn observe_entry(
        &self,
        file: &File,
        observe: impl FnOnce(&fs::Stat),
    ) -> io::Result<()> {
        #[cfg(not(target_os = "macos"))]
        let _ = observe;
        #[cfg(target_os = "macos")]
        if let Some(expected) = self.batch_device {
            let info = fs::fstat(file)?;
            if device(&info) != expected {
                return Err(invalid("A staged file crossed onto another volume."));
            }
            fs::fsync(file)?;
            observe(&info);
            return Ok(());
        }
        file.sync_all()
    }

    /// A History bucket may live on a separate mount. Never rely on the
    /// History directory's flush for an object on a different device.
    pub(crate) fn for_bucket(&self, dir: &OwnedFd) -> &Self {
        #[cfg(target_os = "macos")]
        if let Some(expected) = self.batch_device
            && !fs::fstat(dir).is_ok_and(|stat| device(&stat) == expected)
        {
            return &Self::EACH_ENTRY;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = dir;
        self
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn local_apfs(_dir: &OwnedFd) -> bool {
    false
}

#[cfg(target_os = "macos")]
pub(crate) fn local_apfs(dir: &OwnedFd) -> bool {
    const MNT_LOCAL: u32 = 0x0000_1000; // Darwin <sys/mount.h>
    fs::fstatfs(dir).is_ok_and(|v| v.f_flags & MNT_LOCAL != 0 && is_apfs(&v))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    thread_local! {
        pub(super) static REFUSE_FLUSH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    #[test]
    fn failed_history_flush_keeps_old_versions_and_retry_verifies_orphaned_objects()
    -> crate::CoreResult<()> {
        use crate::{Registry, list_file_versions, read_file_version, save_checkpoint};
        use std::fs;
        let temp = tempfile::tempdir()?;
        if !local_apfs(&root_dir(temp.path())?) {
            return Ok(());
        }
        let root = temp.path().join("Folder");
        let state = temp.path().join("state");
        fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        let file = Path::new("note.txt");
        fs::write(root.join(file), b"before")?;
        save_checkpoint(&state, &folder, None)?;
        let history = state
            .join("state/connected-folders")
            .join(crate::connect::state_key(&folder.root))
            .join("history");
        let cache = history.join("native-capture-cache.json");
        let old_cache = fs::read(&cache).ok();
        let old = list_file_versions(&state, &folder, file)?.remove(0);
        fs::write(root.join(file), b"after")?;
        for n in 0..64 {
            fs::write(root.join(format!("item-{n}")), n.to_string())?;
        }
        REFUSE_FLUSH.set(true);
        let err = save_checkpoint(&state, &folder, None).unwrap_err();
        assert!(err.to_string().contains("Simulated device flush failure"));
        assert_eq!(fs::read_dir(history.join("checkpoints"))?.count(), 1);
        assert_eq!(fs::read(&cache).ok(), old_cache);
        assert_eq!(list_file_versions(&state, &folder, file)?.len(), 1);
        let mut bytes = vec![];
        read_file_version(&state, &folder, file, &old.hash_sha256)?.read_to_end(&mut bytes)?;
        assert_eq!(bytes, b"before");

        // A torn, unreferenced blob can survive an interruption. Do not
        // assume its name or length proves its contents on the next attempt.
        use sha2::{Digest, Sha256};
        let hash = format!("{:x}", Sha256::digest(b"after"));
        let blob = history.join("objects").join(&hash[..2]).join(&hash[2..]);
        assert_eq!(fs::read(&blob)?, b"after");
        fs::write(&blob, b"torn!")?;
        let saved = save_checkpoint(&state, &folder, None)?;
        assert_eq!(saved.checkpoint.file_count, 65);
        // Only the Connected Folder's private metadata is excluded.
        assert_eq!(saved.checkpoint.skipped_file_count, 1);
        assert_eq!(
            crate::checkpoint_skipped_reasons(&state, &folder, &saved.checkpoint.checkpoint_id)?,
            std::collections::BTreeMap::from([("excluded".to_owned(), 1)])
        );
        assert_eq!(fs::read(&blob)?, b"after");
        assert_eq!(list_file_versions(&state, &folder, file)?.len(), 2);
        Ok(())
    }

    #[test]
    fn a_foreign_bucket_uses_individual_flushes_and_a_crossing_stage_fails() -> crate::CoreResult<()>
    {
        let folder = tempfile::tempdir()?;
        let dir = root_dir(folder.path())?;
        let file = File::create_new(folder.path().join("test"))?;
        let other = device(&fs::fstat(&file)?).wrapping_add(1);
        let sync = FileSync {
            batch_device: Some(other),
        };
        let err = sync.entry(&file).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let separate = sync.for_bucket(&dir);
        assert!(separate.batch_device.is_none());
        separate.entry(&file)?;
        Ok(())
    }

    #[test]
    fn only_local_apfs_uses_grouped_flushes() -> crate::CoreResult<()> {
        let folder = tempfile::tempdir()?;
        let dir = root_dir(folder.path())?;
        FileSync::batch(&dir, |sync| {
            assert_eq!(sync.batch_device.is_some(), local_apfs(&dir));
            let file = File::create_new(folder.path().join("test"))?;
            sync.entry(&file)?;
            Ok(())
        })
    }
}
