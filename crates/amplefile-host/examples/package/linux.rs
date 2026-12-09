//! The Linux distribution formats share one desktop entry and install prefix.
#[path = "payload.rs"]
mod payload;
use amplefile_core::identity::{
    APP_ID, CLI_COMMAND, CLI_PATH, DESKTOP_ENTRY, DESKTOP_ICON, DESKTOP_PATH, INSTALL_PREFIX,
    INSTALLED_CLI, INSTALLED_DESKTOP, LINUX_RPM_RELEASE, PACKAGE, PICKER_BUS, PROFILE,
    RELEASE_SHIM_TARGET, RPM_KEY_PATH, RPM_REPO_ID, RPM_REPO_PATH, RPM_REPO_URL, VERSION,
    WINDOW_APP_ID,
};
pub use payload::{Bundle, Result, checked, put};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};
impl Bundle {
    pub fn rpm_release(&self) -> Result<u32> {
        let release = LINUX_RPM_RELEASE
            .ok_or("Build the bundle and packagers with AMPLEFILE_LINUX_RELEASE_TAG.")?;
        if self.contents["productVersion"] != VERSION || self.contents["rpmRelease"] != release {
            return Err(
                "The bundle and packager were built for different Linux release tags.".into(),
            );
        }
        Ok(release)
    }

    pub fn stage(&self, bundle: &Path, payload: &Path) -> Result<()> {
        self.rpm_release()?;
        let installed: serde_json::Value =
            serde_json::from_reader(fs::File::open(bundle.join("installed-update.json"))?)?;
        if installed["packageName"] != PACKAGE
            || installed["appId"] != APP_ID
            || installed["applicationVersion"] != VERSION
        {
            return Err(
                "The bundle and packager were built with different application identities.".into(),
            );
        }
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
        let desktop = payload.join("usr/share/applications").join(DESKTOP_ENTRY);
        let entry = include_str!("../../../../packaging/native/linux.desktop.in")
            .replace("@PROFILE@", PROFILE)
            .replace("@INSTALLED_DESKTOP@", INSTALLED_DESKTOP)
            .replace("@DESKTOP_ICON@", DESKTOP_ICON)
            .replace("@WINDOW_APP_ID@", WINDOW_APP_ID);
        put(&desktop, entry.as_bytes())?;
        checked(Command::new("desktop-file-validate").arg(&desktop))?;
        macro_rules! icon {
            ($size:literal, $source:literal) => {
                put(
                    &payload.join(format!(
                        "usr/share/icons/hicolor/{}/apps/{DESKTOP_ICON}.png",
                        $size
                    )),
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
                    "usr/share/icons/hicolor/{size}x{size}/apps/{DESKTOP_ICON}.png"
                )),
                bytes,
            )?;
        }
        put(
            &payload.join(format!(
                "usr/share/icons/hicolor/scalable/apps/{DESKTOP_ICON}.svg"
            )),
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
        symlink(
            INSTALLED_DESKTOP,
            payload.join(DESKTOP_PATH.trim_start_matches('/')),
        )?;
        // Terminal aliases created in 0.4.1 can still point into the bundle.
        fs::create_dir_all(app.join("bin"))?;
        symlink(
            format!("../{CLI_COMMAND}"),
            app.join("bin").join(CLI_COMMAND),
        )?;
        Ok(())
    }
}

pub fn check_cli_link() -> String {
    render_cli_link_script(include_str!(
        "../../../../packaging/native/check-cli-link.sh.in"
    ))
}

pub fn restore_cli_link() -> String {
    render_cli_link_script(include_str!(
        "../../../../packaging/native/restore-cli-link.sh.in"
    ))
}

fn render_cli_link_script(template: &str) -> String {
    template
        .replace("@CLI_PATH@", CLI_PATH)
        .replace("@RELEASE_SHIM_TARGET@", RELEASE_SHIM_TARGET)
        .replace("@INSTALLED_CLI@", INSTALLED_CLI)
}

pub fn stage_picker(stage: &Path) -> Result<()> {
    put(
        &stage.join(format!("usr/share/dbus-1/services/{PICKER_BUS}.service")),
        format!(
            "[D-BUS Service]\nName={PICKER_BUS}\nExec={INSTALLED_DESKTOP} --file-picker-portal\n"
        )
        .as_bytes(),
    )?;
    put(
        &stage.join(format!(
            "usr/share/xdg-desktop-portal/portals/{CLI_COMMAND}.portal"
        )),
        format!(
            "[portal]\nDBusName={PICKER_BUS}\nInterfaces=org.freedesktop.impl.portal.FileChooser;\n"
        )
        .as_bytes(),
    )
}

#[allow(
    dead_code,
    reason = "only the RPM packager enrols systems in the dnf repository"
)]
pub fn stage_repository(stage: &Path) -> Result<()> {
    let content = include_str!("../../../../packaging/native/amplefile.repo.in")
        .replace("@PRODUCT@", PROFILE)
        .replace("@PACKAGE@", PACKAGE)
        .replace("@ID@", RPM_REPO_ID)
        .replace("@URL@", RPM_REPO_URL)
        .replace("@KEY_PATH@", RPM_KEY_PATH);
    put(
        &stage.join(RPM_REPO_PATH.trim_start_matches('/')),
        content.as_bytes(),
    )?;
    put(
        &stage.join(RPM_KEY_PATH.trim_start_matches('/')),
        include_bytes!("../../../../packaging/native/RPM-GPG-KEY-amplefile"),
    )
}
