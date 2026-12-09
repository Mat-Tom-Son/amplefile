mod appearance;
mod dialog_motion;
mod display;
mod file_undo;
mod frames;
mod large;
mod memory;
mod panel_motion;
mod pointer;
mod qualification;
mod summary;
mod wheel;
use display::{Display, Layout};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};
use tempfile::TempDir;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Run {
    child: Child,
    tag: String,
}
impl Drop for Run {
    fn drop(&mut self) {
        let id = self.child.id();
        for pid in memory::family(id, &self.tag).keys() {
            unsafe { libc::kill(*pid as i32, libc::SIGTERM) };
        }
        let _ = self.child.wait();
        for pid in memory::family(id, &self.tag).keys() {
            unsafe { libc::kill(*pid as i32, libc::SIGKILL) };
        }
    }
}
fn fixture(scratch: &Path) -> Result<PathBuf> {
    fixture_with_rows(scratch, 1000)
}

fn fixture_with_rows(scratch: &Path, rows: usize) -> Result<PathBuf> {
    let folder = scratch.join("Window Trial");
    fs::create_dir_all(folder.join(".amplefile"))?;
    for i in 1..=rows {
        fs::write(
            folder.join(format!("Item-{i:04}.txt")),
            if i == 1 {
                vec![b'x'; 4321]
            } else {
                b"ordinary".to_vec()
            },
        )?;
    }
    let identity = json!({"version":1,"id":"space-1234567890abcdef","name":"Window Trial","createdAt":"2026-01-01T12:00:00Z","updatedAt":"2026-01-01T12:00:00Z"});
    fs::write(
        folder.join(".amplefile/connected-folder.json"),
        identity.to_string(),
    )?;
    Ok(folder)
}
fn profile(scratch: &Path, folder: &Path) -> Result<()> {
    for part in ["home", "state", "run"] {
        fs::create_dir_all(scratch.join(part))?;
    }
    fs::set_permissions(scratch.join("run"), fs::Permissions::from_mode(0o700))?;
    // The file-operation workloads start with onboarding already complete.
    let window = scratch.join("state/native-window");
    fs::create_dir_all(&window)?;
    fs::write(window.join("tour-done.json"), b"true")?;
    let mut folder_record: Value =
        serde_json::from_slice(&fs::read(folder.join(".amplefile/connected-folder.json"))?)?;
    folder_record["connectedFolderRoot"] = json!(folder);
    folder_record["location"] = json!({"kind":"local","storage":"linked"});
    fs::write(
        scratch.join("state/connected-folder-registry.json"),
        json!({"version":1,"connectedFolders":[folder_record],"pendingRemovals":[]}).to_string(),
    )?;
    Ok(())
}
fn launch(
    binary: &Path,
    released: bool,
    scratch: &Path,
    folder: &Path,
    label: &str,
) -> Result<Run> {
    let home = scratch.join("home");
    let state = scratch.join("state");
    let mut cmd = Command::new(binary);
    let tag = format!("{}-{label}", scratch.display());
    cmd.env_clear();
    for k in [
        "DISPLAY",
        "XAUTHORITY",
        "LD_LIBRARY_PATH",
        "VK_DRIVER_FILES",
        "MESA_VK_WSI_PRESENT_MODE",
        "LP_NUM_THREADS",
        "GVFS_DISABLE_FUSE",
        "GIO_USE_VFS",
        "GSETTINGS_BACKEND",
        "LANG",
        "LC_ALL",
    ] {
        if let Some(v) = env::var_os(k) {
            cmd.env(k, v);
        }
    }
    if env::var_os("AMPLEFILE_PILOT_PRIVATE_SESSION_BUS").is_some() {
        let address = env::var_os("DBUS_SESSION_BUS_ADDRESS")
            .ok_or("The managed pilot requires a private D-Bus session")?;
        cmd.env("DBUS_SESSION_BUS_ADDRESS", address);
        if let Some(address) = env::var_os("AT_SPI_BUS_ADDRESS") {
            cmd.env("AT_SPI_BUS_ADDRESS", address);
        }
    } else {
        cmd.env(
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/tmp/amplefile-window-pilot-no-session-bus",
        );
    }
    if label == "wheel-diagnostic" {
        if let Some(v) = env::var_os("AMPLEFILE_DIAGNOSTIC_WHEEL") {
            cmd.env("AMPLEFILE_DIAGNOSTIC_WHEEL", v);
        }
    }
    cmd.env("HOME", &home)
        .env("XDG_RUNTIME_DIR", scratch.join("run"))
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_SESSION_TYPE", "x11")
        .env("AMPLEFILE_WINDOW_TRIAL", &tag)
        .env("AMPLEFILE_CLI_STATE_DIR", &state)
        .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
        .env("AMPLEFILE_STATE_DIR", &state)
        .env("TZ", "UTC");
    if released {
        cmd.args(["--ozone-platform=x11", "--force-dark-mode"]);
    }
    let child = cmd
        .arg(folder)
        .process_group(0)
        .stdout(Stdio::null())
        .stderr(fs::File::create(scratch.join(format!("{label}.log")))?)
        .spawn()?;
    Ok(Run { child, tag })
}
fn xd(args: &[&str]) -> Result<()> {
    if !Command::new("xdotool").args(args).status()?.success() {
        return Err("xdotool failed".into());
    }
    Ok(())
}
fn activate(role: &str, name: &str) -> Result<()> {
    control("--activate", role, name).map(|_| ())
}
fn control(operation: &str, role: &str, name: &str) -> Result<String> {
    let driver = Path::new(env!("CARGO_MANIFEST_DIR")).join("activate-control.py");
    let output = Command::new("/usr/bin/python3")
        .arg(driver)
        .args([operation, role, name])
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .trim()
            .to_owned()
            .into());
    }
    Ok(String::from_utf8(output.stdout)?)
}
fn wait(mut f: impl FnMut() -> Result<bool>, name: &str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(25);
    while !f()? {
        if Instant::now() >= deadline {
            return Err(format!("Timeout at {name}").into());
        }
        sleep(Duration::from_millis(8));
    }
    Ok(())
}
fn diagnostic(id: u32, pid: u32, evidence: &Path) {
    for (source, name) in [
        (id.to_string(), "failed-window.png"),
        ("root".into(), "failed-display.png"),
    ] {
        let _ = Command::new("import")
            .arg("-window")
            .arg(source)
            .arg(evidence.with_file_name(name))
            .status();
    }
    if let Ok(tree) = Command::new("xwininfo").args(["-root", "-tree"]).output() {
        eprintln!("Window {id}: {}", String::from_utf8_lossy(&tree.stdout));
    }
    if let Ok(threads) = Command::new("ps")
        .args([
            "-L",
            "-p",
            &pid.to_string(),
            "-o",
            "tid,pcpu,stat,wchan:30,comm",
        ])
        .output()
    {
        let _ = fs::write(
            evidence.with_file_name("failed-threads.txt"),
            threads.stdout,
        );
    }
}
struct Trial<'a> {
    binary: &'a Path,
    released: bool,
    scratch: &'a Path,
    folder: &'a Path,
    display: &'a Display,
    layout: &'a Layout,
}
impl Trial<'_> {
    fn warmup(&self, evidence: &Path) -> Result<Value> {
        self.run_checked(true, &[], evidence, false)
    }
    fn run_checked(
        &self,
        warmup: bool,
        memory_seconds: &[u64],
        evidence: &Path,
        qualify: bool,
    ) -> Result<Value> {
        let d = self.display;
        let start = Instant::now();
        let readiness = qualify.then(|| qualification::readiness(self, start));
        let mut process = launch(
            self.binary,
            self.released,
            self.scratch,
            self.folder,
            if warmup { "warmup" } else { "measure" },
        )?;
        let mut id = None;
        wait(
            || {
                id = d.window(Some(process.child.id()))?;
                if let Some(status) = process.child.try_wait()? {
                    return Err(format!(
                        "Application {} exited {status} before mapping its window",
                        process.child.id()
                    )
                    .into());
                }
                Ok(id.is_some())
            },
            "mapped application window",
        )?;
        let id = id.unwrap();
        if d.manager()?.is_some() {
            wait(|| d.painted(id), "first application paint")
                .inspect_err(|_| diagnostic(id, process.child.id(), evidence))?;
        }
        d.prepare(id)?;
        let tour_start = Instant::now();
        let mut dismissed = false;
        wait(
            || {
                if warmup && self.released && !dismissed {
                    if d.release_tour(id)? {
                        d.click(id, 688, 461)?;
                        dismissed = true;
                        return Ok(false);
                    }
                    if tour_start.elapsed() < Duration::from_secs(2) {
                        return Ok(false);
                    }
                }
                d.rows(id, self.layout)
            },
            "visible file rows",
        )
        .inspect_err(|_| diagnostic(id, process.child.id(), evidence))?;
        let rows_ms = start.elapsed().as_secs_f64() * 1000.;
        if d.selected(id, self.layout)? {
            return Err("Target was already selected before user input".into());
        }
        d.click(id, 350, self.layout.row)?;
        wait(
            || d.selected(id, self.layout),
            "selected row and matching Info filename and size",
        )
        .inspect_err(|_| diagnostic(id, process.child.id(), evidence))?;
        let select_ms = start.elapsed().as_secs_f64() * 1000.;
        let mut samples = Vec::new();
        let selection = Instant::now();
        for &seconds in memory_seconds {
            let deadline = selection + Duration::from_secs(seconds);
            sleep(deadline.saturating_duration_since(Instant::now()));
            let mut v = memory::sample(process.child.id(), &process.tag)?;
            v["secondsAfterSelection"] = json!(selection.elapsed().as_secs_f64());
            samples.push(v);
        }
        if !warmup && !evidence.exists() {
            let status = Command::new("import")
                .arg("-window")
                .arg(id.to_string())
                .arg(evidence)
                .status()?;
            if !status.success() {
                return Err("Could not save screen evidence".into());
            }
        }
        // Confirm list keyboard focus, and prove that the first-file oracle
        // rejects a different selected item. Leave row two selected on exit.
        xd(&["key", "Down"])?;
        wait(
            || Ok(!d.selected(id, self.layout)?),
            "next item rejects target oracle",
        )?;
        xd(&["key", "Up"])?;
        wait(
            || d.selected(id, self.layout),
            "keyboard selection returns to the target",
        )?;
        let mut verification = if qualify {
            qualification::check(self, id, start)?
        } else {
            Value::Null
        };
        if let Some(thread) = readiness {
            verification["newInteractiveSessionTokenMs"] = json!(
                thread
                    .join()
                    .map_err(|_| "Session watcher panicked")?
                    .ok_or("No fresh interactive session token")?
            );
        }
        xd(&["key", "Down"])?;
        wait(
            || Ok(!d.selected(id, self.layout)?),
            "clearing target selection before close",
        )?;
        xd(&["key", "ctrl+q"])?;
        let closing = Instant::now();
        while process.child.try_wait()?.is_none() && closing.elapsed() < Duration::from_secs(2) {
            sleep(Duration::from_millis(30));
        }
        // A no-WM release may keep its process alive after closing the last
        // window. End only this isolated family before the next process-cold trial.
        let quit_exited = process.child.try_wait()?.is_some();
        Ok(
            json!({"quitExited":quit_exited,"rowsMs":rows_ms,"selectableMs":select_ms,"memory":samples,"verification":verification}),
        )
    }
}
fn sha(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut b = [0; 65536];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            break;
        }
        h.update(&b[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}
fn require_virtual_display() -> Result<()> {
    let display_name = env::var("DISPLAY")?;
    let number = display_name
        .strip_prefix(':')
        .and_then(|n| n.split('.').next())
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .ok_or("Use an isolated local Xvfb display")?;
    let exact = format!(":{number}");
    let xvfb = fs::read_dir("/proc")?.flatten().any(|entry| {
        let p = entry.path();
        if !fs::read_to_string(p.join("comm")).is_ok_and(|n| n.trim() == "Xvfb") {
            return false;
        }
        fs::read(p.join("cmdline"))
            .is_ok_and(|v| v.split(|&b| b == 0).any(|a| a == exact.as_bytes()))
    });
    if !xvfb {
        let pid = env::var("AMPLEFILE_PILOT_XWAYLAND_PID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or("Use the private Xvfb or GPU wrapper")?;
        let process = PathBuf::from(format!("/proc/{pid}"));
        let authorization = env::var_os("XAUTHORITY")
            .map(PathBuf::from)
            .ok_or("Missing private X server authority")?;
        let root = authorization
            .parent()
            .ok_or("Missing private X server directory")?;
        let args = fs::read(process.join("cmdline"))?;
        let argv = args.split(|&b| b == 0).collect::<Vec<_>>();
        if fs::read_to_string(process.join("comm"))?.trim() != "Xwayland"
            || !root.file_name().is_some_and(|n| {
                n.to_string_lossy()
                    .starts_with("amplefile-hardware-window-")
            })
            || !argv.contains(&exact.as_bytes())
            || !argv
                .windows(2)
                .any(|v| v[0] == b"-auth" && v[1] == authorization.as_os_str().as_encoded_bytes())
        {
            return Err("The selected display does not belong to the private GPU wrapper".into());
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    let mut a: Vec<_> = env::args_os().skip(1).collect();
    if a.len() == 2 && a[0] == "--pointer-feedback" {
        require_virtual_display()?;
        return pointer::verify(Path::new(&a[1]));
    }
    if a.len() == 2 && a[0] == "--dialog-motion" {
        require_virtual_display()?;
        return dialog_motion::verify(Path::new(&a[1]));
    }
    if a.len() == 2 && a[0] == "--panel-motion" {
        require_virtual_display()?;
        return panel_motion::verify(Path::new(&a[1]));
    }
    if a.len() == 1 && a[0] == "--private-gpu-info" {
        require_virtual_display()?;
        println!("{}", Display::open()?.hardware_surface()?);
        return Ok(());
    }
    if a.len() == 3 && (a[0] == "--capture-native-layout" || a[0] == "--capture-release-layout") {
        let release = a[0] == "--capture-release-layout";
        require_virtual_display()?;
        let display = Display::open()?;
        display
            .manager()?
            .ok_or("Start the pilot with its private window manager")?;
        let scratch = TempDir::new()?;
        let folder = fixture(scratch.path())?;
        profile(scratch.path(), &folder)?;
        let run = launch(
            Path::new(&a[1]),
            release,
            scratch.path(),
            &folder,
            "mask-calibration",
        )?;
        let mut id = None;
        wait(
            || {
                id = display.window(Some(run.child.id()))?;
                Ok(id.is_some())
            },
            "native client",
        )?;
        let id = id.unwrap();
        wait(|| display.painted(id), "native paint")?;
        display.prepare(id)?;
        // This is an untimed calibration. Both applications must populate
        // the rows before the single first-run dismissal and selection.
        sleep(Duration::from_secs(2));
        if release {
            display.click(id, 688, 461)?;
            sleep(Duration::from_millis(800));
        }
        let dest = Path::new(&a[2]);
        if dest.exists() {
            return Err("Choose a new calibration screenshot".into());
        }
        let mut inspected = false;
        for _ in 0..3 {
            display.click(id, 350, if release { 140 } else { 128 })?;
            sleep(Duration::from_millis(750));
            large::png(id, dest)?;
            if env::var_os("AMPLEFILE_BENCH_DOCUMENT_READER").is_none() {
                inspected = true;
                break;
            }
            let info = large::visible_text_in(dest, "280x240+985+86")?.to_lowercase();
            if info.contains("item-0001") {
                inspected = true;
                break;
            }
            sleep(Duration::from_millis(350));
        }
        if !inspected {
            return Err("The selected filename was missing from the calibrated Info pixels".into());
        }
        xd(&["key", "ctrl+q"])?;
        return Ok(());
    }
    let frames = a.first().is_some_and(|arg| arg == "--frames");
    let tail_selection = a
        .first()
        .is_some_and(|v| v == "--compare-native-tail-selection");
    let native_pair = tail_selection
        || a.first()
            .is_some_and(|v| v == "--compare-native-large-folders");
    let large = native_pair || a.first().is_some_and(|v| v == "--large-folders");
    let appearance = a.first().is_some_and(|v| v == "--appearance");
    let burst_undo = a.first().is_some_and(|v| v == "--file-undo-burst");
    let undo = burst_undo || a.first().is_some_and(|v| v == "--file-undo");
    let stages = a.first().is_some_and(|v| v == "--wheel-events");
    let qualify = a.first().is_some_and(|v| v == "--qualify-launch");
    let settled_idle = a.first().is_some_and(|v| v == "--settled-idle");
    if frames || large || appearance || stages || undo || qualify || settled_idle {
        a.remove(0);
    }
    if a.len() == 2 && a[0] == "--read-large-frames" {
        println!(
            "{}",
            serde_json::to_string_pretty(&large::recheck(Path::new(&a[1]))?)?
        );
        return Ok(());
    }
    if a.len() == 2 && a[0] == "--summarize-frames" {
        let raw: Value = serde_json::from_slice(&fs::read(&a[1])?)?;
        println!("{}", serde_json::to_string_pretty(&summary::frames(&raw)?)?);
        return Ok(());
    }
    if a.len() == 2 && a[0] == "--summarize" {
        let raw: Value = serde_json::from_slice(&fs::read(&a[1])?)?;
        println!("{}", serde_json::to_string_pretty(&summary::report(&raw)?)?);
        return Ok(());
    }
    if a.len() != 4 {
        return Err("Usage (inside an isolated 1440×900 Xvfb): amplefile-window-pilot RELEASE_BINARY RUST_BINARY OUTPUT_DIR PAIRS".into());
    }
    let release = fs::canonicalize(&a[0])?;
    let rust = fs::canonicalize(&a[1])?;
    let out = PathBuf::from(&a[2]);
    let pairs: usize = a[3].to_string_lossy().parse()?;
    fs::create_dir_all(&out)?;
    if out.join("raw.json").exists() {
        return Err("Choose a new evidence directory to preserve previous trials.".into());
    }
    require_virtual_display()?;
    if undo {
        return file_undo::measure(&rust, &out, burst_undo);
    }
    if appearance {
        return appearance::measure(&rust, &out);
    }
    if frames {
        return frames::measure(&release, &rust, &out, pairs);
    }
    if stages {
        return wheel::measure(&rust, &out, pairs);
    }
    if large {
        return large::measure(&release, &rust, &out, pairs, native_pair, tail_selection);
    }
    let temp = TempDir::new()?;
    let fixture = fixture(temp.path())?;
    if qualify {
        fs::rename(
            fixture.join("Item-1000.txt"),
            fixture.join("ZZZ END OF FOLDER.txt"),
        )?;
    }
    let d = Display::open()?;
    let masks = match env::var_os("AMPLEFILE_WINDOW_ORACLE_FILE") {
        Some(path) => fs::read(path)?,
        None => include_bytes!("../oracles/masks.json").to_vec(),
    };
    let oracle: Value = serde_json::from_slice(&masks)?;
    let mut report = json!({"schemaVersion":1,"releaseBinarySha256":sha(&release)?,"releaseAsarSha256":sha(&release.parent().unwrap().join("resources/app.asar"))?,"candidateBinarySha256":sha(&rust)?,"candidateEngineSha256":sha(&rust.with_file_name("amplefile-engine"))?,"display":"Private 1440x900x24 display, both app windows 1280x800","fixture":{"entries":1000,"target":"Item-0001.txt","sizeBytes":4321},"kernel":fs::read_to_string("/proc/sys/kernel/osrelease")?.trim(),"cpu":fs::read_to_string("/proc/cpuinfo")?.lines().find(|l|l.starts_with("model name")).unwrap_or("unknown"),"trials":[]});
    report["windowManager"] = json!(d.manager()?);
    report["oracleSha256"] = format!("{:x}", Sha256::digest(&masks)).into();
    if env::var_os("AMPLEFILE_PILOT_XWAYLAND_PID").is_some() {
        report["surface"] = d.hardware_surface()?;
    }
    let order = if qualify {
        qualification::order(pairs)
    } else {
        (0..pairs).map(|i| i % 2 == 0).collect()
    };
    report["qualifiedLaunchProtocol"] = json!(qualify);
    const IDLE_SECONDS: &[u64] = &[60, 65, 70, 75, 80, 85, 90];
    if settled_idle {
        report["idleSecondsAfterSelection"] = json!(IDLE_SECONDS);
    }
    report["releaseFirstOrder"] = json!(order);
    for (pair, &first) in order.iter().enumerate() {
        for released in [first, !first] {
            let label = if released { "released" } else { "rust" };
            eprintln!("Pair {} {label}", pair + 1);
            let scratch = temp.path().join(format!("{pair}-{label}"));
            profile(&scratch, &fixture)?;
            let layout = Layout::for_app(
                released,
                env::var_os("AMPLEFILE_PILOT_LEGACY_LAYOUT").is_some(),
                &oracle,
            );
            let trial = Trial {
                binary: if released { &release } else { &rust },
                released,
                scratch: &scratch,
                folder: &fixture,
                display: &d,
                layout: &layout,
            };
            let evidence = out.join(format!("{label}-selected.png"));
            let load = fs::read_to_string("/proc/loadavg")?.trim().to_owned();
            let result = (|| -> Result<Value> {
                trial.warmup(&evidence)?;
                let memory_seconds: &[u64] = if settled_idle {
                    IDLE_SECONDS
                } else if pair == 0 && !qualify {
                    &[5, 6, 7, 8, 9, 10]
                } else {
                    &[]
                };
                trial.run_checked(false, memory_seconds, &evidence, qualify)
            })();
            let mut sample = match result {
                Ok(v) => v,
                Err(e) => {
                    if let Some(id) = d.window(None)? {
                        let _ = Command::new("import")
                            .args(["-window", &id.to_string()])
                            .arg(out.join("failure.png"))
                            .status();
                    }
                    for name in ["warmup.log", "measure.log"] {
                        if scratch.join(name).exists() {
                            fs::copy(scratch.join(name), out.join(name))?;
                        }
                    }
                    report["failure"] = json!({"pair":pair+1,"app":label,"error":e.to_string()});
                    fs::write(out.join("raw.json"), serde_json::to_vec_pretty(&report)?)?;
                    return Err(e);
                }
            };
            sample["pair"] = json!(pair + 1);
            sample["app"] = json!(label);
            sample["loadavgBeforeWarmup"] = json!(load);
            report["trials"].as_array_mut().unwrap().push(sample);
            fs::write(out.join("raw.json"), serde_json::to_vec_pretty(&report)?)?;
        }
    }
    if report["candidateBinarySha256"] != sha(&rust)?
        || report["candidateEngineSha256"] != sha(&rust.with_file_name("amplefile-engine"))?
    {
        return Err("Candidate binaries changed during the run".into());
    }
    Ok(())
}
