use std::{io, path::Path};

/// On a Mac, even newly created fixtures can inherit a different group or
/// carry com.apple.provenance. A byte-only checkpoint cannot restore either.
pub fn needs_original(path: &Path) -> io::Result<bool> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(rustix::fs::listxattr_query(path)? > 0
            || path.metadata()?.gid() != rustix::process::getegid().as_raw())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Ok(false)
    }
}
