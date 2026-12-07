mod display;
mod large;
mod memory;
mod summary;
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
    let folder = scratch.join("Window Trial");
    fs::create_dir_all(folder.join(".amplefile"))?;
    for i in 1..=1000 {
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
        "LANG",
        "LC_ALL",
    ] {
        if let Some(v) = env::var_os(k) {
            cmd.env(k, v);
        }
    }
    cmd.env("HOME", &home)
        .env("XDG_RUNTIME_DIR", scratch.join("run"))
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/tmp/amplefile-window-pilot-no-session-bus",
        )
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CACHE_HOME", home.join(".cache"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_SESSION_TYPE", "x11")
        .env("AMPLEFILE_WINDOW_TRIAL", &tag)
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
    fn run(&self, warmup: bool, with_memory: bool, evidence: &Path) -> Result<Value> {
        let d = self.display;
        let start = Instant::now();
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
        let mut tour_click = Instant::now();
        // On first use the Linux release has an overlay. Only the untimed
        // warmup may dismiss it. A returning profile must work without this.
        wait(
            || {
                if d.rows(id, self.layout)? {
                    return Ok(true);
                }
                if warmup && self.released && tour_click.elapsed() > Duration::from_millis(300) {
                    d.click(id, 688, 461)?;
                    tour_click = Instant::now()
                }
                Ok(false)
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
        if with_memory {
            sleep(Duration::from_secs(5));
            for n in 0..6 {
                if n > 0 {
                    sleep(Duration::from_secs(1));
                }
                let mut v = memory::sample(process.child.id(), &process.tag)?;
                v["secondsAfterSelection"] =
                    json!(start.elapsed().as_secs_f64() - select_ms / 1000.);
                samples.push(v);
            }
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
            json!({"quitExited":quit_exited,"rowsMs":rows_ms,"selectableMs":select_ms,"memory":samples}),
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
fn main() -> Result<()> {
    let mut a: Vec<_> = env::args_os().skip(1).collect();
    let large = a.first().is_some_and(|v| v == "--large-folders");
    if large {
        a.remove(0);
    }
    if a.len() == 2 && a[0] == "--read-large-frames" {
        println!(
            "{}",
            serde_json::to_string_pretty(&large::recheck(Path::new(&a[1]))?)?
        );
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
        return Err("Use xvfb-run on a dedicated virtual display.".into());
    }
    if large {
        return large::measure(&release, &rust, &out, pairs);
    }
    let temp = TempDir::new()?;
    let fixture = fixture(temp.path())?;
    let d = Display::open()?;
    let oracle: Value = serde_json::from_str(include_str!("../oracles/masks.json"))?;
    let mut report = json!({"schemaVersion":1,"releaseBinarySha256":sha(&release)?,"releaseAsarSha256":sha(&release.parent().unwrap().join("resources/app.asar"))?,"candidateBinarySha256":sha(&rust)?,"candidateEngineSha256":sha(&rust.with_file_name("amplefile-engine"))?,"display":"Xvfb 1440x900x24, both app windows 1280x800","fixture":{"entries":1000,"target":"Item-0001.txt","sizeBytes":4321},"kernel":fs::read_to_string("/proc/sys/kernel/osrelease")?.trim(),"cpu":fs::read_to_string("/proc/cpuinfo")?.lines().find(|l|l.starts_with("model name")).unwrap_or("unknown"),"trials":[]});
    report["windowManager"] = json!(d.manager()?);
    for pair in 0..pairs {
        for released in [pair % 2 == 0, pair % 2 != 0] {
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
                trial.run(true, false, &evidence)?;
                trial.run(false, pair == 0, &evidence)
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
