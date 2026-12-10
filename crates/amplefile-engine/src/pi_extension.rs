//! A disposable copy of the bundled Pi extension, shared by this Engine's turns.
use crate::lock;
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

const EXTENSION: &[u8] = include_bytes!("../resources/pi/amplefile-tools.ts");

#[derive(Default)]
pub(crate) struct Cache(Mutex<Option<tempfile::NamedTempFile>>);

impl Cache {
    pub fn path(&self, root: &Path) -> crate::EngineResult<PathBuf> {
        let mut cached = lock(&self.0);
        if let Some(extension) = cached
            .as_ref()
            .filter(|extension| current(extension.path()))
        {
            return Ok(extension.path().to_owned());
        }
        let mut extension = tempfile::Builder::new()
            .prefix("amplefile-tools-")
            .suffix(".ts")
            .tempfile_in(root)?;
        extension.write_all(EXTENSION)?;
        extension.flush()?;
        let path = extension.path().to_owned();
        *cached = Some(extension);
        Ok(path)
    }

    pub fn clear(&self) {
        let extension = lock(&self.0).take();
        drop(extension);
    }
}

fn current(path: &Path) -> bool {
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    else {
        return false;
    };
    if !file
        .metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() == EXTENSION.len() as u64)
    {
        return false;
    }
    let mut bytes = Vec::with_capacity(EXTENSION.len());
    file.take((EXTENSION.len() + 1) as u64)
        .read_to_end(&mut bytes)
        .is_ok()
        && bytes == EXTENSION
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn pi_extension_reuses_the_file_replaces_changed_bytes_and_cleans_up() -> std::io::Result<()> {
        let profile = tempfile::tempdir()?;
        let cache = Cache::default();
        let first = cache.path(profile.path())?;
        let modified = fs::metadata(&first)?.modified()?;
        assert_eq!(cache.path(profile.path())?, first);
        assert_eq!(fs::metadata(&first)?.modified()?, modified);
        fs::write(&first, vec![b'x'; EXTENSION.len()])?;
        let repaired = cache.path(profile.path())?;
        assert_ne!(repaired, first);
        assert!(!first.exists());
        assert_eq!(fs::read(&repaired)?, EXTENSION);
        cache.clear();
        assert!(!repaired.exists());
        assert_eq!(fs::read_dir(profile.path())?.count(), 0);
        Ok(())
    }
}
