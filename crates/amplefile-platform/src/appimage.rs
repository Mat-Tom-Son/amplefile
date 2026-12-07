//! An AppImage mount is temporary. The command in ~/.local/bin points to
//! the stable image and its invocation name selects the CLI inside the image.
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
};

pub fn image_for_current_binary() -> Option<PathBuf> {
    let mount = PathBuf::from(env::var_os("APPDIR")?).canonicalize().ok()?;
    let image = PathBuf::from(env::var_os("APPIMAGE")?)
        .canonicalize()
        .ok()?;
    let exe = env::current_exe().ok()?;
    (exe.parent()? == mount.join("opt/amplefile-native-local") && image.is_file()).then_some(image)
}

pub fn invoked_as_cli() -> bool {
    env::var_os("ARGV0")
        .as_deref()
        .and_then(|value| Path::new(value).file_name())
        .is_some_and(|name| {
            name == OsStr::new("amplefile") || name == OsStr::new("amplefile-native")
        })
}
