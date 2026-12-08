//! Run with the built native desktop path. Both the D-Bus session and Xvfb
//! display are private. The test chooses one existing file, then cancels Save.
#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use amplefile_platform::linux_file_manager::{LinuxFileManager, Setting};
    use std::{
        collections::HashMap,
        env, fs, io,
        path::PathBuf,
        process::{Command, Stdio},
        sync::mpsc,
        time::{Duration, Instant},
    };
    use zbus::{
        blocking::{Connection, Proxy},
        zvariant::{OwnedObjectPath, OwnedValue, Value},
    };
    let fail = |s: &str| io::Error::other(s.to_string());
    let mut args = env::args_os().skip(1);
    let first = args
        .next()
        .ok_or_else(|| fail("Provide the amplefile-desktop executable."))?;
    if first != "--private" {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        for dir in ["data", "config", "run", "home", "cache"] {
            fs::create_dir(root.join(dir))?;
        }
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o700))?;
        let mut cmd = Command::new("dbus-run-session");
        cmd.args(["--", "xvfb-run", "-a"])
            .arg(env::current_exe()?)
            .arg("--private")
            .arg(PathBuf::from(first).canonicalize()?)
            .env_clear()
            .env("PATH", env::var_os("PATH").unwrap_or_default())
            .env(
                "LD_LIBRARY_PATH",
                env::var_os("LD_LIBRARY_PATH").unwrap_or_default(),
            )
            .env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", root.join("state"))
            .env("XDG_CURRENT_DESKTOP", "AmpleFileTest")
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .env("XDG_SESSION_TYPE", "x11")
            .env(
                "XDG_DESKTOP_PORTAL_DIR",
                root.join("data/xdg-desktop-portal/portals"),
            );
        if let Some(driver) = env::var_os("VK_DRIVER_FILES").or_else(|| {
            fs::read_dir("/usr/share/vulkan/icd.d")
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.contains("lvp") && n.ends_with(".json"))
                })
                .map(Into::into)
        }) {
            cmd.env("VK_DRIVER_FILES", driver);
        }
        let status = cmd.status()?;
        if !status.success() {
            return Err(fail("Private picker verification failed."));
        }
        return Ok(());
    }
    let bin = PathBuf::from(args.next().ok_or_else(|| fail("Missing desktop binary."))?);
    let home = PathBuf::from(env::var_os("HOME").ok_or_else(|| fail("Missing disposable HOME."))?);
    let root = home
        .parent()
        .ok_or_else(|| fail("Missing disposable profile root."))?;
    if !home.starts_with(env::temp_dir()) || !root.join("run").is_dir() {
        return Err(fail("This lane requires the disposable test profile."));
    }
    let folder = root.join("test folder");
    fs::create_dir(&folder)?;
    fs::write(folder.join("selected.txt"), "selected")?;
    let config = root.join("config/xdg-desktop-portal");
    fs::create_dir_all(&config)?;
    fs::write(config.join("portals.conf"), "[preferred]\ndefault=none\n")?;
    let service = LinuxFileManager::open(&bin, &root.join("state"), |_| {})?;
    service.set(Setting::FilePicker, true)?;
    service.set(Setting::ShowFiles, true)?;
    drop(service);
    fs::copy(
        config.join("portals.conf"),
        root.join("data/xdg-desktop-portal/portals/portals.conf"),
    )?;
    let activated = Command::new("dbus-update-activation-environment")
        .args(["DISPLAY", "XAUTHORITY"])
        .status()?;
    if !activated.success() {
        return Err(fail("The private bus could not publish its test display."));
    }
    let mut front = Command::new("/usr/libexec/xdg-desktop-portal")
        .arg("--replace")
        .stdout(Stdio::null())
        .spawn()?;
    let result = (|| -> io::Result<()> {
        let conn = Connection::session().map_err(io::Error::other)?;
        let (tx, rx) = mpsc::channel();
        let loop_conn = conn.clone();
        let stream = zbus::blocking::MessageIterator::for_match_rule(
            zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface("org.freedesktop.portal.Request")
                .map_err(io::Error::other)?
                .member("Response")
                .map_err(io::Error::other)?
                .build(),
            &loop_conn,
            Some(8),
        )
        .map_err(io::Error::other)?;
        std::thread::spawn(move || {
            for msg in stream.flatten() {
                if let Ok(body) = msg
                    .body()
                    .deserialize::<(u32, HashMap<String, OwnedValue>)>()
                {
                    let _ = tx.send(body);
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(15);
        let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).map_err(io::Error::other)?;
        while !dbus
            .name_has_owner(
                "org.freedesktop.portal.Desktop"
                    .try_into()
                    .map_err(io::Error::other)?,
            )
            .map_err(io::Error::other)?
        {
            if Instant::now() > deadline {
                return Err(fail("The XDG frontend did not start."));
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let chooser = Proxy::new(
            &conn,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.FileChooser",
        )
        .map_err(io::Error::other)?;
        let info = Command::new("xwininfo").arg("-root").output()?;
        let parent_id = String::from_utf8_lossy(&info.stdout)
            .split_whitespace()
            .find(|w| w.starts_with("0x"))
            .ok_or_else(|| fail("Missing test parent XID."))?
            .trim_start_matches("0x")
            .to_owned();
        let parent = format!("x11:{parent_id}");
        for (method, title, keys) in [
            (
                "OpenFile",
                "Pick native AmpleFile file",
                vec!["Down", "Return"],
            ),
            ("SaveFile", "Cancel native AmpleFile file", vec!["Escape"]),
        ] {
            let mut opts = HashMap::new();
            let mut bytes = folder.as_os_str().as_encoded_bytes().to_vec();
            bytes.push(0);
            opts.insert(
                "current_folder",
                OwnedValue::try_from(Value::new(bytes)).map_err(io::Error::other)?,
            );
            opts.insert(
                "handle_token",
                OwnedValue::try_from(Value::new(method.to_string())).map_err(io::Error::other)?,
            );
            let _: OwnedObjectPath = chooser
                .call(method, &(parent.as_str(), title, opts))
                .map_err(io::Error::other)?;
            let end = Instant::now() + Duration::from_secs(15);
            let id = loop {
                let r = Command::new("xdotool")
                    .args(["search", "--onlyvisible", "--name", title])
                    .output()?;
                if r.status.success()
                    && let Some(s) = String::from_utf8_lossy(&r.stdout).lines().next()
                {
                    break s.to_string();
                }
                if let Ok(response) = rx.try_recv() {
                    return Err(io::Error::other(format!(
                        "The desktop portal settled before a window opened: {response:?}"
                    )));
                }
                if Instant::now() > end {
                    let windows = Command::new("xwininfo").args(["-root", "-tree"]).output()?;
                    let status = Command::new("gdbus")
                        .args([
                            "introspect",
                            "--session",
                            "--dest",
                            "org.freedesktop.impl.portal.desktop.amplefile",
                            "--object-path",
                            "/org/freedesktop/portal/desktop",
                        ])
                        .output()?;
                    eprintln!(
                        "X windows: {}\nBackend: {}",
                        String::from_utf8_lossy(&windows.stdout),
                        String::from_utf8_lossy(&status.stdout)
                    );
                    return Err(fail("The real portal did not open the native window."));
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            let property = Command::new("xprop")
                .args(["-id", &id, "WM_TRANSIENT_FOR"])
                .output()?;
            if !String::from_utf8_lossy(&property.stdout).contains(&format!("0x{parent_id}")) {
                return Err(io::Error::other(format!(
                    "Missing parent on chooser: {}",
                    String::from_utf8_lossy(&property.stdout)
                )));
            }
            Command::new("xdotool")
                .args(["windowfocus", &id])
                .status()?;
            std::thread::sleep(Duration::from_millis(450));
            for k in keys {
                Command::new("xdotool").args(["key", k]).status()?;
                std::thread::sleep(Duration::from_millis(90));
            }
            let (code, values) = rx
                .recv_timeout(Duration::from_secs(8))
                .map_err(io::Error::other)?;
            if method == "OpenFile" {
                let uris = values
                    .get("uris")
                    .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
                    .unwrap_or_default();
                if code != 0
                    || uris
                        != [url::Url::from_file_path(folder.join("selected.txt"))
                            .map_err(|_| fail("Invalid fixture file URI."))?
                            .to_string()]
                {
                    return Err(io::Error::other(format!(
                        "Unexpected selected URIs: {code} {uris:?}"
                    )));
                }
            } else if code != 1 {
                return Err(fail("Cancel did not reach the caller."));
            }
            println!("PASS real XDG {method} through native GPUI, response {code}.");
        }
        let secondary = root.join("another folder");
        fs::create_dir(&secondary)?;
        let second = secondary.join("other.txt");
        fs::write(&second, "selected in second window")?;
        let selected = [folder.join("selected.txt"), second];
        let uris = selected
            .iter()
            .map(|p| {
                url::Url::from_file_path(p)
                    .map(|url| url.to_string())
                    .map_err(|_| fail("Invalid fixture file URI."))
            })
            .collect::<io::Result<Vec<_>>>()?;
        // Trigger activation with no pre-existing desktop or FileManager1 owner.
        let manager = Proxy::new(
            &conn,
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
        )
        .map_err(io::Error::other)?;
        let _: () = manager
            .call("ShowItems", &(uris, ""))
            .map_err(io::Error::other)?;
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let visible = Command::new("xdotool")
                .args(["search", "--onlyvisible", "--class", "amplefile"])
                .output()?;
            if String::from_utf8_lossy(&visible.stdout).lines().count() >= 2 {
                break;
            }
            if Instant::now() >= until {
                return Err(fail("FileManager1 did not present two native windows."));
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        std::thread::sleep(Duration::from_millis(800));
        let quit = Command::new(&bin).arg("--quit").status()?;
        if !quit.success() {
            return Err(fail("Could not save the two native test windows."));
        }
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            let mut found = Vec::new();
            for e in fs::read_dir(root.join("state/native-window"))?.flatten() {
                if !e.file_name().to_string_lossy().starts_with("tabs") {
                    continue;
                }
                let Ok(t) = fs::read(e.path()).and_then(|b| {
                    serde_json::from_slice::<serde_json::Value>(&b).map_err(io::Error::other)
                }) else {
                    continue;
                };
                if let Some(tab) = t["active"].as_u64().and_then(|i| t["tabs"].get(i as usize)) {
                    let dir = serde_json::from_value::<Vec<u8>>(tab["location"].clone()).ok();
                    let paths =
                        serde_json::from_value::<Vec<Vec<u8>>>(tab["view"]["selected"].clone())
                            .unwrap_or_default();
                    for p in &selected {
                        use std::os::unix::ffi::OsStrExt;
                        let bytes = p.as_os_str().as_bytes();
                        if dir.as_deref() == p.parent().map(|d| d.as_os_str().as_bytes())
                            && paths.iter().any(|v| v == bytes)
                        {
                            found.push(p.clone());
                        }
                    }
                }
            }
            if selected.iter().all(|p| found.contains(p)) {
                break;
            }
            if Instant::now() >= until {
                return Err(io::Error::other(format!(
                    "GPUI did not save exact FileManager1 selections in both windows: {found:?}"
                )));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        println!(
            "PASS FileManager1 activated the native desktop and selected the two requested files in separate windows."
        );
        Ok(())
    })();
    let _ = front.kill();
    let _ = front.wait();
    result
}
#[cfg(not(target_os = "linux"))]
fn main() {}
