//! Drives Open With against desktop entries and an icon theme in a private XDG tree.
use super::*;
use std::{collections::HashMap, os::unix::fs::PermissionsExt};
use zbus::{
    blocking::connection,
    message::Header,
    zvariant::{OwnedObjectPath, Value as Variant},
};

pub(super) struct Picker(pub String);

#[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
impl Picker {
    #[zbus(property, name = "version")]
    fn version(&self) -> u32 {
        4
    }

    fn open_file(
        &self,
        _parent: &str,
        _title: &str,
        options: HashMap<String, Variant<'_>>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> zbus::fdo::Result<OwnedObjectPath> {
        let token = options
            .get("handle_token")
            .and_then(|v| <&str>::try_from(v).ok())
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("Missing token".into()))?;
        let sender = header
            .sender()
            .ok_or_else(|| zbus::fdo::Error::Failed("Missing sender".into()))?;
        let path = format!(
            "/org/freedesktop/portal/desktop/request/{}/{token}",
            sender.as_str().trim_start_matches(':').replace('.', "_")
        );
        let result = OwnedObjectPath::try_from(path.clone())
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        let conn = zbus::blocking::Connection::from(conn.clone());
        let uri = self.0.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            conn.emit_signal(
                None::<&str>,
                path,
                "org.freedesktop.portal.Request",
                "Response",
                &(0_u32, HashMap::from([("uris", Variant::new(vec![uri]))])),
            )
            .unwrap();
        });
        Ok(result)
    }
}

