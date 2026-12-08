//! An AppImage mount is temporary. The command in ~/.local/bin points to
//! the stable image and its invocation name selects the CLI inside the image.
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
};

pub fn image_for_current_binary() -> Option<PathBuf> {
    stable_image(
        &env::current_exe().ok()?,
        Path::new(&env::var_os("APPDIR")?),
        Path::new(&env::var_os("APPIMAGE")?),
    )
}

fn stable_image(executable: &Path, appdir: &Path, image: &Path) -> Option<PathBuf> {
    let mount = appdir.canonicalize().ok()?;
    let image = image.canonicalize().ok()?;
    (executable.parent()? == mount.join(crate::identity::INSTALL_PREFIX.trim_start_matches('/'))
        && image.is_file())
    .then_some(image)
}

pub fn invoked_as_cli() -> bool {
    env::var_os("ARGV0").as_deref().is_some_and(cli_alias)
}

fn cli_alias(argv0: &OsStr) -> bool {
    Path::new(argv0)
        .file_name()
        .is_some_and(|name| name == "amplefile" || name == crate::identity::CLI_COMMAND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_image_requires_the_preview_bundle_and_preserves_alias_dispatch() -> std::io::Result<()>
    {
        let fixture = tempfile::tempdir()?;
        let fixture_path = fixture.path().canonicalize()?;
        let mount = fixture_path.join("mount");
        let bundle = mount.join(crate::identity::INSTALL_PREFIX.trim_start_matches('/'));
        std::fs::create_dir_all(&bundle)?;
        let installed = fixture_path.join("AmpleFile Preview.AppImage");
        std::fs::write(&installed, "AppImage fixture")?;
        let link = fixture_path.join("amplefile-native");
        std::os::unix::fs::symlink(&installed, &link)?;
        let executable = bundle.join("amplefile-desktop");
        assert_eq!(stable_image(&executable, &mount, &link), Some(installed));
        assert!(stable_image(&fixture_path.join("amplefile-desktop"), &mount, &link).is_none());
        assert!(stable_image(&executable, &mount, &fixture_path).is_none());
        assert!(cli_alias(link.as_os_str()));
        assert!(!cli_alias(executable.as_os_str()));
        assert!(!cli_alias(OsStr::new("AmpleFile Preview.AppImage")));
        Ok(())
    }
}
