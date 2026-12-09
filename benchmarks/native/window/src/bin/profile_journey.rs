//! Read a real installed-smoke profile in both applications, then verify Rust
//! writes at the released CLI. Requires a disposable profile seeded by the
//! Linux release's scripts/linux-installed-smoke.mjs.
#[path = "profile_journey/contracts.rs"]
mod contracts;
#[path = "profile_journey/engine.rs"]
mod engine;
#[path = "profile_journey/idle.rs"]
mod idle;
#[path = "profile_journey/mutations.rs"]
mod mutations;
#[path = "profile_journey/worker.rs"]
mod worker;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[allow(dead_code)]
#[path = "../memory.rs"]
mod memory;
fn ensure(v: bool, msg: &str) -> Result<()> {
    if v {
        Ok(())
    } else {
        Err(msg.to_owned().into())
    }
}
fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Missing {key}").into())
}
fn sha(p: &Path) -> Result<String> {
    let mut h = Sha256::new();
    io::copy(&mut fs::File::open(p)?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
struct Run {
    child: Child,
    tag: String,
}
impl Drop for Run {
    fn drop(&mut self) {
        let id = self.child.id();
        let owned = memory::family(id, &self.tag);
        for p in owned.keys() {
            unsafe {
                libc::kill(*p as i32, libc::SIGTERM);
            }
        }
        let until = Instant::now() + Duration::from_secs(5);
        while self.child.try_wait().ok().flatten().is_none() && Instant::now() < until {
            sleep(Duration::from_millis(20));
        }
        for p in memory::family(id, &self.tag).keys() {
            if owned.contains_key(p) {
                unsafe {
                    libc::kill(*p as i32, libc::SIGKILL);
                }
            }
        }
        let _ = self.child.wait();
    }
}
struct App {
    root: PathBuf,
    cli: PathBuf,
    desktop: PathBuf,
    release: bool,
    observations: Vec<Value>,
}
impl App {
    fn command(&self, path: &Path) -> Command {
        let home = self.root.join("home");
        let state = self.root.join("state");
        let mut cmd = Command::new(path);
        cmd.env_clear().current_dir(&self.root);
        for k in [
            "DISPLAY",
            "XAUTHORITY",
            "LANG",
            "LC_ALL",
            "LD_LIBRARY_PATH",
            "VK_DRIVER_FILES",
            "FUSERMOUNT_PROG",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
            "GVFS_DISABLE_FUSE",
            "GIO_USE_VFS",
        ] {
            if let Some(v) = env::var_os(k) {
                cmd.env(k, v);
            }
        }
        cmd.env("HOME", &home)
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_SESSION_TYPE", "x11")
            .env("AMPLEFILE_STATE_DIR", &state)
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
            .env("AMPLEFILE_CLI_STATE_DIR", &state)
            .env("PI_CODING_AGENT_DIR", self.root.join("pi"))
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1");
        let flags_bin = self.root.join("flags-bin");
        if flags_bin.is_dir() {
            cmd.env(
                "PATH",
                format!("{}:/usr/local/bin:/usr/bin:/bin", flags_bin.display()),
            )
            .env("AMPLEFILE_TEST_PI_GATES", &self.root)
            .env("npm_config_offline", "true");
        }
        if env::var("AMPLEFILE_BENCH_LIVE_CODEX").as_deref() == Ok("ram-only") {
            cmd.env(
                "PATH",
                format!(
                    "{}:/usr/local/bin:/usr/bin:/bin",
                    self.root.join("live-tools").display()
                ),
            );
        }
        cmd
    }
    fn open(&self) -> Result<Run> {
        let token = self.root.join(if self.release {
            "state/cli/act-token.json"
        } else {
            "state/native-host/cli-session"
        });
        let previous = fs::read(&token).ok();
        let tag = format!("{}-{}", self.root.display(), std::process::id());
        let mut cmd = self.command(&self.desktop);
        cmd.env("AMPLEFILE_WINDOW_TRIAL", &tag).process_group(0);
        if self.release {
            cmd.args(["--ozone-platform=x11", "--force-dark-mode"]);
        }
        let child = cmd
            .arg(self.root.join("Linux test folder"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(self.root.join("journey-window.log"))?)
            .spawn()?;
        let mut run = Run { child, tag };
        let until = Instant::now() + Duration::from_secs(40);
        while Instant::now() < until {
            if let Some(exit) = run.child.try_wait()? {
                return Err(format!("Window exited {exit}").into());
            }
            if fs::read(&token).ok().is_some_and(|v| Some(v) != previous) {
                return Ok(run);
            }
            sleep(Duration::from_millis(30));
        }
        Err("Timed out waiting for a fresh interactive session.".into())
    }
    fn cli(&mut self, args: &[&str]) -> Result<Value> {
        let start = Instant::now();
        let output = self.command(&self.cli).args(args).arg("--json").output()?;
        let reply: Value = serde_json::from_slice(&output.stdout).map_err(|e| {
            format!(
                "{} ({}): {e}, stdout {} bytes, stderr {}",
                args[0],
                output.status,
                output.stdout.len(),
                String::from_utf8_lossy(&output.stderr)
            )
        })?;
        ensure(
            output.status.success() && reply["ok"] == true,
            &format!("{} failed: {}", args.join(" "), reply),
        )?;
        self.observations.push(
            json!({"command":reply["command"],"elapsedMs":start.elapsed().as_secs_f64()*1000.}),
        );
        Ok(reply)
    }
}
fn main() -> Result<()> {
    if engine::vendor_entry()? {
        return Ok(());
    }
    let a = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    if let [mode, pid, tag, seconds] = a.as_slice()
        && mode == Path::new("--sample-cpu")
    {
        let pid = pid.to_string_lossy().parse()?;
        let seconds = seconds.to_string_lossy().parse()?;
        let sample = engine::sample_cpu(
            pid,
            tag.to_string_lossy().into_owned(),
            Duration::from_secs(seconds),
        )?;
        println!("{sample}");
        return Ok(());
    }
    let [mode, desktop, cli, profile, output] = a.as_slice() else {
        return Err(
            "Usage: profile_journey native|native-read|release|native-turn|release-turn DESKTOP CLI SEEDED_PROFILE NEW_RECEIPT".into(),
        );
    };
    let mcp = mode == Path::new("native-harness-tools");
    let reuse_probe = mode == Path::new("pi-reuse");
    let recovery_score = matches!(mode.to_str(), Some("release-recovery" | "native-recovery"));
    let auto_score = matches!(mode.to_str(), Some("release-auto" | "native-auto"));
    let live_codex = matches!(
        mode.to_str(),
        Some("release-live-codex" | "native-live-codex")
    );
    let visible_score = matches!(mode.to_str(), Some("release-visible" | "native-visible"));
    let engine_score = matches!(mode.to_str(), Some("release-engine" | "native-engine"));
    let chats = matches!(mode.to_str(), Some("release-chats" | "native-chats"));
    let mutate = matches!(mode.to_str(), Some("release-mutate" | "native-mutate"));
    let cli_flags = matches!(
        mode.to_str(),
        Some("release-cli-flags" | "native-cli-flags")
    );
    let contract = matches!(mode.to_str(), Some("release-contract" | "native-contract"));
    let two_windows = matches!(mode.to_str(), Some("release-idle-two" | "native-idle-two"));
    let idle = two_windows || matches!(mode.to_str(), Some("release-idle" | "native-idle"));
    let release = matches!(
        mode.to_str(),
        Some(
            "release-recovery"
                | "release-auto"
                | "release-chats"
                | "release-engine"
                | "release-visible"
                | "release-live-codex"
                | "release"
                | "release-turn"
                | "release-idle"
                | "release-idle-two"
                | "release-contract"
                | "release-cli-flags"
                | "release-mutate"
        )
    );
    let turn = mode == Path::new("native-turn") || mode == Path::new("release-turn");
    ensure(
        mcp || reuse_probe
            || recovery_score
            || auto_score
            || live_codex
            || visible_score
            || engine_score
            || chats
            || mutate
            || contract
            || cli_flags
            || idle
            || release
            || turn
            || mode == Path::new("native")
            || mode == Path::new("native-read"),
        "Choose native or release.",
    )?;
    ensure(!output.exists(), "Choose a new receipt.")?;
    let root = profile.canonicalize()?;
    let mut app = App {
        root: root.clone(),
        // Some packaged formats select the CLI from its symlink name.
        cli: std::path::absolute(cli)?,
        desktop: desktop.canonicalize()?,
        release,
        observations: vec![],
    };
    if cli_flags {
        fs::create_dir_all(root.join("Linux test folder"))?;
        contracts::install_flags_fixture(&root)?;
        let _window = app.open()?;
        return contracts::run_flags(&app, output);
    }
    let seed: Value = serde_json::from_slice(&fs::read(root.join("fixture.json"))?)?;
    ensure(
        seed["schema"] == "amplefile.linux-installed-fixture.v1" && seed["complete"] == true,
        "Supply a completed disposable release fixture.",
    )?;
    if mcp {
        return engine::qualify_tools(&mut app, &seed, output);
    }
    if reuse_probe {
        return engine::reuse(&app, output);
    }
    if recovery_score {
        return engine::recovery(&mut app, &seed, output);
    }
    if auto_score {
        return engine::automation(&mut app, &seed, output);
    }
    if live_codex {
        return engine::live_codex(&mut app, &seed, output);
    }
    if visible_score {
        return engine::visible_reply(&mut app, &seed, output);
    }
    if engine_score {
        return engine::run(&mut app, &seed, output);
    }
    let peer = if turn && !release {
        Some(worker::Provider::start(&root, string(&seed, "nonce")?)?)
    } else {
        None
    };
    if idle {
        idle::enable(&root, string(&seed, "connectedFolderId")?)?;
    }
    let _window = app.open()?;
    if chats {
        return mutations::chats(&app, output);
    }
    if mutate {
        return mutations::run(&app, output);
    }
    if contract {
        return contracts::run(&app, &seed, output);
    }
    if idle {
        return idle::run(&mut app, &_window, &seed, output, two_windows);
    }
    if turn {
        let checks = worker::check(&mut app, &seed)?;
        ensure(
            peer.as_ref()
                .is_none_or(|p| p.seen.load(std::sync::atomic::Ordering::Acquire)),
            "Local model did not receive the released reply.",
        )?;
        let report = json!({"scenario":"PROFILE-01 Linux harness continuation","phase":mode,"desktopSha256":sha(&app.desktop)?,"cliSha256":sha(&app.cli)?,"checks":checks,"steps":app.observations});
        serde_json::to_writer_pretty(
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(output)?,
            &report,
        )?;
        println!("PASS {} on released Chat", mode.display());
        return Ok(());
    }

    let owner = string(&seed, "connectedFolderId")?;
    let chat = string(&seed, "conversationId")?;
    let path = root.join("Linux test folder");
    let chats = app.cli(&["chats", "list", "--connected-folder", owner])?;
    ensure(
        chats["data"]["conversations"]
            .as_array()
            .is_some_and(|v| v.iter().any(|c| c["id"] == chat)),
        "Lost released Chat.",
    )?;
    let messages = app.cli(&[
        "chat",
        "result",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--messages",
        "10",
    ])?;
    let nonce = string(&seed, "nonce")?;
    let expected = format!("Linux fixture completed {nonce}");
    ensure(
        messages["data"]["messages"].as_array().is_some_and(|v| {
            v.iter().any(|m| {
                m["role"] == "assistant"
                    && m["content"].as_str().is_some_and(|p| p.contains(&expected))
            })
        }),
        "Lost released Worker result.",
    )?;
    let requests = app.cli(&["requests", "show", "--request", string(&seed, "requestId")?])?;
    ensure(
        requests["data"]["request"]["state"] == "done",
        "Released request did not stay done.",
    )?;
    let model = app.cli(&[
        "connected-folders",
        "worker",
        "show",
        "--connected-folder",
        owner,
    ])?;
    ensure(
        model["data"]["model"]["provider"] == "pi" && model["data"]["model"]["id"].is_string(),
        "Lost the released Worker model.",
    )?;
    let history = app.cli(&[
        "history",
        "read",
        "--connected-folder",
        owner,
        "--checkpoint",
        string(&seed, "checkpointId")?,
        "--path",
        "worker-created.txt",
    ])?;
    let expected = "Pi's native write tool created this file in the installed Linux app.\n";
    ensure(
        history["data"]["review"]["observation"]["text"] == expected,
        "Released History bytes differ.",
    )?;
    ensure(
        fs::read(path.join("worker-created.txt"))? == expected.as_bytes(),
        "Live Worker bytes differ.",
    )?;
    let note = "The native file manager saved these bytes for the released app.\n";
    let exchange = root.join("rust-journey.json");
    let saved = if mode == Path::new("native") {
        ensure(
            !exchange.exists() && !path.join("rust-journey.txt").exists(),
            "Native phase already ran in this fixture.",
        )?;
        let file = app.cli(&[
            "files",
            "create",
            "--connected-folder",
            owner,
            "--path",
            "rust-journey.txt",
        ])?;
        fs::write(path.join("rust-journey.txt"), note)?;
        let history = app.cli(&[
            "history",
            "save",
            "--connected-folder",
            owner,
            "--label",
            "Native checkpoint",
        ])?;
        let role = app.cli(&[
            "connected-folders",
            "role",
            "set",
            "--connected-folder",
            owner,
            "--purpose",
            "Cross-version local proof",
        ])?;
        ensure(
            role["data"]["role"]["purpose"] == "Cross-version local proof",
            "Role was not saved.",
        )?;
        let saved = json!({"checkpoint":history["data"]["checkpoint"]["checkpointId"],"fileReceipt":file["receiptId"]});
        fs::write(&exchange, serde_json::to_vec(&saved)?)?;
        saved
    } else {
        serde_json::from_slice(&fs::read(&exchange)?)?
    };
    let role = app.cli(&[
        "connected-folders",
        "role",
        "show",
        "--connected-folder",
        owner,
    ])?;
    ensure(
        role["data"]["role"]["purpose"] == "Cross-version local proof",
        "Native Role unreadable.",
    )?;
    let cp = string(&saved, "checkpoint")?;
    let receipt = app.cli(&["receipts", "show", "--id", string(&saved, "fileReceipt")?])?;
    ensure(
        receipt["data"]["state"] == "ok" && receipt["data"]["receipt"]["command"] == "files.create",
        "Native receipt unreadable.",
    )?;
    let read = app.cli(&[
        "history",
        "read",
        "--connected-folder",
        owner,
        "--checkpoint",
        cp,
        "--path",
        "rust-journey.txt",
    ])?;
    ensure(
        read["data"]["review"]["observation"]["text"] == note
            && fs::read(path.join("rust-journey.txt"))? == note.as_bytes(),
        "Native checkpoint or file bytes differ.",
    )?;
    let data = json!({"scenario":"PROFILE-01 Linux release/native/rollback","phase":mode,"desktopSha256":sha(&app.desktop)?,"cliSha256":sha(&app.cli)?,
        "checks":["released Chat and reply","released settled request","released Worker model","released History and live bytes","native portable Role","native receipt","native checkpoint and live bytes"],"steps":app.observations});
    let f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    serde_json::to_writer_pretty(f, &data)?;
    println!(
        "PASS {} profile journey, {} checked CLI responses",
        mode.display(),
        app.observations.len()
    );
    Ok(())
}
