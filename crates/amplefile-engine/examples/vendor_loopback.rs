//! Linux qualification against installed vendor executables. A fresh mount and
//! network namespace contains both the real CLI and a deterministic HTTP model.
//! No account, personal configuration, external network or model spend is used.
use amplefile_engine::{Engine, Harness, TurnRequest, TurnStatus, Uuid};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let program = env::current_exe()?;
    if program == Path::new("/usr/bin/xdg-open") {
        let name = match args
            .first()
            .and_then(|v| v.to_str())
            .and_then(|v| url::Url::parse(v).ok())
            .and_then(|u| u.host_str().map(str::to_owned))
            .as_deref()
        {
            Some("auth.openai.com") => "codex",
            Some("accounts.google.com") => "antigravity",
            _ => return Err(io::Error::other("Unexpected external sign-in destination.")),
        };
        fs::write(format!("/tmp/login-page-{name}"), b"accepted")?;
        return Ok(());
    }
    if program == Path::new("/tmp/vendor-lane") {
        match args.first().and_then(|s| s.to_str()) {
            Some("check") => return run(),
            Some("app-server") => {
                let url = fs::read_to_string("/tmp/provider-url")?;
                let mut vendor = Command::new("/tmp/vendor-codex");
                vendor.args(args);
                for value in [
                    "model_provider=fixture",
                    "model_providers.fixture.name=Fixture",
                    "model_providers.fixture.wire_api=responses",
                    "model_providers.fixture.requires_openai_auth=false",
                    &format!("model_providers.fixture.base_url={url}/v1"),
                ] {
                    vendor.args(["-c", value]);
                }
                return Err(vendor.exec());
            }
            Some("--acp") => {
                return Err(Command::new("/tmp/vendor-copilot")
                    .args(args)
                    .env(
                        "COPILOT_PROVIDER_BASE_URL",
                        fs::read_to_string("/tmp/provider-url")?,
                    )
                    .env("COPILOT_PROVIDER_TYPE", "anthropic")
                    .env("COPILOT_PROVIDER_API_KEY", "local-fixture-key")
                    .env("COPILOT_MODEL", "claude-sonnet-4-6")
                    .env("COPILOT_OFFLINE", "true")
                    .exec());
            }
            Some("acp") => {
                return Err(Command::new("/tmp/vendor-agy")
                    .args(args)
                    .arg("--disable-telemetry")
                    .exec());
            }
            Some("--print") => {
                return Err(Command::new("/tmp/vendor-claude")
                    .args(args)
                    .env(
                        "ANTHROPIC_BASE_URL",
                        fs::read_to_string("/tmp/provider-url")?,
                    )
                    .env("ANTHROPIC_API_KEY", "local-fixture-key")
                    .env("ENABLE_TOOL_SEARCH", "false")
                    .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
                    .exec());
            }
            _ => return Err(io::Error::other("Unexpected vendor-lane invocation.")),
        }
    }
    if !cfg!(target_os = "linux") {
        return Err(io::Error::other(
            "This qualification lane needs Linux with bubblewrap.",
        ));
    }
    let mut sandbox = Command::new("bwrap");
    let home = env::var_os("HOME").ok_or_else(|| io::Error::other("Missing user home"))?;
    sandbox
        .args([
            "--unshare-user",
            "--unshare-net",
            "--unshare-ipc",
            "--unshare-pid",
            "--die-with-parent",
            "--clearenv",
            "--setenv",
            "PATH",
            "/usr/bin",
            "--setenv",
            "HOME",
        ])
        .arg(&home)
        .args([
            "--ro-bind",
            "/usr",
            "/usr",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--tmpfs",
            "/home",
            "--dir",
        ])
        .arg(&home);
    for path in ["/bin", "/lib", "/lib64"] {
        if Path::new(path).is_dir() {
            sandbox.args(["--ro-bind", path, path]);
        }
    }
    let mut binaries = std::collections::BTreeMap::new();
    let mut receipt = None;
    for (h, path) in [
        (Harness::Codex, "/tmp/vendor-codex"),
        (Harness::ClaudeCode, "/tmp/vendor-claude"),
    ] {
        if let Some(binary) = h.executable() {
            binaries.insert(h.id().to_owned(), binary.clone());
            sandbox
                .arg("--ro-bind")
                .arg(binary.canonicalize()?)
                .arg(path);
        }
    }
    for pair in args.chunks(2) {
        if pair.len() != 2 {
            return Err(io::Error::other(
                "Use --copilot <binary> or --antigravity <binary>.",
            ));
        }
        if pair[0] == "--receipt" {
            receipt = Some(PathBuf::from(&pair[1]));
            continue;
        }
        if pair[0] == "--product-bin" {
            for executable in ["amplefile", "amplefile-engine"] {
                binaries.insert(executable.into(), Path::new(&pair[1]).join(executable));
                sandbox
                    .arg("--ro-bind")
                    .arg(Path::new(&pair[1]).join(executable).canonicalize()?)
                    .arg(format!("/tmp/{executable}"));
            }
            continue;
        }
        let dest = match pair[0].to_str() {
            Some("--copilot") => "/tmp/vendor-copilot",
            Some("--antigravity") => "/tmp/vendor-agy",
            _ => return Err(io::Error::other("Unknown optional vendor.")),
        };
        binaries.insert(
            pair[0].to_string_lossy().trim_start_matches('-').into(),
            PathBuf::from(&pair[1]),
        );
        sandbox
            .arg("--ro-bind")
            .arg(Path::new(&pair[1]).canonicalize()?)
            .arg(dest);
    }
    sandbox
        .arg("--ro-bind")
        .arg(&program)
        .arg("/usr/bin/xdg-open");
    sandbox.arg("--ro-bind").arg(&program).args([
        "/tmp/vendor-lane",
        "--chdir",
        "/tmp",
        "--",
        "/tmp/vendor-lane",
        "check",
    ]);
    let result = if let Some(path) = receipt {
        let output = sandbox.output()?;
        io::stdout().write_all(&output.stdout)?;
        io::stderr().write_all(&output.stderr)?;
        if output.status.success() {
            binaries.insert("qualification_binary".into(), program);
            let mut hashes = std::collections::BTreeMap::new();
            for (name, file) in binaries {
                let mut digest = Sha256::new();
                io::copy(&mut fs::File::open(file)?, &mut digest)?;
                hashes.insert(name, format!("{:x}", digest.finalize()));
            }
            let results = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let result = json!({
                "scenario": "native-harness-protocols",
                "platform": env::consts::OS,
                "architecture": env::consts::ARCH,
                "measuredAt": chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now()).to_rfc3339(),
                "passed": true,
                "source": "crates/amplefile-engine/examples/vendor_loopback.rs",
                "sourceSha256": format!("{:x}",Sha256::digest(include_bytes!("vendor_loopback.rs"))),
                "binarySha256": hashes,
                "realCloudModel": false,
                "isolation": "empty home, cleared credential environment, separate PID, mount and network namespaces, loopback-only scripted HTTP provider",
                "observations": results,
                "reproduce": "cargo run --offline -p amplefile-engine --example vendor_loopback -- --product-bin <native-cli-and-host-directory> --copilot <copilot-executable> --antigravity <agy-executable> --receipt <output.json>"
            });
            let mut f = tempfile::NamedTempFile::new_in(
                path.parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new(".")),
            )?;
            serde_json::to_writer_pretty(&mut f, &result)?;
            writeln!(f)?;
            f.persist(path)?;
        }
        output.status
    } else {
        sandbox.status()?
    };
    if result.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Vendor qualification exited with {result}"
        )))
    }
}
const ANSWER: &str = "amplefile-loopback-verified";
const INSTRUCTION: &str = "amplefile-fixture-worker-instruction";
const PURPOSE: &str = "amplefile-fixture-role-purpose";
fn sse(events: Vec<Value>, kind: &str) -> String {
    events
        .iter()
        .map(|v| {
            format!(
                "event: {}\ndata: {}\n\n",
                v[kind].as_str().unwrap_or("message"),
                v
            )
        })
        .collect()
}
fn serve(mut stream: TcpStream, count: &AtomicUsize) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    reader
        .get_mut()
        .set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut start = String::new();
    reader.read_line(&mut start)?;
    let path = start.split_whitespace().nth(1).unwrap_or("");
    let mut size = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((key, val)) = line.split_once(':')
            && key.eq_ignore_ascii_case("content-length")
        {
            size = val.trim().parse::<usize>().unwrap_or(0);
        }
    }
    if size > 4 * 1024 * 1024 {
        return Err(io::Error::other("Fixture request too large"));
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes)?;
    let body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    if let Ok(h) = fs::read_to_string("/tmp/current-harness")
        && let Some(tools) = body["tools"].as_array()
    {
        let mut names = std::collections::BTreeSet::new();
        for t in tools {
            if let Some(n) = t["name"]
                .as_str()
                .or_else(|| t["function"]["name"].as_str())
                .filter(|s| s.contains("amplefile"))
            {
                names.insert(n.to_string());
                if let Some(members) = t["tools"].as_array() {
                    for m in members {
                        if let Some(member) = m["name"].as_str() {
                            names.insert(format!("{n}.{member}"));
                        }
                    }
                }
            }
        }
        if !names.is_empty() {
            fs::write(format!("/tmp/offered-{}", h), serde_json::to_vec(&names)?)?;
        }
    }
    let model = body["model"].as_str().unwrap_or("fixture");
    let received = String::from_utf8_lossy(&bytes);
    let asks_for_tool = received.contains("amplefile-loopback-tool-gate");
    let tool_result = body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_array())
        .flatten()
        .rfind(|b| b["type"] == "tool_result");
    let expected = fs::read_to_string("/tmp/mcp-folder-id").unwrap_or_default();
    let result_ok = tool_result.is_some_and(|b| {
        let content = b["content"].to_string();
        !expected.is_empty()
            && content.contains(&expected)
            && content.contains("context")
            && b["is_error"] != true
    });
    let mcp_tool = body["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["name"].as_str())
        .find(|s| s.contains("amplefile") && s.ends_with("folder_context"));
    let steering = received.contains("amplefile-steer-first");
    let updated = received.contains("amplefile-steer-new-instruction");
    let answer = if updated {
        "New instructions reached the model."
    } else if asks_for_tool && !result_ok {
        "No successful registered folder_context tool result."
    } else if received.contains(INSTRUCTION) && received.contains(PURPOSE) {
        ANSWER
    } else {
        "Missing the scoped instructions or Role"
    };
    let (kind, reply) = if path.starts_with("/v1/messages/count_tokens") {
        ("application/json", json!({"input_tokens":16}).to_string())
    } else if path.starts_with("/v1/messages") {
        count.fetch_add(1, Ordering::Relaxed);
        let message = json!({
            "id": "msg_fixture",
            "type": "message",
            "role": "assistant",
            "model": model,
            "content": [],
            "stop_reason": null,
            "stop_sequence": null,
            "usage": {
                "input_tokens": 16,
                "output_tokens": 0
            }
        });
        if asks_for_tool
            && tool_result.is_none()
            && let Some(name) = mcp_tool
        {
            let tool =
                json!({"type":"tool_use","id":"toolu_amplefile_fixture","name":name,"input":{}});
            if body["stream"] == true {
                (
                    "text/event-stream",
                    sse(
                        vec![
                            json!({"type":"message_start","message":message}),
                            json!({"type":"content_block_start","index":0,"content_block":tool}),
                            json!({
                                "type": "content_block_delta",
                                "index": 0,
                                "delta": {
                                    "type": "input_json_delta",
                                    "partial_json": "{}"
                                }
                            }),
                            json!({"type":"content_block_stop","index":0}),
                            json!({
                                "type": "message_delta",
                                "delta": {
                                    "stop_reason": "tool_use",
                                    "stop_sequence": null
                                },
                                "usage": {
                                    "output_tokens": 4
                                }
                            }),
                            json!({"type":"message_stop"}),
                        ],
                        "type",
                    ),
                )
            } else {
                let mut full = message;
                full["content"] = json!([tool]);
                full["stop_reason"] = "tool_use".into();
                ("application/json", full.to_string())
            }
        } else if body["stream"] == true {
            (
                "text/event-stream",
                sse(
                    vec![
                        json!({"type":"message_start","message":message}),
                        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
                        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":answer}}),
                        json!({"type":"content_block_stop","index":0}),
                        json!({
                            "type": "message_delta",
                            "delta": {
                                "stop_reason": "end_turn",
                                "stop_sequence": null
                            },
                            "usage": {
                                "output_tokens": 4
                            }
                        }),
                        json!({"type":"message_stop"}),
                    ],
                    "type",
                ),
            )
        } else {
            let mut full = message;
            full["content"] = json!([{"type":"text","text":answer}]);
            full["stop_reason"] = "end_turn".into();
            ("application/json", full.to_string())
        }
    } else if path.starts_with("/v1/responses") {
        count.fetch_add(1, Ordering::Relaxed);
        let item = json!({
            "id": "msg_fixture",
            "type": "message",
            "role": "assistant",
            "status": "completed",
            "content": [
                {
                    "type": "output_text",
                    "text": answer,
                    "annotations": []
                }
            ]
        });
        let resp = json!({
            "id": "resp_fixture",
            "object": "response",
            "created_at": 1000000,
            "model": model,
            "status": "completed",
            "output": [item],
            "usage": {
                "input_tokens": 16,
                "output_tokens": 4,
                "total_tokens": 20
            }
        });
        (
            "text/event-stream",
            sse(
                vec![
                    json!({
                        "type": "response.created",
                        "response": {
                            "id": "resp_fixture",
                            "object": "response",
                            "status": "in_progress",
                            "output": []
                        }
                    }),
                    json!({
                        "type": "response.output_item.added",
                        "output_index": 0,
                        "item": {
                            "id": "msg_fixture",
                            "type": "message",
                            "role": "assistant",
                            "content": []
                        }
                    }),
                    json!({
                        "type": "response.output_text.delta",
                        "item_id": "msg_fixture",
                        "output_index": 0,
                        "content_index": 0,
                        "delta": answer
                    }),
                    json!({"type":"response.output_item.done","output_index":0,"item":item}),
                    json!({"type":"response.completed","response":resp}),
                ],
                "type",
            ),
        )
    } else {
        write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return Ok(());
    };
    if (received.contains("amplefile-loopback-stop-gate") || (steering && !updated))
        && !path.contains("count_tokens")
    {
        let boundary = reply
            .find("event: content_block_stop")
            .or_else(|| reply.find("event: response.output_item.done"))
            .unwrap_or(0);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            reply.len(),
            &reply[..boundary]
        )?;
        stream.flush()?;
        if steering {
            let until = Instant::now() + Duration::from_secs(12);
            while !Path::new("/tmp/steer-sent").is_file() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
        } else {
            std::thread::sleep(Duration::from_secs(6));
        }
        stream.write_all(&reply.as_bytes()[boundary..])?;
        return stream.flush();
    }
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    )?;
    stream.flush()
}
fn run() -> io::Result<()> {
    let home = std::path::PathBuf::from(
        env::var_os("HOME").ok_or_else(|| io::Error::other("No fixture home."))?,
    );
    if fs::read_dir(&home)?.next().is_some()
        || env::vars_os().any(|(k, _)| {
            let key = k.to_string_lossy();
            ["TOKEN", "API_KEY", "AUTH", "COOKIE", "CREDENTIAL", "SSH_"]
                .iter()
                .any(|needle| key.contains(needle))
        })
    {
        return Err(io::Error::other(
            "This lane must start inside an empty HOME without inherited credential variables.",
        ));
    }
    println!("PASS isolated empty HOME and clear credential environment.");

    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    fs::write(
        "/tmp/provider-url",
        format!("http://{}", listener.local_addr()?),
    )?;
    let count = Arc::new(AtomicUsize::new(0));
    let incoming = count.clone();
    std::thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let c = incoming.clone();
            std::thread::spawn(move || {
                let _ = serve(socket, &c);
            });
        }
    });
    let profile = tempfile::tempdir()?;
    let cwd = tempfile::tempdir()?;
    let folder = amplefile_core::Registry::connect(profile.path(), cwd.path())?;
    amplefile_core::set_worker_instructions(profile.path(), &folder.id, INSTRUCTION, false)?;
    amplefile_core::change_role(
        &folder,
        Some(amplefile_core::RoleFields {
            purpose: Some(PURPOSE.to_owned()),
            ..Default::default()
        }),
    )?;
    fs::write("/tmp/mcp-folder-id", &folder.id)?;
    let with_tools = Path::new("/tmp/amplefile-engine").is_file();
    let program = PathBuf::from("/tmp/vendor-lane");
    let known = [
        (Harness::Copilot, "/tmp/vendor-copilot"),
        (Harness::Antigravity, "/tmp/vendor-agy"),
        (Harness::ClaudeCode, "/tmp/vendor-claude"),
        (Harness::Codex, "/tmp/vendor-codex"),
    ];
    let engine = Engine::open_with_programs(
        profile.path(),
        known
            .iter()
            .filter(|(_, p)| Path::new(p).exists())
            .map(|(h, _)| (*h, program.clone()))
            .collect::<HashMap<_, _>>(),
    )?;
    let mut passed = 0;
    for (h, path) in known {
        if !Path::new(path).is_file() {
            eprintln!("SKIP {} is absent", h.label());
            continue;
        }
        let version = Command::new(path).arg("--version").output()?;
        if matches!(h, Harness::Codex | Harness::Antigravity) {
            let op = engine
                .setup(h, amplefile_engine::SetupRequest::SignIn)?
                .ok_or_else(|| io::Error::other("Missing setup operation."))?;
            let end = Instant::now() + Duration::from_secs(35);
            let marker = format!("/tmp/login-page-{}", h.id());
            loop {
                let state = engine
                    .setup_state(h)
                    .ok_or_else(|| io::Error::other("Sign-in ended before the external page."))?;
                if Path::new(&marker).exists()
                    && (h == Harness::Codex || state.phase == amplefile_engine::SetupPhase::Code)
                {
                    break;
                }
                if state.phase == amplefile_engine::SetupPhase::Failed || Instant::now() >= end {
                    return Err(io::Error::other(format!(
                        "{} sign-in never reached its validated page: {:?}",
                        h.label(),
                        state.error
                    )));
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            if h==Harness::Antigravity && engine.setup(h,amplefile_engine::SetupRequest::SubmitCode{id:op.id,code:"https://antigravity.google/oauth-callback?state=another-session&code=fixture".into()}).is_ok(){return Err(io::Error::other("Accepted an unrelated callback."));}
            engine.setup(h, amplefile_engine::SetupRequest::Cancel { id: op.id })?;
            while engine.setup_state(h).is_some() {
                if Instant::now() >= end {
                    return Err(io::Error::other("Sign-in did not cancel."));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            println!(
                "PASS real {} started sign-in, validated its vendor page and cancelled in a clean profile without exchanging credentials.",
                h.label()
            );
        }
        if h == Harness::Antigravity {
            let status = engine.probe(h);
            if status.readiness != amplefile_engine::HarnessReadiness::ProtocolReady {
                return Err(io::Error::other(format!(
                    "Antigravity ACP handshake failed: {status:?}"
                )));
            }
            println!(
                "PASS Antigravity {} isolated ACP handshake; successful signed-in Google inference is untested",
                String::from_utf8_lossy(&version.stdout).trim()
            );
            passed += 1;
            continue;
        }
        fs::write("/tmp/current-harness", h.id())?;
        let mut previous_session = None;
        let mut first_cost = None;
        for index in 0..2 {
            let before = count.load(Ordering::Relaxed);
            let record = engine.start_worker(
                TurnRequest {
                    id: Uuid::new_v4(),
                    chat_id: format!("chat-{}", h.id()),
                    cwd: cwd.path().into(),
                    harness: h,
                    prompt: if index == 1
                        && with_tools
                        && matches!(h, Harness::ClaudeCode | Harness::Copilot)
                    {
                        "amplefile-loopback-tool-gate: use the AmpleFile tool for this folder."
                    } else {
                        "Return the fixture reply."
                    }
                    .into(),
                    model: (h != Harness::Copilot).then(|| {
                        match h {
                            Harness::ClaudeCode => "claude-sonnet-4-6",
                            _ => "gpt-5",
                        }
                        .into()
                    }),
                },
                &folder.id,
            )?;
            let end = Instant::now() + Duration::from_secs(35);
            loop {
                let r = engine.get(record.request.id)?;
                if let Some(pending) = &r.interaction
                    && index == 1
                    && with_tools
                    && matches!(h, Harness::ClaudeCode | Harness::Copilot)
                {
                    // The isolated acceptance fixture acts as the person choosing this one read.
                    if !pending
                        .questions
                        .iter()
                        .all(|q| q.prompt.contains("folder_context"))
                    {
                        return Err(io::Error::other(
                            "Unexpected vendor permission in the isolated tool fixture.",
                        ));
                    }
                    let mut answers = serde_json::Map::new();
                    for q in &pending.questions {
                        let allow = q
                            .options
                            .iter()
                            .find(|v| {
                                v.id == "allow"
                                    || v.id == "allow_once"
                                    || v.label.to_lowercase().contains("allow once")
                            })
                            .ok_or_else(|| {
                                io::Error::other(
                                    "Fixture could not identify a one-time read permission.",
                                )
                            })?;
                        answers.insert(q.id.clone(), json!(allow.id));
                    }
                    let _ = engine.answer_interaction(
                        r.request.id,
                        &pending.id,
                        Value::Object(answers),
                    );
                }
                if r.status.is_terminal() {
                    if r.status != TurnStatus::Succeeded
                        || !r.reply.contains(ANSWER)
                        || count.load(Ordering::Relaxed) <= before
                    {
                        return Err(io::Error::other(format!(
                            "{} {:?}, local requests {}, output {:?}, error {:?}",
                            h.label(),
                            r.status,
                            count.load(Ordering::Relaxed) - before,
                            r.reply,
                            r.error
                        )));
                    }
                    if matches!(h, Harness::ClaudeCode | Harness::Codex) {
                        let usage = r.usage.as_ref().ok_or_else(|| {
                            io::Error::other(format!("{} did not return per-turn usage", h.label()))
                        })?;
                        let expected = if index == 1 && h == Harness::ClaudeCode && with_tools {
                            2
                        } else {
                            1
                        };
                        if usage.input_tokens != 16 * expected
                            || usage.output_tokens != 4 * expected
                        {
                            return Err(io::Error::other(format!(
                                "{} unexpected per-turn usage {usage:?} expected {expected} rounds",
                                h.label()
                            )));
                        }
                        if h == Harness::ClaudeCode {
                            let cost = usage.amount_usd.ok_or_else(|| {
                                io::Error::other("Claude did not attribute its measured cost.")
                            })?;
                            if let Some(per_round) = first_cost
                                && f64::abs(cost - per_round * expected as f64) > 1e-10
                            {
                                return Err(io::Error::other(format!(
                                    "Resumed Claude ledger double-counted: cost={cost}, first={per_round}, rounds={expected}"
                                )));
                            }
                            first_cost = Some(cost);
                        }
                        let record =
                            engine.request(r.request_id.as_deref().ok_or_else(|| {
                                io::Error::other("Missing request id for the settled turn.")
                            })?)?;
                        if record["record"]["usage"]["inputTokens"] != usage.input_tokens {
                            return Err(io::Error::other("Request and turn usage disagree."));
                        }
                        println!(
                            "PASS {} turn {}: {} input, {} output tokens, USD {:?}.",
                            h.label(),
                            index + 1,
                            usage.input_tokens,
                            usage.output_tokens,
                            usage.amount_usd
                        );
                    }
                    if index == 0 {
                        previous_session = r.session_id;
                    } else {
                        if r.session_id.is_none() || r.session_id != previous_session {
                            return Err(io::Error::other(
                                "Vendor session changed during continuation.",
                            ));
                        }
                        println!(
                            "PASS {} {} isolated real binary, scoped instructions and Role at the model, two replies in the same resumed session and saved outcomes",
                            h.label(),
                            String::from_utf8_lossy(&version.stdout)
                                .lines()
                                .next()
                                .unwrap_or_default()
                        );
                        if with_tools {
                            let names = fs::read_to_string(format!("/tmp/offered-{}", h.id()))
                                .unwrap_or_else(|_| "[]".into());
                            println!(
                                "OBSERVED {} advertised product tools at the private model peer: {}",
                                h.label(),
                                names
                            );
                        }
                        if with_tools && matches!(h, Harness::ClaudeCode | Harness::Copilot) {
                            println!(
                                "PASS real {} tool call reached the sibling Rust CLI and returned the pinned Connected Folder id to the model.",
                                h.label()
                            );
                        }
                        passed += 1;
                    }
                    break;
                }
                if Instant::now() >= end {
                    engine.shutdown();
                    return Err(io::Error::other(format!(
                        "{} timed out, local requests {}",
                        h.label(),
                        count.load(Ordering::Relaxed) - before
                    )));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        if matches!(h, Harness::Codex | Harness::ClaudeCode) {
            let chat = format!("chat-{}", h.id());
            let start = engine.compact(Uuid::new_v4(), Some(&folder.id), &chat, None)?;
            let end = Instant::now() + Duration::from_secs(35);
            loop {
                let r = engine.get(start.request.id)?;
                if r.status.is_terminal() {
                    if r.status != TurnStatus::Succeeded {
                        return Err(io::Error::other(format!(
                            "{} compaction returned {:?}: {:?}",
                            h.label(),
                            r.status,
                            r.error
                        )));
                    }
                    println!(
                        "PASS real {} confirmed native context compaction in the resumed Chat.",
                        h.label()
                    );
                    break;
                }
                if Instant::now() > end {
                    engine.stop(r.request.id)?;
                    return Err(io::Error::other(format!(
                        "{} timed out on compaction.",
                        h.label()
                    )));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if matches!(h, Harness::Codex | Harness::ClaudeCode) {
            let _ = fs::remove_file("/tmp/steer-sent");
            let started = engine.start_worker(
                TurnRequest {
                    id: Uuid::new_v4(),
                    chat_id: format!("chat-steer-{}", h.id()),
                    cwd: cwd.path().into(),
                    harness: h,
                    prompt: "amplefile-steer-first".into(),
                    model: if h == Harness::Codex {
                        Some("gpt-5".into())
                    } else {
                        None
                    },
                },
                &folder.id,
            )?;
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                let r = engine.get(started.request.id)?;
                if r.can_steer && !r.reply.is_empty() {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::other("The steer gate never streamed."));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let receipt = Uuid::new_v4();
            engine.steer(
                receipt,
                Some(&folder.id),
                started.request.id,
                "amplefile-steer-new-instruction",
            )?;
            fs::write("/tmp/steer-sent", b"ready")?;
            loop {
                let r = engine.get(started.request.id)?;
                if r.status.is_terminal() {
                    let chat = amplefile_core::read_chat(cwd.path(), &r.request.chat_id)?;
                    if r.status != TurnStatus::Succeeded
                        || !r.reply.contains("New instructions reached the model.")
                        || chat.len() != 3
                        || chat[1].id != format!("{receipt}-steer")
                        || chat[2].id != r.assistant_message_id()
                    {
                        return Err(io::Error::other(format!(
                            "Steer did not reach the model and the stable transcript in order: {:?} {:?}",
                            r.status, r.reply
                        )));
                    }
                    println!(
                        "PASS real {} steering was acknowledged midstream, reached the model and settled the original turn with the ordered transcript.",
                        h.label()
                    );
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::other("The steered turn did not settle."));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let baseline = count.load(Ordering::Relaxed);
        let r = engine.start_worker(
            TurnRequest {
                id: Uuid::new_v4(),
                chat_id: format!("chat-stop-{}", h.id()),
                cwd: cwd.path().into(),
                harness: h,
                prompt: "amplefile-loopback-stop-gate".into(),
                model: if h == Harness::Copilot {
                    None
                } else {
                    Some(
                        if h == Harness::Codex {
                            "gpt-5"
                        } else {
                            "claude-sonnet-4-6"
                        }
                        .into(),
                    )
                },
            },
            &folder.id,
        )?;
        let end = Instant::now() + Duration::from_secs(30);
        let mut contacted = None;
        let partial = loop {
            let v = engine.get(r.request.id)?;
            if !v.reply.is_empty() {
                break v.reply;
            }
            if count.load(Ordering::Relaxed) > baseline {
                let begin = contacted.get_or_insert_with(Instant::now);
                if begin.elapsed() > Duration::from_secs(2) {
                    break String::new();
                }
            }
            if v.status.is_terminal() || Instant::now() > end {
                return Err(io::Error::other(format!(
                    "{} did not start its real cancellation turn: {:?}",
                    h.label(),
                    v.error
                )));
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let stop_at = Instant::now();
        engine.stop(r.request.id)?;
        loop {
            let v = engine.get(r.request.id)?;
            if v.status.is_terminal() {
                if v.status != TurnStatus::Stopped
                    || !v.reply.starts_with(&partial)
                    || (h == Harness::Codex && partial.is_empty())
                {
                    return Err(io::Error::other(format!(
                        "{} did not retain its stopped turn: {v:?}",
                        h.label()
                    )));
                }
                println!(
                    "PASS real {} Stop while the local provider stream was open, drained in {} ms, {} bytes retained.",
                    h.label(),
                    stop_at.elapsed().as_millis(),
                    v.reply.len()
                );
                break;
            }
            if stop_at.elapsed() > Duration::from_secs(4) {
                return Err(io::Error::other(
                    "Stop did not drain the vendor before provider completion.",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    if passed == 0 {
        return Err(io::Error::other(
            "Install a supported vendor binary to qualify it.",
        ));
    }
    Ok(())
}
