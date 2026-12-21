use std::{io, path::Path};

pub fn directory(root: impl AsRef<Path>) -> io::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir_in(root)?;
    // The two mounted roots can have different groups. macOS propagates
    // the parent's group to each new file, so normalize the fixture roots.
    #[cfg(target_os = "macos")]
    std::os::unix::fs::chown(dir.path(), None, Some(rustix::process::getegid().as_raw()))?;
    Ok(dir)
}
