//! Drives the shipped window through X11 input. The executable doubles as a
//! private Claude Code protocol fixture; this proof never spends a model turn.
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsStr,
    fs,
    io::{self, BufRead},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn peer() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|a| a == "--version") {
        println!("2.0.0");
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "auth") {
        println!("{}", json!({"loggedIn":true}));
        return Ok(());
    }
    for line in io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line?)?;
        if msg["type"] == "control_request" {
            println!(
                "{}",
                json!({"type":"control_response","response":{"request_id":msg["request_id"],"subtype":"success","response":{"models":[{"value":"smoke-model","displayName":"Fixture Model"}]}}})
            );
            break;
        }
        if msg["type"] == "user" {
            println!(
                "{}",
                json!({"type":"system","subtype":"init","session_id":"fixture-session"})
            );
            println!(
                "{}",
                json!({"type":"result","subtype":"success","is_error":false,"session_id":"fixture-session","result":"The native window received this reply."})
            );
            break;
        }
    }
    Ok(())
}
fn run(mut cmd: Command) -> Result<Output> {
    let output = cmd.output()?;
    if !output.status.success() {
        return Err(format!("{cmd:?}: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(output)
}
fn xd(args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("xdotool");
    cmd.args(args);
    Ok(String::from_utf8(run(cmd)?.stdout)?.trim().to_owned())
}
fn wait_until(mut ready: impl FnMut() -> bool, what: &str) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(15);
    while !ready() {
        if Instant::now() >= end {
            return Err(format!("Timed out waiting for {what}").into());
        }
        thread::sleep(Duration::from_millis(25));
    }
    Ok(())
}
struct WindowProcess(Child, PathBuf);
impl Drop for WindowProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        if let Ok(host) = amplefile_host::HostClient::connect(&self.1) {
            let _ = host.shutdown();
        }
    }
}

