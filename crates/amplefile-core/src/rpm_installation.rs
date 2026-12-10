//! RPM executables resolve their companions relative to their own release folder.
use crate::identity::{INSTALL_PREFIX, INSTALLED_DESKTOP, LINUX_RPM_RELEASE, VERSION};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub const RESTART_REQUIRED: &str = "AmpleFile was updated. Restart AmpleFile to use the update.";

pub fn bundle() -> Option<PathBuf> {
    Some(
        PathBuf::from(INSTALL_PREFIX)
            .join("releases")
            .join(format!("{VERSION}-{}", LINUX_RPM_RELEASE?)),
    )
}

pub fn running() -> Option<PathBuf> {
    let bundle = bundle()?;
    (env::current_exe().ok()?.parent()? == bundle).then_some(bundle)
}

pub fn require_current() -> crate::CoreResult<()> {
    if let Some(running) = running() {
        check_current(&running, Path::new(INSTALLED_DESKTOP))?;
    }
    Ok(())
}

fn check_current(running: &Path, launcher: &Path) -> crate::CoreResult<()> {
    if fs::canonicalize(launcher).is_ok_and(|path| path.parent() == Some(running)) {
        Ok(())
    } else {
        Err(crate::CoreError::failure(RESTART_REQUIRED))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn switched_launcher_does_not_readmit_work_to_the_old_bundle() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let old = root.join("releases/0.4.2-1");
        let new = root.join("releases/0.4.2-2");
        let launcher = root.join("amplefile-desktop");
        let next = root.join("next");
        for bundle in [&old, &new] {
            fs::create_dir_all(bundle)?;
            fs::write(bundle.join("amplefile-desktop"), b"desktop")?;
        }
        symlink(old.join("amplefile-desktop"), &launcher)?;
        check_current(&old, &launcher)?;
        symlink(new.join("amplefile-desktop"), &next)?;
        fs::rename(next, &launcher)?;
        assert_eq!(
            check_current(&old, &launcher).unwrap_err().to_string(),
            RESTART_REQUIRED
        );
        check_current(&new, &launcher)?;
        fs::remove_dir_all(&new)?;
        assert!(check_current(&new, &launcher).is_err());
        Ok(())
    }
}
