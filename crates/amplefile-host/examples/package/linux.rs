//! The Linux distribution formats share one desktop entry and install prefix.
#[path = "payload.rs"]
mod payload;
use amplefile_core::identity::{
    CLI_PATH, INSTALL_PREFIX, INSTALLED_CLI, INSTALLED_DESKTOP, PACKAGE, PROFILE,
};
pub use payload::{Bundle, ID, Result, checked, put};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};
impl Bundle {
    pub fn stage(&self, bundle: &Path, payload: &Path) -> Result<()> {
        let app = payload.join(INSTALL_PREFIX.trim_start_matches('/'));
        self.copy_to(bundle, &app)?;
        for name in [
            "THIRD-PARTY-LICENSES.txt",
            "node-runtime/bin/node",
            "node-runtime/bin/npm",
            "node-runtime/LICENSE",
            "node-runtime/LICENSE-npm",
        ] {
            if !app.join(name).is_file() {
                return Err(format!("The Linux package requires {name}. Build a new bundle with the release Engine directory.").into());
            }
        }
        let desktop = payload.join(format!("usr/share/applications/{ID}.desktop"));
        let entry = include_str!("../../../../packaging/native/preview.desktop.in")
            .replace("@PROFILE@", PROFILE)
            .replace("@INSTALLED_DESKTOP@", INSTALLED_DESKTOP)
            .replace("@APP_ID@", ID);
        put(&desktop, entry.as_bytes())?;
        checked(Command::new("desktop-file-validate").arg(&desktop))?;
        macro_rules! icon {
            ($size:literal, $source:literal) => {
                put(
                    &payload.join(format!("usr/share/icons/hicolor/{}/apps/{ID}.png", $size)),
                    include_bytes!(concat!(
                        "../../../../desktop/assets/brand/AmpleFile.iconset/",
                        $source
                    )),
                )?;
            };
        }
        icon!("16x16", "icon_16x16.png");
        icon!("32x32", "icon_32x32.png");
        icon!("64x64", "icon_32x32@2x.png");
        icon!("128x128", "icon_128x128.png");
        icon!("256x256", "icon_256x256.png");
        icon!("512x512", "icon_512x512.png");
        for (size, bytes) in [
            (
                24,
                include_bytes!("../../../../packaging/native/icons/24.png").as_slice(),
            ),
            (
                48,
                include_bytes!("../../../../packaging/native/icons/48.png").as_slice(),
            ),
        ] {
            put(
                &payload.join(format!(
                    "usr/share/icons/hicolor/{size}x{size}/apps/{ID}.png"
                )),
                bytes,
            )?;
        }
        put(
            &payload.join(format!("usr/share/icons/hicolor/scalable/apps/{ID}.svg")),
            include_bytes!("../../../../desktop/assets/brand/amplefile-mark.svg"),
        )?;
        put(
            &payload
                .join("usr/share/licenses")
                .join(PACKAGE)
                .join("LICENSE"),
            include_bytes!("../../../../LICENSE"),
        )?;
        fs::create_dir_all(payload.join("usr/bin"))?;
        symlink(
            INSTALLED_CLI,
            payload.join(CLI_PATH.trim_start_matches('/')),
        )?;
        Ok(())
    }
}
