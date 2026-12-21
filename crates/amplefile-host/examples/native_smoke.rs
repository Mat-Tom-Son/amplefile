//! Exercise the locally built desktop and installed CLI with a real external
//! Pi and a loopback-only synthetic provider. The host API is used for teardown.
use amplefile_host::HostClient;
use serde_json::{Value, json};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn require(valid: bool, message: &str) -> Result<()> {
    if valid {
        Ok(())
    } else {
        Err(message.to_owned().into())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Idle,
    Worker,
    Title,
    Suggestions,
}

fn handle_model(
    mut stream: TcpStream,
    nonce: &str,
    command: &str,
    create_id: Uuid,
) -> Result<Call> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut input = BufReader::new(&stream);
    let mut first = String::new();
    // Pi can open a spare connection, then close it unused on Quit.
    if input.read_line(&mut first)? == 0 {
        return Ok(Call::Idle);
    }
    require(
        first.starts_with("POST /v1/chat/completions "),
        "Unexpected model endpoint",
    )?;
    let mut length = 0;
    loop {
        let mut header = String::new();
        input.read_line(&mut header)?;
        if header == "\r\n" {
            break;
        }
        require(
            !header.is_empty() && header.len() < 8192,
            "Invalid model HTTP request",
        )?;
        if let Some((name, v)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = v.trim().parse()?;
        }
    }
    require(
        length > 0 && length < 4 * 1024 * 1024,
        "Invalid model request size",
    )?;
    let mut payload = vec![0; length];
    input.read_exact(&mut payload)?;
    drop(input);
    let body: Value = serde_json::from_slice(&payload)?;
    let turns = body["messages"]
        .as_array()
        .ok_or("Missing model messages")?;
    // The file window can request metadata while the Worker is busy.
    // A title or folder suggestion is never a turn or a tool result.
    if body["tools"].as_array().is_none_or(Vec::is_empty) {
        let content = &turns
            .last()
            .filter(|m| m["role"] == "user")
            .ok_or("Missing metadata prompt")?["content"];
        let prompt = content
            .as_str()
            .or_else(|| content[0]["text"].as_str())
            .ok_or("Expected metadata text")?;
        require(
            prompt.starts_with("Use only the supplied data."),
            "Unexpected tool-free model request",
        )?;
        let (call, reply) = if prompt.contains("Suggest up to four short requests") {
            (
                Call::Suggestions,
                json!({"suggestions":[],"templateIds":[]}),
            )
        } else if prompt.contains("Give this conversation a short descriptive title")
            && prompt.contains(nonce)
        {
            (Call::Title, json!({"title":"Verify a Worker File"}))
        } else {
            return Err("Unexpected metadata request".into());
        };
        let delta = json!({"role":"assistant","content":reply.to_string()});
        // A title or suggestion can be cancelled on Quit. Treat a disconnected
        // metadata client as a counted request, never as a failed Worker call.
        if let Err(e) = respond(&mut stream, delta, "stop")
            && !matches!(
                e.kind(),
                std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset
            )
        {
            return Err(e.into());
        }
        return Ok(call);
    }
    require(
        turns
            .iter()
            .any(|m| m["role"] == "user" && m["content"].to_string().contains(nonce)),
        "Missing fixture prompt",
    )?;
    let last_tool = turns.iter().rev().find(|m| m["role"] == "tool");
    let (delta, reason) = match last_tool {
        None => {
            require(
                body["tools"]
                    .as_array()
                    .is_some_and(|t| t.iter().any(|v| v["function"]["name"] == "bash")),
                "Real harness did not offer bash",
            )?;
            let arguments = json!({
                "command": format!("{command} context --json && {command} files create --connected-folder 'Test Folder' --path worker-created.txt --request-id {create_id} --json"),
                "timeout": 10
            }).to_string();
            (
                json!({
                    "role": "assistant",
                    "tool_calls": [
                        {
                            "index": 0,
                            "id": "call_scope",
                            "type": "function",
                            "function": {
                                "name": "bash",
                                "arguments": arguments
                            }
                        }
                    ]
                }),
                "tool_calls",
            )
        }
        Some(message) => {
            // Pi's tool result can be represented as text or typed content parts.
            let content = match message["content"].as_str() {
                Some(s) => s.to_owned(),
                None => message["content"]
                    .as_array()
                    .ok_or("Invalid tool response")?
                    .iter()
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            let replies = serde_json::Deserializer::from_str(content.trim())
                .into_iter::<Value>()
                .collect::<std::result::Result<Vec<_>, _>>()?;
            require(
                replies.len() == 2
                    && replies[0]["data"]["connectedFolder"]["name"] == "Test Folder",
                "Worker's installed CLI resolved the wrong Connected Folder",
            )?;
            require(
                replies[1]["ok"] == true
                    && replies[1]["command"] == "files.create"
                    && replies[1]["data"]["created"] == true
                    && replies[1]["data"]["safetyCheckpointId"].is_string(),
                "Worker's file creation did not leave a restore point",
            )?;
            (
                json!({"role":"assistant","content":format!("Verified {nonce}")}),
                "stop",
            )
        }
    };
    respond(&mut stream, delta, reason)?;
    Ok(Call::Worker)
}

fn respond(stream: &mut TcpStream, delta: Value, reason: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n"
    )?;
    for (delta, reason) in [(delta, Value::Null), (json!({}), json!(reason))] {
        let event = json!({
            "id": "local-fixture",
            "object": "chat.completion.chunk",
            "created": 1,
            "model": "local",
            "choices": [
                {
                    "index": 0,
                    "delta": delta,
                    "finish_reason": reason
                }
            ]
        });
        write!(stream, "data: {event}\n\n")?;
    }
    let usage = json!({
        "id": "local-fixture",
        "object": "chat.completion.chunk",
        "created": 1,
        "model": "local",
        "choices": [],
        "usage": {
            "prompt_tokens": 16,
            "completion_tokens": 4,
            "total_tokens": 20
        }
    });
    write!(stream, "data: {usage}\n\n")?;
    write!(stream, "data: [DONE]\n\n")?;
    stream.flush()?;
    Ok(())
}

