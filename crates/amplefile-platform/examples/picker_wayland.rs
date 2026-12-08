//! Real Wayland caller, OS portal frontend and native GPUI under private Mutter.
#[cfg(target_os = "linux")]
#[path = "picker_wayland/parent.rs"]
mod parent;
#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use amplefile_platform::linux_file_manager::{LinuxFileManager, Setting};
    use std::{
        collections::HashMap,
        env, fs, io,
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    use zbus::{
        blocking::{Connection, Proxy},
        zvariant::{OwnedObjectPath, OwnedValue},
    };
    let mut args = env::args_os().skip(1);
    let first = args
        .next()
        .ok_or_else(|| io::Error::other("Provide the native desktop executable."))?;
    if first != "--private" {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        for dir in ["data", "config", "run", "home", "cache"] {
            fs::create_dir(root.join(dir))?;
        }
        fs::set_permissions(root.join("run"), fs::Permissions::from_mode(0o700))?;
        let mut cmd = Command::new("dbus-run-session");
        cmd.args([
            "--",
            "mutter",
            "--wayland",
            "--headless",
            "--no-x11",
            "--wayland-display",
            "amplefile-test",
            "--virtual-monitor",
            "1024x768",
            "--",
        ])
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
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("AMPLEFILE_DESKTOP_STATE_DIR", root.join("state"))
        .env(
            "XDG_DESKTOP_PORTAL_DIR",
            root.join("data/xdg-desktop-portal/portals"),
        )
        .env("XDG_CURRENT_DESKTOP", "AmpleFileTest")
        .env("XDG_SESSION_TYPE", "wayland")
        .env("LIBGL_ALWAYS_SOFTWARE", "1");
        if !cmd.status()?.success() || fs::read(root.join("success")).is_err() {
            return Err(io::Error::other("The private Wayland picker gate failed."));
        }
        return Ok(());
    }
    let home = PathBuf::from(
        env::var_os("HOME").ok_or_else(|| io::Error::other("Missing disposable HOME."))?,
    );
    let root = home
        .parent()
        .ok_or_else(|| io::Error::other("Missing disposable profile root."))?;
    if !home.starts_with(env::temp_dir())
        || env::var_os("WAYLAND_DISPLAY").as_deref() != Some(std::ffi::OsStr::new("amplefile-test"))
    {
        return Err(io::Error::other("Expected the private Mutter compositor."));
    }
    let bin = PathBuf::from(
        args.next()
            .ok_or_else(|| io::Error::other("Missing desktop binary."))?,
    );
    let config = root.join("config/xdg-desktop-portal");
    fs::create_dir_all(&config)?;
    fs::write(config.join("portals.conf"), "[preferred]\ndefault=none\n")?;
    let manager = LinuxFileManager::open(&bin, &root.join("state"), |_| {})?;
    manager.set(Setting::FilePicker, true)?;
    fs::copy(
        config.join("portals.conf"),
        root.join("data/xdg-desktop-portal/portals/portals.conf"),
    )?;
    let parent = parent::Parent::open()?;
    let log = root.join("picker-wayland.txt");
    let mut backend = Command::new(bin)
        .arg("--file-picker-portal")
        .env("WAYLAND_DEBUG", "client")
        .stderr(fs::File::create(&log)?)
        .spawn()?;
    let mut front = Command::new("/usr/libexec/xdg-desktop-portal")
        .arg("--replace")
        .stdout(Stdio::null())
        .spawn()?;
    let outcome = (|| -> io::Result<()> {
        let conn = Connection::session().map_err(io::Error::other)?;
        let bus = Proxy::new(
            &conn,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        )
        .map_err(io::Error::other)?;
        for name in [
            "org.freedesktop.impl.portal.desktop.amplefile",
            "org.freedesktop.portal.Desktop",
        ] {
            let until = Instant::now() + Duration::from_secs(12);
            while !bus
                .call::<_, _, bool>("NameHasOwner", &(name,))
                .map_err(io::Error::other)?
            {
                if Instant::now() >= until {
                    return Err(io::Error::other(format!(
                        "Service did not become ready: {name}. {}",
                        fs::read_to_string(&log)
                            .unwrap_or_default()
                            .lines()
                            .last()
                            .unwrap_or("")
                    )));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        }
        let chooser = Proxy::new(
            &conn,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.FileChooser",
        )
        .map_err(io::Error::other)?;
        let opts: HashMap<&str, OwnedValue> = HashMap::new();
        let handle: OwnedObjectPath = chooser
            .call(
                "OpenFile",
                &(parent.handle.as_str(), "Native Wayland chooser", opts),
            )
            .map_err(io::Error::other)?;
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            let trace = fs::read_to_string(&log)?;
            if trace.lines().any(|l| {
                l.contains("import_toplevel(")
                    && l.contains(parent.handle.trim_start_matches("wayland:"))
            }) && trace.contains("set_parent_of(")
                && trace.contains("set_title(\"Native Wayland chooser\")")
            {
                break;
            }
            if Instant::now() >= until || backend.try_wait()?.is_some() {
                eprintln!(
                    "{}",
                    trace
                        .lines()
                        .rev()
                        .take(12)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<Vec<_>>()
                        .join("\n")
                );
                return Err(io::Error::other(
                    "Native chooser did not attach to the caller's exported Wayland surface.",
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let request = Proxy::new(
            &conn,
            "org.freedesktop.portal.Desktop",
            handle.as_str(),
            "org.freedesktop.portal.Request",
        )
        .map_err(io::Error::other)?;
        let _: () = request.call("Close", &()).map_err(io::Error::other)?;
        Ok(())
    })();
    let _ = front.kill();
    let _ = front.wait();
    let _ = backend.kill();
    let _ = backend.wait();
    outcome?;
    fs::write(root.join("success"), b"wayland-parent")?;
    println!(
        "PASS real Wayland caller exported its mapped surface, OS portal opened a native chooser parented to it, and requester closed the chooser."
    );
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn main() {}
