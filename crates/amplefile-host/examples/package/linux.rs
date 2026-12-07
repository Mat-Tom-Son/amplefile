//! The Linux distribution formats share one desktop entry and install prefix.
#[path = "payload.rs"]
mod payload;
pub use payload::{Bundle, ID, Result, checked, put};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};
impl Bundle {
    pub fn stage(&self, bundle: &Path, payload: &Path) -> Result<()> {
        self.copy_to(bundle, &payload.join("opt/amplefile-native-local"))?;
        let desktop = payload.join(format!("usr/share/applications/{ID}.desktop"));
        put(
            &desktop,
            include_bytes!(
                "../../../../packaging/native/com.amplefile.desktop.rust-development.desktop"
            ),
        )?;
        checked(Command::new("desktop-file-validate").arg(&desktop))?;
        put(
            &payload.join(format!("usr/share/icons/hicolor/256x256/apps/{ID}.png")),
            include_bytes!("../../../../desktop/assets/brand/AmpleFile.iconset/icon_256x256.png"),
        )?;
        put(
            &payload.join("usr/share/licenses/amplefile-native-local/LICENSE"),
            include_bytes!("../../../../LICENSE"),
        )?;
        fs::create_dir_all(payload.join("usr/bin"))?;
        symlink(
            "/opt/amplefile-native-local/amplefile",
            payload.join("usr/bin/amplefile-native"),
        )?;
        Ok(())
    }
}