struct App {
    gui: Child,
    state: PathBuf,
}
impl Drop for App {
    fn drop(&mut self) {
        if let Ok(host) = HostClient::connect(&self.state) {
            let _ = host.shutdown();
        }
        let _ = self.gui.kill();
        let _ = self.gui.wait();
        let until = Instant::now() + Duration::from_secs(5);
        while self.state.join("native-host/session").exists() && Instant::now() < until {
            thread::sleep(Duration::from_millis(25));
        }
    }
}
// Use the packaged command, including the separate Local Smoke name. A
// Worker must resolve it from its own PATH, never from the developer's bin.
struct Programs {
    window: PathBuf,
    engine: PathBuf,
    cli: PathBuf,
    name: String,
}

impl Programs {
    fn locate(bin: &Path) -> Result<Self> {
        #[cfg(target_os = "macos")]
        if bin.join("Contents").is_dir() {
            let contents = bin.join("Contents");
            let engine = contents.join("MacOS/amplefile-engine");
            let check = Command::new(&engine).arg("--verify-mac-package").output()?;
            require(
                check.status.success(),
                "The packaged Engine rejected its installation",
            )?;
            let identity: Value = serde_json::from_slice(&check.stdout)?;
            let name = identity["command"].as_str().ok_or("Missing CLI name")?;
            let profile = identity["profile"].as_str().ok_or("Missing app name")?;
            let release = amplefile_core::identity::RELEASE_CLI_COMMAND;
            require(
                (name == release || name == format!("{release}-local-smoke"))
                    && !profile.is_empty()
                    && !profile.contains('/'),
                "Unexpected Mac installation identity",
            )?;
            let cli = contents.join("bin").join(name);
            let window = contents.join("MacOS").join(profile);
            require(
                cli.is_file() && window.is_file(),
                "The packaged window or CLI is missing",
            )?;
            return Ok(Self {
                window,
                engine,
                cli,
                name: name.to_owned(),
            });
        }
        Ok(Self {
            window: bin.join("amplefile-desktop"),
            engine: bin.join("amplefile-engine"),
            cli: bin.join("amplefile"),
            name: amplefile_core::identity::CLI_COMMAND.into(),
        })
    }
}