fn capture(id: &str, dir: &Path, name: &str) -> Result<()> {
    let mut cmd = Command::new("import");
    cmd.arg("-window").arg(id).arg(dir.join(name));
    run(cmd)?;
    Ok(())
}
fn scenario(evidence: &Path) -> Result<()> {
    let own = env::current_exe()?;
    let bin = own
        .parent()
        .and_then(Path::parent)
        .ok_or("Could not locate desktop executable")?
        .join("amplefile-desktop");
    let sample = evidence.join("ThinkPad-Desktop");
    let profile = evidence.join("profile");
    let ready = evidence.join("ready.json");
    let fixtures = evidence.join("bin");
    fs::create_dir_all(&fixtures)?;
    symlink(&own, fixtures.join("claude"))?;
    fs::create_dir(&sample)?;
    for name in ["appearance", "concepts", "gdm-theme", "settings"] {
        fs::create_dir(sample.join(name))?;
    }
    for name in [
        "DESIGN.md",
        "build_inventory.py",
        "history-evidence.txt",
        "files.json",
        "inventory.json",
        "INVENTORY.txt",
        "system-state.json",
    ] {
        fs::write(sample.join(name), name)?;
    }
    let host_home = evidence.join("home");
    for folder in ["Desktop", "Documents", "Downloads", "Pictures"] {
        fs::create_dir_all(host_home.join(folder))?
    }
    let desktop = host_home.join("Desktop");
    let destination = desktop.join("b-target");
    let moved = desktop.join("c-target");
    for folder in [&destination, &moved] {
        fs::create_dir(folder)?;
    }
    fs::write(desktop.join("a-source.txt"), "Window clipboard bytes")?;
    let mut process = WindowProcess(
        Command::new(&bin)
            .env("AMPLEFILE_BENCHMARK_READY_FILE", &ready)
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .env("XDG_DATA_HOME", host_home.join(".local/share"))
            .env("XDG_CACHE_HOME", host_home.join(".cache"))
            .env("XDG_CONFIG_HOME", host_home.join(".config"))
            .env("HOME", &host_home)
            .env(
                "PATH",
                env::join_paths([fixtures.as_path(), Path::new("/usr/bin"), Path::new("/bin")])?,
            )
            .env_remove("WAYLAND_DISPLAY")
            .arg(&sample)
            .stdout(Stdio::null())
            .stderr(fs::File::create(evidence.join("window.log"))?)
            .spawn()?,
        profile.clone(),
    );
    let mut id = String::new();
    wait_until(
        || {
            id = xd(&["search", "--onlyvisible", "--name", "^AmpleFile$"]).unwrap_or_default();
            !id.is_empty()
        },
        "the AmpleFile window",
    )?;
    xd(&["windowfocus", &id])?;
    xd(&["mousemove", "--window", &id, "400", "270"])?;
    wait_until(
        || {
            fs::read(&ready)
                .ok()
                .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
                .is_some()
        },
        "the first file row",
    )?;
    let first: Value = serde_json::from_slice(&fs::read(&ready)?)?;
    assert_eq!(first["first"], "appearance");
    assert_eq!(first["count"], 11);
    capture(&id, evidence, "ordinary.png")?;
    xd(&["mousemove", "--window", &id, "1100", "772", "click", "1"])?;
    wait_until(
        || sample.join(".amplefile/connected-folder.json").is_file(),
        "Connect This Folder",
    )?;
    thread::sleep(Duration::from_millis(220));
    capture(&id, evidence, "connected.png")?;
    xd(&["key", "Down", "Return"])?;
    wait_until(
        || {
            xd(&["getwindowname", &id])
                .as_deref()
                .is_ok_and(|t| t == "appearance — AmpleFile")
        },
        "Open Selection",
    )?;
    xd(&["key", "alt+Left"])?;
    wait_until(
        || {
            xd(&["getwindowname", &id])
                .as_deref()
                .is_ok_and(|t| t == "ThinkPad-Desktop — AmpleFile")
        },
        "Back",
    )?;
    thread::sleep(Duration::from_millis(220));
    let tabs = || {
        fs::read(profile.join("native-window/tabs.json"))
            .ok()
            .and_then(|s| serde_json::from_slice::<Value>(&s).ok())
    };
    xd(&["key", "ctrl+t"])?;
    wait_until(
        || tabs().and_then(|s| s["tabs"].as_array().map(Vec::len)) == Some(2),
        "New Tab",
    )?;
    xd(&["key", "ctrl+Tab"])?;
    wait_until(
        || tabs().and_then(|s| s["active"].as_u64()) == Some(0),
        "switching tabs",
    )?;
    xd(&["key", "ctrl+w"])?;
    wait_until(
        || tabs().and_then(|s| s["tabs"].as_array().map(Vec::len)) == Some(1),
        "Close Tab",
    )?;
    thread::sleep(Duration::from_millis(150));
    xd(&["key", "ctrl+shift+n"])?;
    thread::sleep(Duration::from_millis(100));
    xd(&["type", "Test Folder"])?;
    xd(&["key", "Return"])?;
    wait_until(|| sample.join("Test Folder").is_dir(), "New Folder")?;
    thread::sleep(Duration::from_millis(170));
    capture(&id, evidence, "created-folder.png")?;
    xd(&["key", "F2"])?;
    thread::sleep(Duration::from_millis(140));
    capture(&id, evidence, "rename-editor.png")?;
    thread::sleep(Duration::from_millis(75));
    xd(&["key", "ctrl+a"])?;
    xd(&["type", "Renamed Folder"])?;
    xd(&["key", "Return"])?;
    wait_until(
        || sample.join("Renamed Folder").is_dir() && !sample.join("Test Folder").exists(),
        "Rename",
    )?;
    xd(&["key", "ctrl+f"])?;
    thread::sleep(Duration::from_millis(100));
    xd(&["type", "inventory"])?;
    thread::sleep(Duration::from_millis(350));
    capture(&id, evidence, "search.png")?;
    xd(&["key", "Escape"])?;
    xd(&["mousemove", "--window", &id, "1070", "750", "click", "1"])?;
    xd(&["type", "Echo this test message"])?;
    xd(&["key", "Return"])?;
    let mut messages = vec![];
    let reply = wait_until(
        || {
            let root = sample.join(".amplefile/conversations");
            messages = fs::read_dir(root)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| fs::read_to_string(e.path()).ok())
                .flat_map(|s| {
                    s.lines()
                        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                        .collect::<Vec<_>>()
                })
                .collect();
            messages.iter().any(|m| {
                m["role"] == "assistant" && m["content"] == "The native window received this reply."
            })
        },
        "the Worker's portable reply",
    );
    if let Err(e) = reply {
        capture(&id, evidence, "reply-error.png")?;
        return Err(e);
    }
    assert!(
        messages
            .iter()
            .any(|m| m["role"] == "user" && m["content"] == "Echo this test message")
    );
    thread::sleep(Duration::from_millis(350));
    capture(&id, evidence, "chat.png")?;
    let click = |x: &str, y: &str| xd(&["mousemove", "--window", &id, x, y, "click", "1"]);
    let at = |title: &str| {
        wait_until(
            || xd(&["getwindowname", &id]).is_ok_and(|s| s == format!("{title} — AmpleFile")),
            title,
        )?;
        thread::sleep(Duration::from_millis(140));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    click("50", "97")?;
    at("Desktop")?;
    click("300", "94")?;
    xd(&["key", "ctrl+c", "Down", "Return"])?;
    at("b-target")?;
    xd(&["key", "ctrl+v"])?;
    let pasted = destination.join("a-source.txt");
    wait_until(
        || fs::read(&pasted).ok().as_deref() == Some(b"Window clipboard bytes"),
        "Paste",
    )?;
    thread::sleep(Duration::from_millis(160));
    click("300", "94")?;
    xd(&["key", "Delete"])?;
    wait_until(|| !pasted.exists(), "Move to Trash")?;
    thread::sleep(Duration::from_millis(300));
    capture(&id, evidence, "after-delete.png")?;
    click("49", "30")?;
    let mut trash = String::new();
    wait_until(
        || {
            trash = xd(&["search", "--onlyvisible", "--name", "^Trash"]).unwrap_or_default();
            !trash.is_empty()
        },
        "the Trash window",
    )
    .inspect_err(|_| {
        let _ = capture(&id, evidence, "trash-error.png");
        if let Ok(ids) = xd(&["search", "--onlyvisible", "--name", "."]) {
            for w in ids.lines() {
                eprintln!("Found window {w} {:?}", xd(&["getwindowname", w]));
            }
        }
    })?;
    xd(&[
        "windowfocus",
        &trash,
        "mousemove",
        "--window",
        &trash,
        "200",
        "100",
    ])?;
    thread::sleep(Duration::from_millis(330));
    capture(&trash, evidence, "trash.png")?;
    xd(&["mousemove", "--window", &trash, "550", "70", "click", "1"])?;
    wait_until(
        || fs::read(&pasted).ok().as_deref() == Some(b"Window clipboard bytes"),
        "Put Back",
    )?;
    xd(&["windowfocus", &id, "key", "ctrl+r"])?;
    thread::sleep(Duration::from_millis(200));
    click("300", "94")?;
    xd(&["key", "ctrl+x", "alt+Left"])?;
    at("Desktop")?;
    click("300", "146")?;
    xd(&["key", "Return"])?;
    at("c-target")?;
    xd(&["key", "ctrl+v"])?;
    wait_until(
        || {
            !pasted.exists()
                && fs::read(moved.join("a-source.txt")).ok().as_deref()
                    == Some(b"Window clipboard bytes")
        },
        "Cut and Paste",
    )?;
    xd(&["key", "ctrl+shift+a"])?;
    let mut agent = String::new();
    wait_until(
        || {
            agent =
                xd(&["search", "--onlyvisible", "--name", "^AmpleFile Agent$"]).unwrap_or_default();
            !agent.is_empty()
        },
        "AmpleFile Agent",
    )?;
    xd(&["windowfocus", &agent])?;
    xd(&["mousemove", "--window", &agent, "180", "400"])?;
    thread::sleep(Duration::from_millis(220));
    xd(&["type", "Reply in the Agent conversation"])?;
    xd(&["key", "Return"])?;
    let reply = wait_until(
        || {
            fs::read_dir(profile.join("management/.amplefile/conversations"))
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| fs::read_to_string(e.path()).ok())
                .any(|s| {
                    s.contains("The native window received this reply.")
                        && s.contains("Reply in the Agent conversation")
                })
        },
        "the private Agent reply",
    );
    if let Err(e) = reply {
        capture(&agent, evidence, "agent-error.png")?;
        return Err(e);
    }
    thread::sleep(Duration::from_millis(300));
    capture(&agent, evidence, "agent.png")?;
    xd(&["key", "ctrl+q"])?;
    wait_until(|| process.0.try_wait().ok().flatten().is_some(), "Quit")?;
    println!(
        "{}",
        json!({"result":"passed","evidence":evidence,"firstRow":first,"workerAndAgent":true,"createAndRename":true,"tabs":true,"copyCutPasteTrashPutBack":true})
    );
    Ok(())
}
fn main() -> Result<()> {
    if Path::new(&env::args_os().next().unwrap_or_default()).file_name()
        == Some(OsStr::new("claude"))
    {
        return peer();
    }
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() == Some(OsStr::new("--isolated-display")) {
        return scenario(&PathBuf::from(
            args.next().ok_or("Missing evidence directory")?,
        ));
    }
    let evidence = env::temp_dir().join(format!("amplefile-window-smoke-{}", Uuid::new_v4()));
    fs::create_dir(&evidence)?;
    let mut virtual_display = Command::new("xvfb-run");
    if env::var_os("VK_DRIVER_FILES").is_none() {
        if let Some(driver) = fs::read_dir("/usr/share/vulkan/icd.d")
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .find(|p| {
                p.file_name().is_some_and(|name| {
                    name.to_string_lossy().starts_with("lvp_icd")
                        && p.extension() == Some(OsStr::new("json"))
                })
            })
        {
            virtual_display.env("VK_DRIVER_FILES", driver);
        }
    }
    let status = virtual_display
        .args(["-a", "-s", "-screen 0 1280x800x24"])
        .arg(env::current_exe()?)
        .arg("--isolated-display")
        .arg(&evidence)
        .env_remove("WAYLAND_DISPLAY")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", evidence.join("unused-bus").display()),
        )
        .status()?;
    if !status.success() {
        return Err(format!("Native window smoke failed. Inspect {}", evidence.display()).into());
    }
    Ok(())
}
