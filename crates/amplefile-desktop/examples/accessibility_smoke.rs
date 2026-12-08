//! Exercise a real native window through the Linux accessibility bus.
//! Run under a dedicated Xvfb display. The probe owns a private session bus,
//! profile, filesystem and activation settings.
#[cfg(target_os = "linux")]
#[path = "support/atspi.rs"]
mod atspi;
#[cfg(target_os = "linux")]
#[path = "support/clipboard.rs"]
mod clipboard;
#[cfg(target_os = "linux")]
#[path = "support/picture_fixture.rs"]
mod picture_fixture;
#[cfg(target_os = "linux")]
#[path = "support/provider_settings.rs"]
mod provider_settings;
#[cfg(target_os = "linux")]
#[path = "support/standard_folders.rs"]
mod standard_folders;
#[cfg(target_os = "linux")]
use atspi::wait_for;
#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        thread::sleep,
        time::{Duration, Instant},
    };
    use zbus::blocking::{Connection, Proxy, connection::Builder};
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    struct ChildGuard(Child, PathBuf);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = Command::new(&self.1)
                .arg("--quit")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            // The single-instance reply acknowledges the request before the
            // window finishes stopping its private Engine.
            let until = Instant::now() + Duration::from_secs(8);
            while Instant::now() < until {
                if self.0.try_wait().ok().flatten().is_some() {
                    break;
                }
                sleep(Duration::from_millis(30));
            }
            if let Some(root) = env::var_os("AMPLEFILE_DESKTOP_STATE_DIR")
                && let Ok(host) = amplefile_host::HostClient::connect(Path::new(&root))
            {
                let _ = host.shutdown();
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn assert_input_value(value: &str) -> Result<()> {
        let clip = clipboard::Clipboard::open()?;
        if !Command::new("xdotool")
            .args(["key", "ctrl+a", "ctrl+c"])
            .status()?
            .success()
        {
            return Err("Copy from the focused native input failed".into());
        }
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            if clip.text()? == value {
                return Ok(());
            }
            if Instant::now() >= until {
                return Err(format!("The focused native field did not contain {value:?}").into());
            }
            sleep(Duration::from_millis(30));
        }
    }
    fn focus_input(bus: &Connection, name: &str) -> Result<()> {
        let node = wait_for(bus, name)?;
        let component = Proxy::new(
            bus,
            node.bus.as_str(),
            node.path.as_str(),
            "org.a11y.atspi.Component",
        )?;
        let start = Instant::now();
        loop {
            match component.call::<_, _, bool>("GrabFocus", &()) {
                Ok(true) => {
                    let accessible = Proxy::new(
                        bus,
                        node.bus.as_str(),
                        node.path.as_str(),
                        "org.a11y.atspi.Accessible",
                    )?;
                    loop {
                        let bits: Vec<u32> = accessible.call("GetState", &())?;
                        if bits.first().is_some_and(|b| b & (1 << 12) != 0) {
                            return Ok(());
                        }
                        if start.elapsed() > Duration::from_secs(3) {
                            return Err(format!("AT-SPI accepted focus for {name} but the field did not acquire focus (state {bits:?})").into());
                        }
                        sleep(Duration::from_millis(20));
                    }
                }
                Err(zbus::Error::MethodError(code, _, _))
                    if code.as_str() == "org.freedesktop.DBus.Error.UnknownInterface"
                        && start.elapsed() < Duration::from_secs(3) =>
                {
                    sleep(Duration::from_millis(25))
                }
                Ok(false) => return Err(format!("The real {name} refused focus").into()),
                Err(error) => return Err(error.into()),
            }
        }
    }
    fn activate(bus: &Connection, name: &str) -> Result<()> {
        let item = wait_for(bus, name)?;
        let button = Proxy::new(
            bus,
            item.bus.as_str(),
            item.path.as_str(),
            "org.a11y.atspi.Action",
        )?;
        let pressed: bool = button.call("DoAction", &(0i32,))?;
        if !pressed {
            return Err(format!("Accessibility action refused: {name}").into());
        }
        Ok(())
    }
    fn expect_bytes(path: &Path, expected: &[u8]) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            if fs::read(path).is_ok_and(|bytes| bytes == expected) {
                return Ok(());
            }
            sleep(Duration::from_millis(50));
        }
        Err("History did not restore the expected file bytes".into())
    }
    let mut args = env::args_os().skip(1);
    let first = args
        .next()
        .ok_or("Usage: accessibility_smoke NATIVE_DESKTOP NEW_RECEIPT")?;
    if first != "--inside" {
        let exe = Path::new(&first).canonicalize()?;
        let receipt = PathBuf::from(args.next().ok_or("Provide a new JSON receipt path")?);
        if receipt.exists() {
            return Err("Choose a new receipt".into());
        }
        let receipt = env::current_dir()?.join(receipt);
        let base = tempfile::tempdir()?;
        let mut cmd = Command::new("dbus-run-session");
        cmd.env_clear();
        for key in [
            "DISPLAY",
            "XAUTHORITY",
            "VK_DRIVER_FILES",
            "AMPLEFILE_A11Y_PROVIDER_TEST",
            "AMPLEFILE_A11Y_STANDARD_FOLDERS",
            "LD_LIBRARY_PATH",
            "PATH",
            "LANG",
        ] {
            if let Some(v) = env::var_os(key) {
                cmd.env(key, v);
            }
        }
        for (key, name) in [
            ("HOME", "home"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_RUNTIME_DIR", "run"),
            ("AMPLEFILE_DESKTOP_STATE_DIR", "state"),
        ] {
            let path = base.path().join(name);
            fs::create_dir(&path)?;
            fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
            cmd.env(key, path);
        }
        if env::var_os("AMPLEFILE_A11Y_PROVIDER_TEST").is_some() {
            let fixture_bin = base.path().join("home/.local/bin");
            let path = env::var_os("PATH").unwrap_or_default();
            cmd.env(
                "PATH",
                env::join_paths(std::iter::once(fixture_bin).chain(env::split_paths(&path)))?,
            );
        }
        let exit = cmd
            .env("GSETTINGS_BACKEND", "memory")
            .env("XDG_SESSION_TYPE", "x11")
            .arg("--")
            .arg(env::current_exe()?)
            .arg("--inside")
            .arg(exe)
            .arg(receipt)
            .arg(base.path())
            .status()?;
        if !exit.success() {
            return Err(format!("Accessibility probe exited {exit}").into());
        }
        return Ok(());
    }
    let exe = PathBuf::from(args.next().ok_or("Missing desktop")?);
    let receipt = PathBuf::from(args.next().ok_or("Missing receipt")?);
    let base = PathBuf::from(args.next().ok_or("Missing private directory")?);
    let standard_case = env::var("AMPLEFILE_A11Y_STANDARD_FOLDERS").ok();
    if let Some(case) = &standard_case {
        standard_folders::prepare(&base, case)?;
    }
    let provider_test = env::var_os("AMPLEFILE_A11Y_PROVIDER_TEST").is_some();
    if provider_test {
        provider_settings::unlock(&base)?;
        provider_settings::install_agent_fixture(&base)?;
    }
    let folder = base.join("Accessibility folder");
    fs::create_dir(&folder)?;
    let selected_path = folder.join("Selected note.txt");
    let state = base.join("state");
    fs::create_dir_all(state.join("native-window"))?;
    fs::write(state.join("native-window/tour-done.json"), b"true")?;
    let registered = amplefile_core::Registry::connect(&state, &folder)?;
    fs::write(&selected_path, b"Original accessible note\n")?;
    amplefile_core::save_checkpoint(&state, &registered, Some("First saved version"))?;
    let latest = vec![b'x'; 4321];
    fs::write(&selected_path, &latest)?;
    amplefile_core::save_checkpoint(&state, &registered, Some("Current saved version"))?;
    fs::write(folder.join("Other note.txt"), b"before")?;
    let picture_bytes = picture_fixture::seed(&state, &folder)?;
    let session = Connection::session()?;
    let status = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status")?;
    status.set_property("IsEnabled", true)?;
    let addr: String = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")?
        .call("GetAddress", &())?;
    let bus = Builder::address(addr.as_str())?.build()?;
    // This private session has no desktop environment to start the registry.
    // Its lifetime is bounded by the private accessibility bus.
    let mut registry = Command::new("/usr/libexec/at-spi2-registryd")
        .env("AT_SPI_BUS_ADDRESS", &addr)
        .spawn()?;
    if let Some(status) = registry.try_wait()? {
        return Err(format!("Accessibility registry exited {status}").into());
    }

    let _child = ChildGuard(Command::new(&exe).arg(&folder).spawn()?, exe.clone());
    // Xvfb alone has no focus policy. Focus the mapped window as a normal
    // window manager does, then perform all product interaction through AT-SPI.
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if Command::new("xdotool")
            .args([
                "search",
                "--onlyvisible",
                "--name",
                "AmpleFile",
                "windowfocus",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?
            .success()
        {
            break;
        }
        if Instant::now() >= deadline {
            return Err("Could not focus the native window.".into());
        }
        sleep(Duration::from_millis(50));
    }
    let note = wait_for(&bus, "Selected note.txt")?;
    if let Some(case) = standard_case {
        return standard_folders::check(&bus, &exe, &receipt, &case, activate);
    }
    let role: u32 = Proxy::new(
        &bus,
        note.bus.as_str(),
        note.path.as_str(),
        "org.a11y.atspi.Accessible",
    )?
    .call("GetRole", &())?;
    if role != 32 {
        return Err(format!("Expected the AT-SPI list item role, got {role}").into());
    }
    let focus = Proxy::new(
        &bus,
        note.bus.as_str(),
        note.path.as_str(),
        "org.a11y.atspi.Component",
    )?;
    let deadline = Instant::now() + Duration::from_secs(12);
    let selected: bool = loop {
        match focus.call("GrabFocus", &()) {
            Ok(v) => break v,
            Err(zbus::Error::MethodError(name, _, _))
                if name.as_str() == "org.freedesktop.DBus.Error.UnknownInterface"
                    && Instant::now() < deadline =>
            {
                sleep(Duration::from_millis(40))
            }
            Err(e) => return Err(e.into()),
        }
    };
    if !selected {
        return Err("File row refused accessibility focus".into());
    }
    wait_for(&bus, "Selected note.txt, 4.2 KB")?;
    activate(&bus, "History")?;
    activate(&bus, "Restore First saved version")?;
    expect_bytes(&selected_path, b"Original accessible note\n")?;
    activate(&bus, "Undo Restore")?;
    expect_bytes(&selected_path, &latest)?;
    activate(&bus, "Search")?;
    focus_input(&bus, "Search files")?;
    if !Command::new("xdotool")
        .args(["type", "--clearmodifiers", "Other note"])
        .status()?
        .success()
    {
        return Err("Search typing failed".into());
    }
    assert_input_value("Other note")?;
    focus_input(&bus, "Work in Accessibility folder")?;
    if !Command::new("xdotool")
        .args(["type", "--clearmodifiers", "A draft from the screen reader"])
        .status()?
        .success()
    {
        return Err("Worker draft typing failed".into());
    }
    assert_input_value("A draft from the screen reader")?;
    focus_input(&bus, "Search files")?;
    assert_input_value("Other note")?;
    focus_input(&bus, "Work in Accessibility folder")?;
    assert_input_value("A draft from the screen reader")?;
    wait_for(&bus, "Send")?;
    activate(&bus, "Search")?;
    activate(&bus, picture_fixture::TITLE)?;
    wait_for(&bus, "Open Verified fixture.png")?;
    let picture_name = "Verified fixture.png";
    let picture_file = folder.join(picture_name);
    if picture_file.exists() {
        return Err("Merely opening a Chat placed its picture".into());
    }
    activate(&bus, "Add to Folder, Verified fixture.png")?;
    expect_bytes(&picture_file, &picture_bytes)?;
    activate(&bus, "Show in Files, Verified fixture.png")?;
    activate(&bus, "Info")?;
    wait_for(&bus, &format!("{picture_name}, {} B", picture_bytes.len()))?;
    activate(&bus, "Settings")?;
    wait_for(&bus, "Close Settings")?;
    // Bare Xvfb has no window manager to focus a newly opened settings window.
    if !Command::new("xdotool")
        .args([
            "search",
            "--onlyvisible",
            "--name",
            "^Settings",
            "windowfocus",
            "--sync",
        ])
        .status()?
        .success()
    {
        return Err("Could not give the Settings window keyboard focus".into());
    }
    activate(&bus, "Text Size, Comfortable")?;
    let appearance_file = state.join("native-window/appearance.json");
    let check_preference = |key: &str, value: &str| -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let preference = fs::read(&appearance_file)
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
            if preference.is_some_and(|p| p["version"] == 2 && p[key] == value) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!("Settings failed to persist {key} = {value}").into());
            }
            sleep(Duration::from_millis(30));
        }
    };
    check_preference("textSize", "comfortable")?;
    activate(&bus, "Preset, Paper")?;
    check_preference("palette", "paper")?;
    activate(&bus, "Undo Appearance")?;
    check_preference("palette", "original")?;
    check_preference("textSize", "comfortable")?;
    activate(&bus, "AI Models")?;
    wait_for(&bus, "Worker Model")?;
    let ready = amplefile_host::HostClient::connect(&state)?
        .model_catalog(false)?
        .iter()
        .any(|h| h.ready());
    if ready {
        activate(&bus, "Worker Model")?;
        wait_for(&bus, "Search Models")?;
    } else {
        activate(&bus, "Open AI Providers")?;
        wait_for(&bus, "AI Providers")?;
    }
    if provider_test {
        provider_settings::verify(&bus, &base, activate)?;
    }
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    std::io::copy(&mut fs::File::open(&exe)?, &mut hasher)?;
    let digest = format!("{:x}", sha2::Digest::finalize(hasher));
    let mut data = serde_json::json!({"privateProviderAndLimitsTest":provider_test,"scenario":"A11Y-01 Linux AT-SPI","desktopSha256":digest,"fileRole":"list item","atspiRole":role,"checks":["enumerated real file in screen reader tree","focused named file via AT-SPI Component","read selected file size in Info","restored one saved file version through its accessible History control","activated Undo Restore and verified exact original bytes","activated Search via AT-SPI Action","focused the named Search field via AT-SPI and typed a search","focused the Worker composer, typed a draft and observed its Send action","saved a verified generated picture in its Connected Folder through Add to Folder and compared the exact PNG bytes","activated Show in Files and verified its selected file size","changed and persisted text size through the Settings window","applied the Paper preset, undid the palette, and retained the selected text size","opened AI Models and verified model search or the setup path for an empty catalog"]});
    if provider_test {
        data["providerChecks"] = serde_json::json!([
            "showed each provider group and the disconnected OpenAI account",
            "kept a partially entered key when changing pages, and toggled its visibility",
            "saved the key in the private OS credential store and selected its image model",
            "removed the key and kept its value out of provider status metadata",
            "detected external Claude sign-in when focus returned to Settings"
        ]);
    }
    serde_json::to_writer_pretty(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(receipt)?,
        &data,
    )?;
    println!("PASS real Linux accessibility bus navigation");
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The AT-SPI probe runs on Linux.");
}
