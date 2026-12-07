//! Linux qualification against installed vendor executables. A fresh mount and
//! network namespace contains both the real CLI and a deterministic HTTP model.
//! No account, personal configuration, external network or model spend is used.
use amplefile_engine::{Engine, Harness, TurnRequest, TurnStatus, Uuid};
use serde_json::{Value, json};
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
    for (h, path) in [
        (Harness::Codex, "/tmp/vendor-codex"),
        (Harness::ClaudeCode, "/tmp/vendor-claude"),
    ] {
        if let Some(binary) = h.executable() {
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
        if pair[0] == "--product-bin" {
            for executable in ["amplefile", "amplefile-engine"] {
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
        sandbox
            .arg("--ro-bind")
            .arg(Path::new(&pair[1]).canonicalize()?)
            .arg(dest);
    }
    sandbox.arg("--ro-bind").arg(program).args([
        "/tmp/vendor-lane",
        "--chdir",
        "/tmp",
        "--",
        "/tmp/vendor-lane",
        "check",
    ]);
    let result = sandbox.status()?;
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
        .filter(|b| b["type"] == "tool_result")
        .last();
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
    let answer = if asks_for_tool && !result_ok {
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
        let message = json!({"id":"msg_fixture","type":"message","role":"assistant","model":model,"content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":16,"output_tokens":0}});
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
                            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{}"}}),
                            json!({"type":"content_block_stop","index":0}),
                            json!({"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":4}}),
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
                        json!({"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":{"output_tokens":4}}),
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
        let item = json!({"id":"msg_fixture","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":answer,"annotations":[]}]});
        let resp = json!({"id":"resp_fixture","object":"response","created_at":1000000,"model":model,"status":"completed","output":[item],"usage":{"input_tokens":16,"output_tokens":4,"total_tokens":20}});
        (
            "text/event-stream",
            sse(
                vec![
                    json!({"type":"response.created","response":{"id":"resp_fixture","object":"response","status":"in_progress","output":[]}}),
                    json!({"type":"response.output_item.added","output_index":0,"item":{"id":"msg_fixture","type":"message","role":"assistant","content":[]}}),
                    json!({"type":"response.output_text.delta","item_id":"msg_fixture","output_index":0,"content_index":0,"delta":answer}),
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
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
        reply.len()
    )?;
    stream.flush()
}
fn run() -> io::Result<()> {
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
        if h == Harness::Antigravity {
            let status = engine.probe(h);
            if status.readiness != amplefile_engine::HarnessReadiness::ProtocolReady {
                return Err(io::Error::other(format!(
                    "Antigravity ACP handshake failed: {status:?}"
                )));
            }
            println!(
                "PASS Antigravity {} isolated ACP handshake; Google sign-in and model are untested",
                String::from_utf8_lossy(&version.stdout).trim()
            );
            passed += 1;
            continue;
        }
        let mut previous_session = None;
        for index in 0..2 {
            let before = count.load(Ordering::Relaxed);
            let record = engine.start_worker(
                TurnRequest {
                    id: Uuid::new_v4(),
                    chat_id: format!("chat-{}", h.id()),
                    cwd: cwd.path().into(),
                    harness: h,
                    prompt: if index == 1 && with_tools && h == Harness::ClaudeCode {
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
                    && h == Harness::ClaudeCode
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
                        answers.insert(q.id.clone(), json!("allow"));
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
                        if with_tools && h == Harness::ClaudeCode {
                            println!(
                                "PASS real Claude tool call reached the sibling Rust CLI and returned the pinned Connected Folder id to the model."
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
    }
    if passed == 0 {
        return Err(io::Error::other(
            "Install a supported vendor binary to qualify it.",
        ));
    }
    Ok(())
}