struct Fixture {
    root: tempfile::TempDir,
    programs: Programs,
    folder: PathBuf,
    state: PathBuf,
    paths: OsString,
}
impl Fixture {
    fn command(&self, binary: &Path) -> Command {
        let mut cmd = Command::new(binary);
        cmd.env_clear();
        for name in [
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "XDG_SESSION_TYPE",
            "DBUS_SESSION_BUS_ADDRESS",
            "XAUTHORITY",
            "LANG",
            "LC_ALL",
            "LIBGL_ALWAYS_SOFTWARE",
            "VK_ICD_FILENAMES",
            "VK_DRIVER_FILES",
        ] {
            if let Some(val) = env::var_os(name) {
                cmd.env(name, val);
            }
        }
        let root = self.root.path();
        cmd.env("HOME", root.join("home"))
            .env("XDG_CONFIG_HOME", root.join("home/.config"))
            .env("XDG_DATA_HOME", root.join("home/.local/share"))
            .env("PI_CODING_AGENT_DIR", root.join("pi"))
            .env("PI_OFFLINE", "1")
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env("PATH", &self.paths)
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &self.state)
            .env("AMPLEFILE_CLI_STATE_DIR", &self.state)
            .env("AMPLEFILE_STATE_DIR", &self.state)
            .current_dir(root);
        #[cfg(target_os = "macos")]
        cmd.env("CFFIXED_USER_HOME", root.join("home"))
            .env("TMPDIR", root);
        cmd
    }
    fn launch(&self, marker: &Path) -> Result<App> {
        let log = self.root.path().join("window.log");
        let child = self
            .command(&self.programs.window)
            .arg(&self.folder)
            .env("AMPLEFILE_BENCHMARK_READY_FILE", marker)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(fs::File::create(&log)?)
            .spawn()?;
        let mut app = App {
            gui: child,
            state: self.state.clone(),
        };
        let until = Instant::now() + Duration::from_secs(45);
        // Xvfb without a window manager may never focus the mapped window.
        let mut focus_tool = env::var_os("AMPLEFILE_TEST_X11_FOCUS");
        loop {
            if let Some(tool) = &focus_tool {
                let result = Command::new(tool)
                    .args([
                        "search",
                        "--onlyvisible",
                        "--name",
                        "AmpleFile",
                        "windowfocus",
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()?;
                if result.success() {
                    focus_tool = None;
                }
            }
            if let Some(status) = app.gui.try_wait()? {
                return Err(
                    format!("Desktop exited {status}: {}", fs::read_to_string(log)?).into(),
                );
            }
            if marker.exists() && HostClient::connect(&self.state).is_ok() {
                return Ok(app);
            }
            if Instant::now() > until {
                return Err(format!(
                    "Window and Engine readiness timed out: {}",
                    fs::read_to_string(log)?
                )
                .into());
            }
            thread::sleep(Duration::from_millis(30));
        }
    }
    // Let the Mac window drain and stop its own Engine. Drop is the
    // fallback for failures before the fixture reaches a normal Quit.
    #[cfg(target_os = "macos")]
    fn quit(&self, mut app: App) -> Result<()> {
        let requested = self.command(&self.programs.window).arg("--quit").status()?;
        require(requested.success(), "The isolated desktop refused Quit")?;
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            if let Some(status) = app.gui.try_wait()? {
                require(status.success(), "Desktop exited with an error")?;
                if !self.state.join("native-host/session").exists() {
                    return Ok(());
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        Err("Timed out waiting for the desktop and Engine to quit".into())
    }

    fn cli(&self, args: &[&str]) -> Result<Value> {
        let out = self
            .command(&self.programs.cli)
            .args(args)
            .arg("--json")
            .output()?;
        let response: Value = serde_json::from_slice(&out.stdout).map_err(|e| {
            format!(
                "Invalid CLI reply: {e}: {}",
                String::from_utf8_lossy(&out.stderr)
            )
        })?;
        require(
            out.status.success() && response["ok"] == true,
            &format!("{} failed: {response}", args.join(" ")),
        )?;
        Ok(response)
    }
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    require(
        args.len() == 3,
        "Usage: native_smoke BIN_DIRECTORY_OR_MAC_APP ABSOLUTE_PI_PATH NEW_RECEIPT.json",
    )?;
    let bin = fs::canonicalize(&args[0])?;
    let pi = fs::canonicalize(&args[1])?;
    let receipt = PathBuf::from(&args[2]);
    require(!receipt.exists(), "Choose a new receipt file")?;
    // Keep the private profile's socket path below the Darwin limit.
    #[cfg(target_os = "macos")]
    let root = tempfile::tempdir_in("/private/tmp")?;
    #[cfg(not(target_os = "macos"))]
    let root = tempfile::tempdir()?;
    let folder = root.path().join("Test Folder");
    let state = root.path().join("profile");
    for dir in [
        &folder,
        &root.path().join("home"),
        &root.path().join("pi"),
        &root.path().join("bin"),
    ] {
        fs::create_dir(dir)?;
    }
    fs::create_dir_all(state.join("native-window"))?;
    fs::write(state.join("native-window/tour-done.json"), b"true")?;
    fs::write(folder.join("keep.txt"), b"known ordinary file\n")?;
    let node = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join("node"))
        .find(|n| n.is_file())
        .ok_or("Install Node for the external Pi fixture")?;
    symlink(fs::canonicalize(node)?, root.path().join("bin/node"))?;
    symlink(&pi, root.path().join("bin/pi"))?;
    let paths = env::join_paths([
        root.path().join("bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ])?;
    let fixture = Fixture {
        root,
        folder,
        state,
        paths,
        programs: Programs::locate(&bin)?,
    };
    let nonce = Uuid::new_v4().to_string();
    let name = nonce.clone();
    let command = fixture.programs.name.clone();
    let create_id = Uuid::new_v4();
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let count = Arc::new(AtomicUsize::new(0));
    let calls = count.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    listener.set_nonblocking(true)?;
    let server = thread::spawn(move || -> std::result::Result<_, String> {
        let (mut titles, mut suggestions) = (0, 0);
        loop {
            let conn = match listener.accept() {
                Ok((conn, _)) => conn,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if stopping.load(Ordering::Acquire) {
                        return Ok((titles, suggestions));
                    }
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            };
            conn.set_nonblocking(false).map_err(|e| e.to_string())?;
            match handle_model(conn, &name, &command, create_id).map_err(|e| e.to_string())? {
                Call::Idle => (),
                Call::Title => titles += 1,
                Call::Suggestions => suggestions += 1,
                Call::Worker => {
                    calls.fetch_add(1, Ordering::Release);
                }
            }
        }
    });
    fs::write(
        fixture.root.path().join("pi/models.json"),
        serde_json::to_vec(&json!({
            "providers": {
                "amplefile-local": {
                    "api": "openai-completions",
                    "apiKey": "synthetic-local-test",
                    "baseUrl": format!("http://{addr}/v1"),
                    "models": [
                        {
                            "id": "local",
                            "name": "Local fixture",
                            "reasoning": false,
                            "input": ["text"],
                            "contextWindow": 32768,
                            "maxTokens": 1024,
                            "cost": {
                                "input": 0,
                                "output": 0,
                                "cacheRead": 0,
                                "cacheWrite": 0
                            }
                        }
                    ]
                }
            }
        }))?,
    )?;
    fs::write(
        fixture.root.path().join("pi/settings.json"),
        br#"{"retry":{"enabled":false}}"#,
    )?;
    let path = fixture.folder.to_str().ok_or("Invalid fixture path")?;
    let first = fixture.root.path().join("first.json");
    let app = fixture.launch(&first)?;
    let token = fs::read(fixture.state.join("native-host/session"))?;
    let register = fixture.cli(&["connected-folders", "register", "--path", path])?;
    let folder_id = register["data"]["connectedFolder"]["id"]
        .as_str()
        .ok_or("Missing registration")?;
    let model = "amplefile-local/local";
    let catalog = fixture.cli(&[
        "connected-folders",
        "worker",
        "show",
        "--connected-folder",
        folder_id,
    ])?;
    require(
        catalog["data"]["availableModels"]
            .as_array()
            .is_some_and(|list| {
                list.iter()
                    .any(|m| m["provider"] == "pi" && m["id"] == model)
            }),
        "Configured external model was missing",
    )?;
    fixture.cli(&[
        "connected-folders",
        "worker",
        "model",
        "--connected-folder",
        folder_id,
        "--provider",
        "pi",
        "--model",
        model,
    ])?;
    let source = fixture.root.path().join("outside.txt");
    fs::write(&source, b"fixture import\n")?;
    fixture.cli(&[
        "files",
        "add",
        "--connected-folder",
        folder_id,
        "--from",
        source.to_str().ok_or("The fixture path must be UTF-8.")?,
    ])?;
    let history = fixture.cli(&[
        "history",
        "save",
        "--connected-folder",
        folder_id,
        "--label",
        "Worker fixture",
    ])?;
    let checkpoint = history["data"]["checkpoint"]["checkpointId"]
        .as_str()
        .ok_or("Missing History checkpoint")?;
    let request_id = Uuid::new_v4().to_string();
    let send_args = [
        "chat",
        "send",
        "--connected-folder",
        folder_id,
        "--new",
        "--message",
        &nonce,
        "--request-id",
        &request_id,
    ];
    let send = fixture.cli(&send_args)?;
    let task = send["data"]["taskId"].as_str().ok_or("Missing task id")?;
    let chat = send["data"]["conversationId"]
        .as_str()
        .ok_or("Missing Chat id")?;
    let wait = fixture.cli(&[
        "chat",
        "wait",
        "--connected-folder",
        folder_id,
        "--task",
        task,
        "--timeout",
        "75",
    ])?;
    require(
        wait["data"]["message"]["content"] == format!("Verified {nonce}"),
        "Unexpected Worker reply",
    )?;
    let replay = fixture
        .command(&fixture.programs.cli)
        .args(send_args)
        .arg("--json")
        .output()?;
    require(
        replay.status.code() == Some(5),
        "Replayed request was accepted",
    )?;
    let calls_before = count.load(Ordering::Acquire);
    require(calls_before == 2, "Expected two loopback model requests")?;
    #[cfg(target_os = "macos")]
    fixture.quit(app)?;
    #[cfg(not(target_os = "macos"))]
    drop(app);
    let second = fixture.root.path().join("second.json");
    let _app = fixture.launch(&second)?;
    require(
        token != fs::read(fixture.state.join("native-host/session"))?,
        "Engine launch token was reused",
    )?;
    let result = fixture.cli(&[
        "chat",
        "result",
        "--connected-folder",
        folder_id,
        "--task",
        task,
    ])?;
    require(
        result["data"]["message"] == wait["data"]["message"],
        "Turn result changed after restart",
    )?;
    let messages = fixture.cli(&[
        "chat",
        "result",
        "--connected-folder",
        folder_id,
        "--conversation",
        chat,
    ])?;
    require(
        messages["data"]["total"] == 2,
        "Portable Chat duplicated or lost messages",
    )?;
    let acts = fixture.cli(&["receipts", "show", "--id", &request_id])?;
    require(acts["data"]["state"] == "ok", "Lost original receipt")?;
    let created = fixture.cli(&["receipts", "show", "--id", &create_id.to_string()])?;
    require(
        created["data"]["state"] == "ok" && created["data"]["command"] == "files.create",
        "Lost the Worker's file creation receipt",
    )?;
    require(
        calls_before == count.load(Ordering::Acquire),
        "Restart dispatched additional model work",
    )?;
    require(
        fs::read(fixture.folder.join("keep.txt"))? == b"known ordinary file\n",
        "Folder contents changed",
    )?;
    let request = wait["data"]["request"]["id"]
        .as_str()
        .ok_or("Missing durable request")?;
    let graph = fixture.cli(&["requests", "show", "--request", request])?;
    require(
        graph["data"]["request"]["taskId"] == task
            && graph["data"]["request"]["turns"][0]["state"] == "succeeded",
        "Lost durable request or task",
    )?;
    let journal = fs::read_to_string(fixture.state.join("turns/turns.jsonl"))?;
    let measured = journal
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|r| r["turnId"] == task && r["status"] == "succeeded")
        .ok_or("Missing settled Worker journal entry")?;
    let usage = &measured["usage"];
    require(
        usage["provider"] == "pi" && usage["inputTokens"] == 32 && usage["outputTokens"] == 8,
        "Two real Pi tool-sequence usage records did not survive restart",
    )?;
    let checks = fixture.cli(&["history", "list", "--connected-folder", folder_id])?;
    require(
        checks["data"]["checkpoints"]
            .as_array()
            .is_some_and(|a| a.iter().any(|r| r["checkpointId"] == checkpoint)),
        "History lost the saved checkpoint",
    )?;
    let worker = fixture.cli(&[
        "connected-folders",
        "worker",
        "show",
        "--connected-folder",
        folder_id,
    ])?;
    require(
        worker["data"]["model"]["provider"] == "pi" && worker["data"]["model"]["id"] == model,
        "Model choice changed on restart",
    )?;
    require(
        fixture.folder.join("worker-created.txt").is_file()
            && fs::read(fixture.folder.join("outside.txt"))? == b"fixture import\n",
        "Worker or imported files did not survive",
    )?;
    #[cfg(target_os = "macos")]
    fixture.quit(_app)?;
    #[cfg(not(target_os = "macos"))]
    drop(_app);
    stop.store(true, Ordering::Release);
    let (titles, suggestions) = server.join().map_err(|_| "Model fixture panicked")??;
    require(
        count.load(Ordering::Acquire) == calls_before,
        "Additional Worker request after restart",
    )?;
    require(titles <= 1, "The Chat was titled twice")?;
    use sha2::{Digest, Sha256};
    let mut hashes = serde_json::Map::new();
    for (exe, program) in [
        ("amplefile-desktop", &fixture.programs.window),
        ("amplefile-engine", &fixture.programs.engine),
        ("amplefile", &fixture.programs.cli),
    ] {
        hashes.insert(
            exe.into(),
            json!(format!("{:x}", Sha256::digest(fs::read(program)?))),
        );
    }
    let proof = json!({
        "scenario": "native-worker-restart",
        "platform": env::consts::OS,
        "architecture": env::consts::ARCH,
        "passed": true,
        "binary_sha256": hashes,
        "measured_at": chrono::Utc::now().to_rfc3339(),
        "build_directory": bin,
        "worker_command": fixture.programs.name,
        "harness": pi,
        "model": "scripted loopback HTTP",
        "model_requests": calls_before,
        "metadata_requests": {"titles":titles,"suggestions":suggestions},
        "turnUsage": usage,
        "first_frame": serde_json::from_slice::<Value>(&fs::read(first)?)?,
        "restart_frame": serde_json::from_slice::<Value>(&fs::read(second)?)?,
        "checks": [
            "desktop renders real folder",
            "host started by window",
            "portable identity",
            "externally installed Pi executes scoped Rust CLI",
            "exact reply",
            "replay refused",
            "rotated token",
            "same message after restart",
            "two portable messages",
            "receipt survived",
            "Worker file creation receipt survived",
            "no model redispatch",
            "original bytes unchanged",
            "saved Worker model",
            "portable file import",
            "Worker file creation with safety checkpoint",
            "History and request survived restart"
        ]
    });
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&receipt)?;
    serde_json::to_writer_pretty(&mut output, &proof)?;
    writeln!(output)?;
    println!("PASS native Worker restart: {}", receipt.display());
    Ok(())
}
