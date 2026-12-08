#![cfg(target_os = "linux")]

use amplefile_platform::{
    WindowButtons, device_appearance, linux_file_manager::open_with::applications_for_mime,
};
use std::{collections::HashMap, env, fs, path::PathBuf, process::Command};
use zbus::{
    blocking::connection::Builder,
    zvariant::{OwnedValue, Value},
};

type Settings = HashMap<String, HashMap<String, OwnedValue>>;

struct Portal;

#[zbus::interface(name = "org.freedesktop.portal.Settings")]
impl Portal {
    fn read_all(&self, groups: Vec<String>) -> Settings {
        let appearance = "org.freedesktop.appearance";
        assert!(groups.iter().any(|group| group == appearance));
        HashMap::from([
            (
                appearance.into(),
                HashMap::from([
                    ("color-scheme".into(), 1u32.into()),
                    (
                        "accent-color".into(),
                        OwnedValue::try_from(Value::from((0.9, 0.176, 0.26))).unwrap(),
                    ),
                    ("contrast".into(), 1u32.into()),
                ]),
            ),
            (
                "org.gnome.desktop.wm.preferences".into(),
                HashMap::from([(
                    "button-layout".into(),
                    OwnedValue::try_from(Value::from(":close")).unwrap(),
                )]),
            ),
        ])
    }
}

#[test]
fn appearance_uses_portal_colors_and_gnome_settings_on_a_disposable_bus() {
    let var = "AMPLEFILE_TEST_APPEARANCE";
    if let Some(root) = env::var_os(var).map(PathBuf::from) {
        assert_eq!(env::var_os("HOME").unwrap(), root.join("home"));
        let config = root.join("config");
        fs::create_dir_all(config.join("glib-2.0")).unwrap();
        for args in [
            [
                "set",
                "org.gnome.desktop.interface",
                "enable-animations",
                "false",
            ],
            [
                "set",
                "org.gnome.desktop.wm.preferences",
                "button-layout",
                "'close,minimize:'",
            ],
            [
                "set",
                "org.gnome.desktop.interface",
                "icon-theme",
                "'ParityFixture'",
            ],
        ] {
            assert!(
                Command::new("gsettings")
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let _portal = Builder::session()
            .unwrap()
            .name("org.freedesktop.portal.Desktop")
            .unwrap()
            .serve_at("/org/freedesktop/portal/desktop", Portal)
            .unwrap()
            .build()
            .unwrap();
        let state = device_appearance();
        assert_eq!(state.prefers_light, Some(false));
        assert_eq!(state.accent, Some(0xe62d42));
        assert_eq!(state.buttons, WindowButtons::gnome("close,minimize:"));
        assert!(state.motion && state.contrast);

        let data = root.join("data");
        let app = data.join("applications");
        let theme = data.join("icons/ParityFixture");
        let icons = theme.join("16x16/apps");
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&icons).unwrap();
        fs::write(
            app.join("appearance-fixture.desktop"),
            "[Desktop Entry]\nType=Application\nName=Fixture Viewer\nExec=/bin/true %f\nIcon=fixture-viewer\nMimeType=application/pdf;\n",
        ).unwrap();
        fs::write(
            config.join("mimeapps.list"),
            "[Default Applications]\napplication/pdf=appearance-fixture.desktop;\n",
        )
        .unwrap();
        fs::write(
            theme.join("index.theme"),
            "[Icon Theme]\nName=ParityFixture\nDirectories=16x16/apps\n[16x16/apps]\nType=Fixed\nSize=16\n",
        ).unwrap();
        let icon = icons.join("fixture-viewer.svg");
        fs::write(
            &icon,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"/>"#,
        )
        .unwrap();
        let apps = applications_for_mime("application/pdf");
        assert_eq!(apps.first().and_then(|app| app.icon.as_ref()), Some(&icon));
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    for dir in ["home", "config", "data", "cache"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    let result = Command::new("/usr/bin/dbus-run-session")
        .arg("--")
        .arg(env::current_exe().unwrap())
        .args([
            "--exact",
            "appearance_uses_portal_colors_and_gnome_settings_on_a_disposable_bus",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env(var, root)
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_CURRENT_DESKTOP", "ubuntu:GNOME")
        .env("GSETTINGS_BACKEND", "keyfile")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}