pub fn scenario(evidence: &Path) -> Result<()> {
    let home = evidence.join("home");
    let profile = evidence.join("profile");
    let files = home.join("PDF Fixtures");
    let data = home.join("data");
    let apps = data.join("applications");
    let icons = data.join("icons/Fixture/scalable/apps");
    let config = home.join("config");
    for dir in [&files, &apps, &icons, &config] {
        fs::create_dir_all(dir)?;
    }
    fs::create_dir_all(data.join("mime"))?;
    fs::write(data.join("mime/globs2"), "50:application/pdf:*.pdf\n")?;
    previously_onboarded(&profile)?;
    let bin = evidence.join("bin");
    fs::create_dir(&bin)?;
    fs::write(
        bin.join("gio"),
        r#"#!/bin/sh
if [ "$1" = info ]; then printf 'mime\n' >> "$FIXTURE_TRACE"; fi
exec /usr/bin/gio "$@"
"#,
    )?;
    fs::write(
        bin.join("gsettings"),
        r#"#!/bin/sh
if [ "$*" = "get org.gnome.desktop.interface icon-theme" ]; then
    printf 'theme\n' >> "$FIXTURE_TRACE"
    printf 'Fixture\n'
else
    exec /usr/bin/gsettings "$@"
fi
"#,
    )?;
    for helper in ["gio", "gsettings"] {
        fs::set_permissions(bin.join(helper), fs::Permissions::from_mode(0o700))?;
    }
    let trace = evidence.join("discovery");
    let pdf = files.join("Estimate.pdf");
    fs::write(&pdf, b"%PDF-1.7\n")?;
    fs::write(files.join("Second.pdf"), b"%PDF-1.7\n")?;
    let launcher = home.join("viewer");
    fs::write(
        &launcher,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/viewer-arguments\"\n",
    )?;
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o700))?;
    for (id, name) in [("default", "Default Viewer"), ("chosen", "Chosen Viewer")] {
        fs::write(
            apps.join(format!("{id}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=\"{}\" {id} %F\nMimeType=application/pdf;\nIcon=fixture\n",
                launcher.display()
            ),
        )?;
    }
    fs::write(
        config.join("mimeapps.list"),
        "[Default Applications]\napplication/pdf=default.desktop;\n",
    )?;
    fs::write(
        data.join("icons/Fixture/index.theme"),
        "[Icon Theme]\nName=Fixture\nDirectories=scalable/apps\n[scalable/apps]\nSize=16\nType=Scalable\n",
    )?;
    fs::write(
        icons.join("fixture.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect x="1" y="1" width="14" height="14" rx="2" fill="#eb4083"/></svg>"##,
    )?;
    let other = home.join("picked.desktop");
    fs::write(
        &other,
        format!(
            "[Desktop Entry]\nType=Application\nName=Picked Viewer\nExec=\"{}\" picked %F\n",
            launcher.display()
        ),
    )?;
    let url = url::Url::from_file_path(other).map_err(|_| "Could not encode picked entry")?;
    let _picker = connection::Builder::session()?
        .name("org.freedesktop.portal.Desktop")?
        .serve_at("/org/freedesktop/portal/desktop", Picker(url.to_string()))?
        .build()?;
    let bundle = env::current_exe()?
        .parent()
        .and_then(Path::parent)
        .ok_or("Missing bundle")?
        .to_owned();
    let _app = WindowProcess(
        Command::new(bundle.join("amplefile-desktop"))
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_CONFIG_DIRS", home.join("system-config"))
            .env("XDG_DATA_HOME", &data)
            .env("XDG_DATA_DIRS", home.join("system-data"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env_remove("XDG_ICON_THEME")
            .env("FIXTURE_TRACE", &trace)
            .env(
                "PATH",
                env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
            )
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env_remove("WAYLAND_DISPLAY")
            .arg(&files)
            .spawn()?,
        profile,
    );
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^PDF Fixtures"]).unwrap_or_default();
            !id.is_empty()
        },
        "PDF fixture window",
    )?;
    xd(&["windowfocus", &id])?;
    let (x, y) = label_position(&id, evidence, &["Estimate.pdf"], None)?;
    xd(&[
        "mousemove",
        "--window",
        &id,
        &x.to_string(),
        &y.to_string(),
        "click",
        "3",
    ])?;
    let menu = Some((x + 7, y + 7, x + 172, y + 284));
    let (_, open) =
        label_position_excluding_suffix(&id, evidence, &["Open"], menu, Some("With"))?;
    let (_, with) = label_position(&id, evidence, &["Open", "With"], menu)?;
    let (_, path) = label_position(&id, evidence, &["Copy", "File", "Path"], menu)?;
    let (_, info) = label_position(&id, evidence, &["Get", "Info"], menu)?;
    assert!(open < with && with < path && path < info);
    assert!(!trace.exists(), "building the file menu started a lookup");
    click_label(&id, evidence, &["Open", "With"], None)?;
    let (_, default_y) = label_position(&id, evidence, &["Default", "Viewer", "(Default)"], None)?;
    let (_, chosen_y) = label_position(&id, evidence, &["Chosen", "Viewer"], None)?;
    let (_, other_y) = label_position(&id, evidence, &["Other", "Application"], None)?;
    assert!(default_y < chosen_y && chosen_y < other_y);
    capture(&id, evidence, "open-with.png")?;
    click_label(&id, evidence, &["Chosen", "Viewer"], None)?;
    let expected = format!("chosen\n{}\n", pdf.display());
    wait_until(
        || fs::read_to_string(home.join("viewer-arguments")).is_ok_and(|s| s == expected),
        "selected PDF delivered to chosen desktop entry",
    )?;
    click_label_in(
        &id,
        evidence,
        &["Estimate.pdf"],
        None,
        Some((230, 112, 515, 155)),
        "3",
    )?;
    click_label(&id, evidence, &["Open", "With"], None)?;
    label_position(&id, evidence, &["Other", "Application"], None)?;
    assert_eq!(
        fs::read_to_string(&trace)?
            .lines()
            .filter(|line| *line == "theme")
            .count(),
        1,
        "the second PDF lookup reused themed app choices"
    );
    click_label(&id, evidence, &["Other", "Application"], None)?;
    let expected = format!("picked\n{}\n", pdf.display());
    wait_until(
        || fs::read_to_string(home.join("viewer-arguments")).is_ok_and(|s| s == expected),
        "portal-picked desktop entry received the PDF",
    )?;
    let app = apps.join("chosen.desktop");
    fs::write(
        &app,
        fs::read_to_string(&app)?.replace("Chosen Viewer", "Updated Viewer"),
    )?;
    click_label_in(
        &id,
        evidence,
        &["Estimate.pdf"],
        None,
        Some((230, 112, 515, 155)),
        "3",
    )?;
    click_label(&id, evidence, &["Open", "With"], None)?;
    label_position(&id, evidence, &["Updated", "Viewer"], None)?;
    assert_eq!(
        fs::read_to_string(&trace)?
            .lines()
            .filter(|line| *line == "theme")
            .count(),
        2,
        "editing a desktop entry invalidated cached choices"
    );
    xd(&["key", "Escape"])?;
    let (x, y) = label_position(&id, evidence, &["Estimate.pdf"], Some((230, 110, 510, 150)))?;
    let x = x.to_string();
    let y = y.to_string();
    xd(&[
        "mousemove",
        "--window",
        &id,
        &x,
        &y,
        "click",
        "1",
        "key",
        "ctrl+a",
    ])?;
    xd(&["mousemove", "--window", &id, &x, &y, "click", "3"])?;
    label_position(
        &id,
        evidence,
        &["Copy", "Paths"],
        Some((313, 139, 435, 200)),
    )?;
    capture(&id, evidence, "multi-selection.png")?;
    let menu_words = crate::window_words(&id, evidence)?;
    for label in ["Open With", "Get Info", "Rename"] {
        assert!(
            !menu_words.contains(label),
            "{label} appeared for several selected items"
        );
    }
    fs::write(
        evidence.join("open-with.json"),
        serde_json::to_vec_pretty(&json!({
            "xdgAssociations": "disposable fixture",
            "discoveryWaitedForActivation": true,
            "cachedByMimeType": true,
            "desktopEntryEditsInvalidateCache": true,
            "singleFileMenuOrder": true,
            "openWithAbsentForMultiSelection": true,
            "getInfoAndRenameAbsentForMultiSelection": true,
            "menuOrder": ["Default Viewer (Default)", "Chosen Viewer", "Other Application…"],
            "chosenApplicationReceivedSelectedPdf": true,
            "portalPickedDesktopEntryReceivedSelectedPdf": true
        }))?,
    )?;
    Ok(())
}
