//! Exercise a real native window through the Linux accessibility bus.
//! Run under a dedicated Xvfb display. The probe owns a private session bus,
//! profile, filesystem and activation settings.
#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        thread::sleep,
        time::{Duration, Instant},
    };
    use zbus::{
        blocking::{Connection, Proxy, connection::Builder},
        zvariant::OwnedObjectPath,
    };
    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
    struct ChildGuard(Child, PathBuf);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = Command::new(&self.1)
                .arg("--quit")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    #[derive(Clone, Debug)]
    struct Item {
        bus: String,
        path: OwnedObjectPath,
        name: String,
    }
    fn flat(bus: &Connection) -> Result<Vec<Item>> {
        let mut rows = Vec::new();
        let mut todo = vec![(
            "org.a11y.atspi.Registry".to_owned(),
            OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root")?,
        )];
        while let Some((name, path)) = todo.pop() {
            if rows.len() > 2000 {
                return Err("Unexpected number of nodes on private accessibility bus".into());
            }
            let p = Proxy::new(
                bus,
                name.as_str(),
                path.as_str(),
                "org.a11y.atspi.Accessible",
            )?;
            let children: Vec<(String, OwnedObjectPath)> = p.call("GetChildren", &())?;
            let value:zbus::zvariant::OwnedValue=bus.call_method(Some(name.as_str()),path.as_str(),Some("org.freedesktop.DBus.Properties"),"Get",&("org.a11y.atspi.Accessible","Name"))?.body().deserialize()?;
            let title=String::try_from(value)?;
            rows.push(Item {
                bus: name.clone(),
                path: path.clone(),
                name: title,
            });
            todo.extend(children);
        }
        Ok(rows)
    }
    fn wait_for(bus: &Connection, label: &str) -> Result<Item> {
        let end = Instant::now() + Duration::from_secs(25);
        let mut last = vec![];
        while Instant::now() < end {
            match flat(bus) { Ok(tree) => {
                if let Some(it) = tree.iter().find(|n| n.name == label) {
                    return Ok(it.clone());
                }
                last = tree.into_iter().map(|i| i.name).collect();
            }, Err(e)=>last=vec![e.to_string()] }
            sleep(Duration::from_millis(80));
        }
        Err(format!("Missing {label:?} in the real accessibility tree: {last:?}").into())
    }
    fn activate(bus:&Connection,name:&str)->Result<()> {
        let item=wait_for(bus,name)?;
        let button=Proxy::new(bus,item.bus.as_str(),item.path.as_str(),"org.a11y.atspi.Action")?;
        let pressed:bool=button.call("DoAction",&(0i32,))?;
        if !pressed {return Err(format!("Accessibility action refused: {name}").into());}
        Ok(())
    }
    fn expect_bytes(path:&Path,expected:&[u8])->Result<()> {
        let deadline=Instant::now()+Duration::from_secs(15);
        while Instant::now()<deadline {
            if fs::read(path).is_ok_and(|bytes|bytes==expected){return Ok(())}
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
    let folder = base.join("Accessibility folder");
    fs::create_dir(&folder)?;
    let selected_path=folder.join("Selected note.txt");
    let state=base.join("state");
    let registered=amplefile_core::Registry::connect(&state,&folder)?;
    fs::write(&selected_path,b"Original accessible note\n")?;
    amplefile_core::save_checkpoint(&state,&registered,Some("First saved version"))?;
    let latest=vec![b'x';4321];
    fs::write(&selected_path,&latest)?;
    amplefile_core::save_checkpoint(&state,&registered,Some("Current saved version"))?;
    fs::write(folder.join("Other note.txt"), b"before")?;
    let session = Connection::session()?;
    let status = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status")?;
    status.set_property("IsEnabled", true)?;
    let addr: String = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")?
        .call("GetAddress", &())?;
    let bus = Builder::address(addr.as_str())?.build()?;
    // This private session has no desktop environment to start the registry.
    // Its lifetime is bounded by the private accessibility bus.
    let mut registry=Command::new("/usr/libexec/at-spi2-registryd").env("AT_SPI_BUS_ADDRESS",&addr).spawn()?;
    if let Some(status)=registry.try_wait()? {return Err(format!("Accessibility registry exited {status}").into());}

    let _child = ChildGuard(Command::new(&exe).arg(&folder).spawn()?, exe.clone());
    // Xvfb alone has no focus policy. Focus the mapped window as a normal
    // window manager does, then perform all product interaction through AT-SPI.
    let deadline=Instant::now()+Duration::from_secs(12);
    loop{
        if Command::new("xdotool").args(["search","--onlyvisible","--name","AmpleFile","windowfocus"]).stdout(Stdio::null()).stderr(Stdio::null()).status()?.success(){break}
        if Instant::now()>=deadline{return Err("Could not focus the native window.".into())}
        sleep(Duration::from_millis(50));
    }
    let note = wait_for(&bus, "Selected note.txt")?;
    let role: u32 = Proxy::new(
        &bus,
        note.bus.as_str(),
        note.path.as_str(),
        "org.a11y.atspi.Accessible",
    )?
    .call("GetRole", &())?;
    if role != 32 { return Err(format!("Expected the AT-SPI list item role, got {role}").into()); }
    let focus = Proxy::new(
        &bus,
        note.bus.as_str(),
        note.path.as_str(),
        "org.a11y.atspi.Component",
    )?;
    let deadline=Instant::now()+Duration::from_secs(12);
    let selected:bool=loop {
        match focus.call("GrabFocus",&()) {
            Ok(v)=>break v,
            Err(zbus::Error::MethodError(name,_,_)) if name.as_str()=="org.freedesktop.DBus.Error.UnknownInterface" && Instant::now()<deadline=>sleep(Duration::from_millis(40)),
            Err(e)=>return Err(e.into()),
        }
    };
    if !selected {
        return Err("File row refused accessibility focus".into());
    }
    wait_for(&bus, "Selected note.txt, 4.2 KB")?;
    activate(&bus,"History")?;
    activate(&bus,"Restore First saved version")?;
    expect_bytes(&selected_path,b"Original accessible note\n")?;
    activate(&bus,"Undo Restore")?;
    expect_bytes(&selected_path,&latest)?;
    activate(&bus,"Search")?;
    let _field = wait_for(&bus, "Search files")?;
    let mut hasher = <sha2::Sha256 as sha2::Digest>::new();
    std::io::copy(&mut fs::File::open(&exe)?, &mut hasher)?;
    let digest = format!("{:x}", sha2::Digest::finalize(hasher));
    let data = serde_json::json!({"scenario":"A11Y-01 Linux AT-SPI","desktopSha256":digest,"fileRole":"list item","atspiRole":role,"checks":["enumerated real file in screen reader tree","focused named file via AT-SPI Component","read selected file size in Info","restored one saved file version through its accessible History control","activated Undo Restore and verified exact original bytes","activated Search via AT-SPI Action","observed named native search input"]});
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
