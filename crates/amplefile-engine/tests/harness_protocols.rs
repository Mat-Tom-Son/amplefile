//! The same Rust executable is the external, deterministic protocol peer when
//! the Engine launches it with vendor arguments. No provider or credentials are used.
use amplefile_engine::{
    Engine, Harness, HarnessReadiness, TurnRecord, TurnRequest, TurnStatus, Uuid,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[path = "fixtures/protocol_peer.rs"]
mod protocol_peer;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "fixtures/slow_share.rs"]
mod slow_share;
use protocol_peer::{emit, peer};
#[path = "fixtures/product_tools.rs"]
mod product_tools;
use product_tools::product_tools;
#[path = "fixtures/automation_suite.rs"]
mod automation_suite;
use automation_suite::automation_suite;

// A deadline diagnoses a stuck fixture. Readiness comes from the Engine
// record or the fixture's signal, and a busy runner can extend the budget.
fn fixture_timeout() -> Duration {
    let scale = env::var("AMPLEFILE_TEST_TIMEOUT_SCALE").map_or(1, |value| {
        value
            .parse::<u32>()
            .ok()
            .filter(|scale| (1..=100).contains(scale))
            .expect("AMPLEFILE_TEST_TIMEOUT_SCALE must be an integer from 1 to 100")
    });
    Duration::from_secs(60) * scale
}

fn background_fixture_gate(name: &str) {
    let deadline = Instant::now() + fixture_timeout();
    while !Path::new(name).is_file() {
        assert!(Instant::now() < deadline, "Missing fixture signal {name}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// Catalog queries probe every harness. An omitted program falls back to
// the developer's installed executable, even with a private HOME.
fn catalog_programs(state: &Path, available: &[Harness]) -> HashMap<Harness, PathBuf> {
    let peer = env::current_exe().unwrap();
    let mut programs = HashMap::new();
    for harness in Harness::ALL {
        let path = if available.contains(&harness) {
            peer.clone()
        } else {
            state.join("missing").join(harness.id())
        };
        programs.insert(harness, path);
    }
    programs
}

fn request(cwd: &Path, harness: Harness, msg: &str) -> TurnRequest {
    TurnRequest {
        id: Uuid::new_v4(),
        chat_id: format!("chat-{}", harness.id()),
        cwd: cwd.into(),
        harness,
        prompt: msg.into(),
        model: None,
    }
}
fn wait(engine: &Engine, id: Uuid, done: impl Fn(&TurnRecord) -> bool) -> TurnRecord {
    let deadline = Instant::now() + fixture_timeout();
    loop {
        let record = engine.get(id).unwrap();
        if done(&record) {
            return record;
        }
        assert!(Instant::now() < deadline, "Timeout: {record:?}");
        std::thread::sleep(Duration::from_millis(8));
    }
}
fn child_protocol_suite() {
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path().join("files");
    fs::create_dir(&cwd).unwrap();
    let state = scratch.path().join("state");
    let folder = amplefile_core::Registry::connect(&state, &cwd).unwrap().id;
    let programs = Harness::ALL
        .into_iter()
        .map(|h| (h, env::current_exe().unwrap()))
        .collect();
    let engine = Engine::open_with_programs(&state, programs).unwrap();
    for h in [Harness::Codex, Harness::Antigravity] {
        let turn = request(&cwd, h, "inspect child protocol");
        let id = turn.id;
        engine.start_worker(turn, &folder).unwrap();
        if h == Harness::Codex {
            let running = wait(&engine, id, |r| r.interaction.is_some());
            assert_eq!(running.native_question.as_deref(), Some("reviewer"));
            assert_eq!(
                engine
                    .child_chats(std::slice::from_ref(&folder))
                    .unwrap()
                    .iter()
                    .filter(|c| c.status == "Question")
                    .count(),
                1
            );
            engine
                .answer_interaction(
                    id,
                    &running.interaction.unwrap().id,
                    json!({"format":"Text"}),
                )
                .unwrap();
        }
        let finished = wait(&engine, id, |r| r.status.is_terminal());
        assert_eq!(finished.status, TurnStatus::Succeeded);
        assert_eq!(finished.reply, "Hello");
        let children = finished.native_children;
        if h == Harness::Codex {
            assert_eq!(children.len(), 2);
            assert_eq!(children[1].parent.as_deref(), Some("reader"));
            let steps = &children[1].steps;
            assert!(
                steps
                    .iter()
                    .any(|s| { s.title == "Command" && s.text == "printf 'Check the figures'" })
            );
            assert!(steps.iter().any(|s| {
                s.title == "File Change" && s.text == "- draft figures\n+ verified figures"
            }));
        } else {
            assert_eq!(children.len(), 1);
            assert_eq!(children[0].title, "Reviewer");
        }
        let last = children.last().unwrap();
        assert_eq!(last.status, "Done");
        assert!(last.steps.iter().any(|s| s.text == "Child-only result"));
        assert!(
            children
                .iter()
                .all(|c| c.id != "unrelated" && c.status == "Done")
        );
        println!(
            "PASS {} native child transcript, scoped identity and completion.",
            h.label()
        );
    }
    engine.shutdown();
}

fn suite() {
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path().join("files");
    fs::create_dir(&cwd).unwrap();
    let state = scratch.path().join("state");
    let pin = amplefile_core::Registry::connect(&state, &cwd).unwrap().id;
    let exe = env::current_exe().unwrap();
    let paths = Harness::ALL
        .into_iter()
        .map(|h| (h, exe.clone()))
        .collect::<HashMap<_, _>>();
    let engine = Engine::open_with_programs(&state, paths.clone()).unwrap();
    assert!(Engine::open(&state).is_err(), "only one owner may dispatch");
    for harness in Harness::ALL {
        let first = request(&cwd, harness, "hello");
        let id = first.id;
        assert!(
            engine
                .start_worker(first.clone(), "another-identity")
                .is_err()
        );
        let initial = engine.start_worker(first.clone(), &pin).unwrap();
        assert_eq!(initial.request.id, id);
        let r = wait(&engine, id, |r| r.status.is_terminal());
        assert_eq!(r.status, TurnStatus::Succeeded, "{r:?}");
        assert_eq!(r.reply, "Hello");
        if harness == Harness::Codex {
            assert_eq!(
                r.context_usage,
                Some(amplefile_engine::ChatContextUsage {
                    used: 8,
                    capacity: Some(65536)
                })
            );
        }
        let projected = engine.recorded_turn(&id.to_string(), Some(&pin)).unwrap();
        let rollup =
            engine.request(r.request_id.as_ref().unwrap()).unwrap()["record"]["usage"].clone();
        let expected = match harness {
            Harness::Codex => Some((7, 6, None)),
            Harness::ClaudeCode => Some((9, 6, Some(0.25))),
            Harness::Pi => Some((18, 12, Some(0.25))),
            Harness::Antigravity => Some((16, 6, None)),
            Harness::Copilot => None,
        };
        if let Some((input, output, cost)) = expected {
            let u = r.usage.as_ref().unwrap();
            assert_eq!(
                (u.input_tokens, u.output_tokens, u.amount_usd),
                (input, output, cost)
            );
            assert_eq!(projected["usage"], serde_json::to_value(u).unwrap());
            assert_eq!(rollup["turns"], 1);
            assert_eq!(rollup["inputTokens"], input);
            assert_eq!(rollup["amountUsdComplete"], cost.is_some());
        } else {
            assert!(r.usage.is_none());
            assert_eq!(rollup["turns"], 0);
        }

        assert!(r.session_id.is_some());
        assert_eq!(
            engine.start(first.clone()).unwrap().status,
            TurnStatus::Succeeded
        );
        let messages: Vec<_> = amplefile_core::read_chat(&cwd, &first.chat_id)
            .unwrap()
            .into_iter()
            .filter(|m| m.kind.as_deref() != Some("conversation_title"))
            .collect();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].id, r.user_message_id());
        assert_eq!(messages[1].id, r.assistant_message_id());
        assert_eq!(messages[1].details["turnId"], id.to_string());
        let mut altered = first;
        altered.prompt = "different".into();
        assert!(engine.start(altered).is_err());
        let second = request(&cwd, harness, "second");
        let id = second.id;
        engine.start(second).unwrap();
        let again = wait(&engine, id, |r| r.status.is_terminal());
        assert_eq!(
            again.session_id, r.session_id,
            "{harness:?} lost its thread"
        );
        assert_eq!(again.status, TurnStatus::Succeeded, "{again:?}");
        println!(
            "PASS {} accepted a turn, streamed the correct result, replayed its receipt and resumed its session.",
            harness.label()
        );
    }
    for (msg, expected) in [
        ("fail", TurnStatus::Failed),
        ("disconnect", TurnStatus::Failed),
        ("wait", TurnStatus::Stopped),
    ] {
        let request = request(&cwd, Harness::Codex, msg);
        let id = request.id;
        engine.start(request.clone()).unwrap();
        if msg == "wait" {
            wait(&engine, id, |r| r.reply == "Hel");
            assert!(
                engine
                    .start(TurnRequest {
                        id: Uuid::new_v4(),
                        ..request.clone()
                    })
                    .is_err()
            );
            engine.stop(id).unwrap();
        }
        let r = wait(&engine, id, |r| r.status.is_terminal());
        assert_eq!(r.status, expected);
        assert_eq!(r.reply, "Hel");
    }
    assert_eq!(
        fs::read_to_string(cwd.join("harness-calls"))
            .unwrap()
            .lines()
            .count(),
        5
    );
    let mut cross = request(&cwd, Harness::Codex, "carry history");
    cross.chat_id = "chat-claudeAgent".into();
    let id = cross.id;
    engine.start_worker(cross, &pin).unwrap();
    assert_eq!(
        wait(&engine, id, |r| r.status.is_terminal()).status,
        TurnStatus::Succeeded
    );
    let catalog = engine.model_catalog(true);
    assert_eq!(
        catalog.iter().filter(|p| p.ready()).count(),
        5,
        "{catalog:?}"
    );
    assert_eq!(
        engine.resolve_model(None, None).unwrap().model,
        "claude-test"
    );
    let make = |id, model: &str| amplefile_engine::ModelChoice {
        id,
        model: model.into(),
        thinking: None,
    };
    engine
        .choose_model(Some(&pin), None, Some(make(Harness::Codex, "deep")))
        .unwrap();
    assert_eq!(
        engine
            .resolve_model(Some("another-folder"), None)
            .unwrap()
            .model,
        "claude-test"
    );
    assert_eq!(
        engine
            .set_thinking(&pin, "high")
            .unwrap()
            .thinking
            .as_deref(),
        Some("high")
    );
    assert!(engine.set_thinking(&pin, "invalid").is_err());
    engine
        .choose_model(
            Some(&pin),
            Some("other-chat"),
            Some(make(Harness::Codex, "fast")),
        )
        .unwrap();
    assert_eq!(
        engine
            .resolve_model(Some(&pin), Some("other-chat"))
            .unwrap(),
        make(Harness::Codex, "fast")
    );
    let mut turn = request(&cwd, Harness::Codex, "verify effort");
    turn.model = Some("deep".into());
    let id = turn.id;
    engine.start_worker(turn, &pin).unwrap();
    assert_eq!(
        wait(&engine, id, |r| r.status.is_terminal()).status,
        TurnStatus::Succeeded
    );
    let pi = catalog
        .iter()
        .find(|p| p.status.harness == Harness::Pi)
        .unwrap();
    let reasoning = pi.models[0].reasoning.as_ref().unwrap();
    assert!(
        pi.models
            .iter()
            .any(|m| m.id == "default" && m.name == "Pi default")
    );
    assert_eq!(reasoning.levels, ["off", "low", "medium", "high", "xhigh"]);
    assert_eq!(reasoning.initial.as_deref(), Some("medium"));
    let choice = make(Harness::Codex, "deep");
    engine
        .set_reasoning(&pin, Some("first-chat"), Some(&choice), "low")
        .unwrap();
    assert_eq!(
        engine
            .resolve_model(Some(&pin), Some("first-chat"))
            .unwrap()
            .thinking
            .as_deref(),
        Some("low")
    );
    assert_eq!(
        engine
            .resolve_model(Some(&pin), Some("second-chat"))
            .unwrap()
            .thinking
            .as_deref(),
        Some("high")
    );
    assert!(
        engine
            .set_reasoning(
                &pin,
                Some("first-chat"),
                Some(&make(Harness::Codex, "fast")),
                "low"
            )
            .is_err()
    );
    let mut turn = request(&cwd, Harness::Codex, "verify chat effort");
    turn.chat_id = "first-chat".into();
    turn.model = Some("deep".into());
    let id = turn.id;
    engine.start_worker(turn, &pin).unwrap();
    assert_eq!(
        wait(&engine, id, |r| r.status.is_terminal()).status,
        TurnStatus::Succeeded
    );
    println!(
        "PASS catalog discovery for all five adapters, scoped defaults, per-Chat choice and vendor reasoning selection."
    );
    engine.shutdown();
    drop(engine);
    // Simulate a crash after persisting a partial reply but before it settled.
    let crash = request(&cwd, Harness::ClaudeCode, "before host exit");
    let journal = state.join("native-engine-v1");
    let mut lost = serde_json::to_value(engine_record_for_recovery(&state)).unwrap();
    lost["request"] = serde_json::to_value(&crash).unwrap();
    lost["status"] = "running".into();
    lost["endedAtMs"] = Value::Null;
    lost["reply"] = "unfinished".into();
    fs::write(
        journal.join("turns").join(format!("{}.json", crash.id)),
        lost.to_string(),
    )
    .unwrap();
    fs::write(journal.join("running").join(crash.id.to_string()), "").unwrap();
    let restarted = Engine::open_with_programs(&state, paths).unwrap();
    assert_eq!(
        restarted
            .resolve_model(Some(&pin), Some("first-chat"))
            .unwrap()
            .thinking
            .as_deref(),
        Some("high")
    );
    let recovered = restarted.get(crash.id).unwrap();
    assert_eq!(recovered.status, TurnStatus::Interrupted);
    assert_eq!(recovered.reply, "unfinished");
    assert_eq!(
        amplefile_core::read_chat(&cwd, &crash.chat_id)
            .unwrap()
            .last()
            .unwrap()
            .id,
        recovered.assistant_message_id()
    );
    let history = restarted.list(None).unwrap();
    assert_eq!(history.len(), 17);
    assert!(history.iter().all(|r| r.status.is_terminal()));
    println!(
        "PASS Stop drains, concurrent work is refused, and failed or disconnected turns retain partial text after restart."
    );
}
fn work_activity_suite() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let cwd = scratch.path().join("Workshop");
    fs::create_dir(&cwd).unwrap();
    let pin = amplefile_core::Registry::connect(&state, &cwd).unwrap().id;
    let peer = env::current_exe().unwrap();
    let engine = Engine::open_with_programs(
        &state,
        HashMap::from([(Harness::ClaudeCode, peer.clone()), (Harness::Pi, peer)]),
    )
    .unwrap();
    for harness in [Harness::ClaudeCode, Harness::Pi] {
        let turn = engine
            .start_worker(request(&cwd, harness, "record work activity"), &pin)
            .unwrap();
        let record = wait(&engine, turn.request.id, |turn| turn.status.is_terminal());
        assert_eq!(record.status, TurnStatus::Succeeded);
        let messages = amplefile_core::read_chat(&cwd, &record.request.chat_id).unwrap();
        let saved = messages
            .iter()
            .find(|message| message.id == record.assistant_message_id())
            .unwrap();
        let trail = saved.details["workTrail"].as_array().unwrap();
        assert_eq!(trail.len(), 3, "{trail:?}");
        assert_eq!(trail[0]["kind"], "thinking");
        assert_eq!(trail[0]["detail"], "Check the source.");
        assert!(trail[0]["durationMs"].is_u64(), "{trail:?}");
        for (step, path) in trail[1..].iter().zip(["notes.md", "report.md"]) {
            assert_eq!(step["phase"], "complete");
            assert!(step["durationMs"].is_u64());
            assert_eq!(step["detail"], path);
            assert_eq!(step["paths"], json!([path]));
        }
        assert_eq!(saved.content, "Checking 📚\n\nHello");
        assert_eq!(
            saved.details["assistantPresentation"]["segments"],
            json!([
                {"kind":"progress","start":0,"end":11,"order":1},
                {"kind":"final","start":13,"end":18,"order":4}
            ])
        );
        assert_eq!(trail[1]["order"], 2);
    }
    engine.shutdown();
}

fn automatic_title_suite() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let folder = tmp.path().join("files");
    fs::create_dir(&folder).unwrap();
    let scope = amplefile_core::Registry::connect(&state, &folder)
        .unwrap()
        .id;
    let programs = HashMap::from([(Harness::Codex, env::current_exe().unwrap())]);
    let engine = Engine::open_with_programs(&state, programs).unwrap();
    let send = |chat: &str, prompt: &str| {
        let mut turn = request(&folder, Harness::Codex, prompt);
        turn.chat_id = chat.into();
        let id = turn.id;
        engine.start_worker(turn, &scope).unwrap();
        let result = wait(&engine, id, |r| r.status.is_terminal());
        assert_eq!(result.status, TurnStatus::Succeeded);
        assert_eq!(result.reply, "Hello");
    };
    let management = state.join("management");
    let titles = |root: &Path, chat: &str, source: &str| {
        amplefile_core::read_chat(root, chat)
            .unwrap()
            .into_iter()
            .filter(|message| {
                message.details.get("titleSource").and_then(Value::as_str) == Some(source)
            })
            .count()
    };
    let await_title = |root: &Path, chat: &str, source: &str| {
        let deadline = Instant::now() + fixture_timeout();
        while titles(root, chat, source) == 0 {
            assert!(
                Instant::now() < deadline,
                "Missing {source} record for {chat}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    send("chat-invalid", "invalid auxiliary title");
    await_title(&folder, "chat-invalid", "attempted");
    send("chat-invalid", "second");
    send("chat-generated", "hello");
    await_title(&folder, "chat-generated", "generated");
    assert_eq!(
        amplefile_core::chat_summary(&folder, "chat-generated")
            .unwrap()
            .title,
        "Cedar Delivery Timing"
    );
    for prompt in ["hello", "second"] {
        let mut agent = request(&folder, Harness::Codex, prompt);
        agent.chat_id = "chat-agent".into();
        let id = agent.id;
        engine.start_agent(agent, "popover", None).unwrap();
        assert_eq!(
            wait(&engine, id, |r| r.status.is_terminal()).status,
            TurnStatus::Succeeded
        );
        await_title(&management, "chat-agent", "generated");
    }
    engine.shutdown();
    assert_eq!(titles(&management, "chat-agent", "attempted"), 1);
    assert_eq!(titles(&management, "chat-agent", "generated"), 1);
    assert!(amplefile_core::read_chat(&folder, "chat-agent").is_err());
    assert_eq!(titles(&folder, "chat-invalid", "attempted"), 1);
    assert_eq!(titles(&folder, "chat-invalid", "generated"), 0);
    println!(
        "PASS Worker replies survive invalid generated titles and naming is attempted once per Chat."
    );
}

fn engine_record_for_recovery(state: &Path) -> TurnRecord {
    let path = fs::read_dir(state.join("native-engine-v1/turns"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn main() {
    let args = env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(|s| s.as_str()) {
        #[cfg(target_os = "linux")]
        Some("--linux-computer-helper") => amplefile_engine::run_linux_helper().unwrap(),
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        Some("slow-share-stop") => slow_share::exercise_stop(),
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        Some("--stdio") => slow_share::helper(),
        Some("auth") => {
            let login = fs::read("claude-fixture-login.json")
                .ok()
                .and_then(|v| serde_json::from_slice(&v).ok())
                .unwrap_or_else(|| json!({"loggedIn":true}));
            let expires = fs::remove_file("claude-fixture-expire-after-read").is_ok();
            emit(login);
            if expires {
                std::thread::sleep(Duration::from_millis(160));
                fs::write("claude-fixture-login.json", br#"{"loggedIn":false}"#).unwrap();
            }
        }
        Some("exec") => {
            use std::io::Read;
            let mut prompt = String::new();
            io::stdin().read_to_string(&mut prompt).unwrap();
            assert!(
                args.iter().any(|a| a == "--ephemeral") && args.iter().any(|a| a == "read-only")
            );
            let reply = if prompt.contains("invalid auxiliary title") {
                "{}".to_owned()
            } else {
                json!({
                    "title": "Cedar Delivery Timing"
                })
                .to_string()
            };
            emit(json!({"type":"item.completed","item":{"type":"agent_message","text":reply}}));
            emit(json!({"type":"turn.completed"}));
        }
        Some("--print") if args.iter().any(|a| a == "--no-session-persistence") => {
            use std::io::Read;
            let mut prompt = String::new();
            io::stdin().read_to_string(&mut prompt).unwrap();
            emit(
                json!({"type":"result","is_error":false,"result":r#"{"title":"Cedar Delivery Timing"}"#}),
            );
        }
        Some("app-server") => {
            if let Ok(mut file) = fs::OpenOptions::new()
                .append(true)
                .open("codex-discovery-processes")
            {
                use std::io::Write;
                writeln!(file, "app-server").unwrap();
            }
            peer("codex");
        }
        Some("--print") => peer("claude"),
        Some("--mode") => peer("pi"),
        Some("acp" | "--acp") => peer("acp"),
        Some("native-child-protocols") => child_protocol_suite(),
        Some("product-tools") => product_tools(),
        Some("native-background-wait") => native_background_wait_suite(),
        Some("turn-context") => turn_context_suite(),
        Some("runtime-permissions") => runtime_permissions(),
        Some("runtime-permissions-private") => runtime_permissions_private(),
        Some("automation-contract") => automation_suite(),
        Some("request-contract") => {
            request_latest_turn();
            free_text_answers();
        }
        _ => {
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            slow_share::run();
            runtime_permissions();
            turn_context_suite();
            product_tools();
            native_background_wait_suite();
            child_protocol_suite();
            suite();
            work_activity_suite();
            automatic_title_suite();
            budget_suite();
            collaboration_suite();
            copilot_instructions_suite();
            request_latest_turn();
            free_text_answers();
            automatic_delivery_suite();
            manual_agent_delivery_suite();
            async_answers_and_parent_reads();
            background_jobs_suite();
            working_copy_suite();
            attachments_suite();
            copy_and_overview_suite();
            retention_suite();
            installed_suite();
            claude_login_suite();
            codex_catalog_suite();
            automation_suite();
        }
    }
}

fn turn_context_suite() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let work = temp.path().join("parent");
    let nested_path = work.join("Figures");
    let unrelated_path = temp.path().join("unrelated");
    fs::create_dir_all(&nested_path).unwrap();
    fs::create_dir(&unrelated_path).unwrap();
    let owner = amplefile_core::Registry::connect(&state, &work).unwrap();
    let nested = amplefile_core::Registry::connect(&state, &nested_path).unwrap();
    let unrelated = amplefile_core::Registry::connect(&state, &unrelated_path).unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/linux-0.4.1-turn-context.json")).unwrap();
    amplefile_core::change_role(
        &nested,
        Some(serde_json::from_value(fixture["seed"]["role"].clone()).unwrap()),
    )
    .unwrap();
    let engine = Engine::open_with_programs(
        &state,
        HashMap::from([(Harness::Codex, env::current_exe().unwrap())]),
    )
    .unwrap();
    let worker = request(&work, Harness::Codex, "inspect Worker context");
    let worker_id = worker.id;
    let fixture = json!({
        "state": state,
        "owner": owner.id,
        "nested": nested.id,
        "unrelated": unrelated.id,
        "parent": worker_id
    });
    let write = |cwd: &Path, data: &Value| {
        fs::write(cwd.join("context-fixture.json"), data.to_string()).unwrap()
    };
    write(&work, &fixture);
    write(&nested_path, &fixture);
    fs::create_dir(state.join("management")).unwrap();
    write(&state.join("management"), &fixture);
    engine
        .start_worker_message(
            worker,
            &owner.id,
            "main-window",
            None,
            &[],
            std::slice::from_ref(&nested.id),
        )
        .unwrap();
    let finish = |id| {
        let done = wait(&engine, id, |r| r.status.is_terminal());
        if done.status != TurnStatus::Succeeded
            && id == worker_id
            && let Ok(mismatch) = fs::read_to_string(work.join("context-mismatch.txt"))
        {
            panic!("{mismatch}");
        }
        assert_eq!(done.status, TurnStatus::Succeeded, "{done:?}");
    };
    finish(worker_id);
    let agent = engine
        .start_agent(
            request(&work, Harness::Codex, "inspect Agent context"),
            "popover",
            None,
        )
        .unwrap();
    finish(agent.request.id);
    let parent = engine
        .start_worker(request(&work, Harness::Codex, "wait"), &owner.id)
        .unwrap();
    let child = request(&nested_path, Harness::Codex, "inspect delegated context");
    let mut fixture = fixture;
    fixture["parent"] = json!(parent.request.id);
    write(&nested_path, &fixture);
    let id = child.id;
    engine
        .start_worker_from(child, &nested.id, "system", Some(parent.request.id))
        .unwrap();
    finish(id);
    engine.stop(parent.request.id).unwrap();
    wait(&engine, parent.request.id, |r| r.status.is_terminal());

    let question_turn = engine
        .start_worker(request(&work, Harness::Codex, "wait"), &owner.id)
        .unwrap();
    let asked = engine
        .ask(
            Uuid::new_v4(),
            Some(&owner.id),
            question_turn.request.id,
            "Which units?",
            &[],
            "person",
        )
        .unwrap();
    let question = asked["questionId"].as_str().unwrap();
    fixture["question"] = json!(question);
    write(&work, &fixture);
    let answer = engine
        .answer(
            Uuid::new_v4(),
            Some(&owner.id),
            question,
            "metric continuation",
        )
        .unwrap();
    finish(answer.request.id);
    assert!(
        !amplefile_core::read_chat(&work, &answer.request.chat_id)
            .unwrap()
            .iter()
            .any(|m| m.content.contains("Host environment at the start"))
    );
    let failed = engine
        .start_worker(
            request(&work, Harness::Codex, "provider refuses credentials"),
            &owner.id,
        )
        .unwrap();
    let failed = wait(&engine, failed.request.id, |r| r.status.is_terminal());
    assert_eq!(failed.status, TurnStatus::Failed);
    assert_eq!(
        failed.error.as_deref(),
        Some(
            "The model provider rejected the harness’s sign-in (HTTP 401). Check the AI agent app in Settings → AI Providers, then try again."
        )
    );
    let failed = engine
        .start_worker(
            request(&work, Harness::Codex, "harness session refusal"),
            &owner.id,
        )
        .unwrap();
    let failed = wait(&engine, failed.request.id, |r| r.status.is_terminal());
    assert_eq!(failed.status, TurnStatus::Failed);
    assert_eq!(
        failed.error.as_deref(),
        Some("Session restore failed: 503 database unavailable")
    );
    println!(
        "PASS Worker and Agent guides, host-owned context, scoped Role routing, delegation and durable answer context on the provider wire."
    );
}

fn runtime_permissions() {
    let scratch = tempfile::tempdir().unwrap();
    let claude = scratch.path().join(".claude");
    fs::create_dir(&claude).unwrap();
    let status = std::process::Command::new(env::current_exe().unwrap())
        .arg("runtime-permissions-private")
        .current_dir(scratch.path())
        .env("CLAUDE_CONFIG_DIR", claude)
        .status()
        .unwrap();
    assert!(status.success());
}
fn runtime_permissions_private() {
    let root = env::current_dir().unwrap();
    let cwd = root.join("files");
    fs::create_dir(&cwd).unwrap();
    let state = root.join("state");
    let pin = amplefile_core::Registry::connect(&state, &cwd).unwrap().id;
    let programs = catalog_programs(&state, &[Harness::ClaudeCode, Harness::Codex]);
    let engine = Engine::open_with_programs(&state, programs).unwrap();
    let home = root.join(".claude");
    for (mask, personal, remote, mode) in [
        ("", json!({}), json!({}), "bypassPermissions"),
        ("bypassPermissions", json!({}), json!({}), "auto"),
        ("bypassPermissions\nauto", json!({}), json!({}), "default"),
        (
            "",
            json!({"permissions":{"disableBypassPermissionsMode":"disable"}}),
            json!({}),
            "auto",
        ),
        (
            "",
            json!({"disableAutoMode":"disable"}),
            json!({"permissions":{"disableBypassPermissionsMode":"disable"}}),
            "default",
        ),
    ] {
        fs::write(cwd.join("disabled-claude-modes"), mask).unwrap();
        fs::write(
            home.join("settings.json"),
            serde_json::to_vec(&personal).unwrap(),
        )
        .unwrap();
        // The release accepts Claude settings with a BOM, comments and trailing commas.
        let mut remote = remote;
        remote["fixture"] = json!("https://policy.example/");
        let mut remote_jsonc = format!("\u{feff}// Remote policy\n{remote}");
        assert_eq!(remote_jsonc.pop(), Some('}'));
        remote_jsonc.push_str(",}");
        fs::write(home.join("remote-settings.json"), remote_jsonc).unwrap();
        let req = request(&cwd, Harness::ClaudeCode, &format!("expect-mode {mode}"));
        let id = req.id;
        engine.start_worker(req, &pin).unwrap();
        wait(&engine, id, |_| cwd.join("runtime-negotiated").is_file());
        let reported = engine
            .harness_tool(
                id,
                Uuid::new_v4(),
                "orchestrator_capabilities".into(),
                json!({}),
            )
            .unwrap();
        let expected = if mode == "bypassPermissions" {
            "full-access"
        } else {
            mode
        };
        assert_eq!(reported["structuredContent"]["runtimeMode"], expected);
        fs::write(cwd.join("runtime-inspected"), []).unwrap();
        let r = wait(&engine, id, |r| r.status.is_terminal());
        assert_eq!(r.status, TurnStatus::Succeeded, "{r:?}");
        fs::remove_file(cwd.join("runtime-negotiated")).unwrap();
        fs::remove_file(cwd.join("runtime-inspected")).unwrap();
    }
    let req = request(&cwd, Harness::Codex, "consent form");
    let id = req.id;
    engine.start_worker(req, &pin).unwrap();
    assert_eq!(
        wait(&engine, id, |r| {
            assert!(r.interaction.is_none());
            r.status.is_terminal()
        })
        .status,
        TurnStatus::Succeeded
    );
    println!(
        "PASS Codex and Claude decline permission callbacks in-band, including during policy fallback."
    );
}

fn collaboration_suite() {
    let tmp = tempfile::tempdir().unwrap();
    let chosen = env::var_os("AMPLEFILE_TEST_JOURNALS").map(std::path::PathBuf::from);
    let tmp_root = chosen.as_deref().unwrap_or(tmp.path());
    fs::create_dir_all(tmp_root).unwrap();
    let state = tmp_root.join("state");
    let docs = tmp_root.join("docs");
    let notes = tmp_root.join("notes");
    fs::create_dir(&docs).unwrap();
    fs::create_dir(&notes).unwrap();
    let a = amplefile_core::Registry::connect(&state, &docs).unwrap();
    let b = amplefile_core::Registry::connect(&state, &notes).unwrap();
    let paths = Harness::ALL
        .into_iter()
        .map(|h| (h, env::current_exe().unwrap()))
        .collect::<HashMap<_, _>>();
    let engine = Engine::open_with_programs(&state, paths.clone()).unwrap();
    let old = format!("turn-{}", Uuid::new_v4());
    let old_msg = amplefile_core::ChatMessage::turn(
        "previous-reply".into(),
        "assistant",
        "From the portable transcript".into(),
        1000,
    );
    amplefile_core::append_chat_message_pinned(&docs, &a.id, "imported", &old_msg).unwrap();
    fs::create_dir_all(state.join("turns")).unwrap();
    let journal = json!({
        "schema": "amplefile.turn.v1",
        "turnId": old,
        "requestId": "earlier-act",
        "requestDigest": "fixture",
        "userMessageId": "previous-user",
        "userMessageCreatedAt": "2025-01-01T00:00:00.000Z",
        "connectedFolderId": a.id,
        "conversationId": "imported",
        "actorKind": "cli",
        "status": "succeeded",
        "userMessagePersisted": true,
        "acceptedAt": "2025-01-01T00:00:00.000Z",
        "updatedAt": "2025-01-01T00:00:01.000Z",
        "assistantText": "Older excerpt",
        "messageId": "previous-reply"
    });
    fs::write(state.join("turns/turns.jsonl"), format!("{journal}\n")).unwrap();
    assert_eq!(
        engine.recorded_turn(&old, Some(&a.id)).unwrap()["assistantText"],
        old_msg.content
    );
    assert!(engine.recorded_turn(&old, Some(&b.id)).is_err());
    assert!(engine.recorded_turn(&old, None).is_err());

    engine
        .choose_model(
            None,
            None,
            Some(amplefile_engine::ModelChoice {
                id: Harness::Codex,
                model: "fast".into(),
                thinking: None,
            }),
        )
        .unwrap();
    for h in Harness::ALL {
        let mut turn = request(&docs, h, "interactive");
        turn.chat_id = format!("interaction-{}", h.id());
        let id = turn.id;
        engine.start_worker(turn, &a.id).unwrap();
        let answer = match h {
            Harness::ClaudeCode => Some(json!({"question-0":"Text"})),
            Harness::Pi => Some(json!({"decision":"yes"})),
            Harness::Codex => Some(json!({"format":"Text"})),
            _ => None,
        };
        if let Some(answer) = &answer {
            let live = wait(&engine, id, |r| r.interaction.is_some());
            let q = live.interaction.unwrap();
            assert_eq!(q.kind, "question");
            assert!(
                engine
                    .answer_interaction(id, &q.id, json!({"unknown":"yes"}))
                    .is_err()
            );
            engine
                .answer_interaction(id, &q.id, answer.clone())
                .unwrap();
            if h == Harness::Pi {
                let live = wait(&engine, id, |r| {
                    r.interaction.as_ref().is_some_and(|ask| ask.id != q.id)
                });
                let ask = live.interaction.unwrap();
                assert_eq!(
                    ask.questions[0].options[0].description.as_deref(),
                    Some("Annual report")
                );
                assert!(
                    engine
                        .answer_interaction(id, &ask.id, json!({"decision":"   "}))
                        .is_err()
                );
                let typed = json!({"decision":"Workshop notes"});
                engine
                    .answer_interaction(id, &ask.id, typed.clone())
                    .unwrap();
                assert!(
                    engine
                        .answer_interaction(id, &ask.id, typed.clone())
                        .is_err()
                );
                let path = state
                    .join("native-engine-v1/turns")
                    .join(format!("{id}.json"));
                let saved: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                assert_eq!(
                    saved["interactionAnswers"],
                    json!([
                        {"interactionId": q.id, "answers": answer, "questionTextById": {"decision":"Continue?"}},
                        {"interactionId": ask.id, "answers": typed, "questionTextById": {"decision":"Which report?"}}
                    ])
                );
            }
        }
        let finish = wait(&engine, id, |r| {
            if answer.is_none() {
                assert!(r.interaction.is_none(), "{r:?}");
            }
            r.status.is_terminal()
        });
        assert_eq!(finish.status, TurnStatus::Succeeded, "{finish:?}");
        assert!(finish.interaction.is_none());
        assert!(
            finish
                .tools
                .iter()
                .any(|v| v.id == "action" && v.status == "succeeded")
        );
        if h == Harness::Codex {
            let messages = amplefile_core::read_chat(&docs, &finish.request.chat_id).unwrap();
            let saved = messages
                .iter()
                .find(|m| m.id == finish.assistant_message_id())
                .unwrap();
            assert_eq!(saved.content, "📚\n\nHello");
            let displayed = finish.presented_reply().unwrap();
            assert_eq!(displayed.content, saved.content);
            for key in ["assistantPresentation", "workTrail"] {
                assert_eq!(displayed.details[key], saved.details[key]);
            }
            assert_eq!(
                saved.details["assistantPresentation"],
                json!({
                    "version": 1, "truncated": false, "segments": [
                        {"start":0,"end":2,"kind":"progress","order":0},
                        {"start":4,"end":9,"kind":"final","order":3}
                    ]
                })
            );
            assert_eq!(saved.details["workTrail"][0]["order"], 1);
            assert_eq!(saved.details["workTrail"][1]["order"], 2);
            assert!(
                finish
                    .tools
                    .iter()
                    .any(|v| v.id == "action" && v.duration_ms == Some(47))
            );
            assert!(
                finish
                    .tools
                    .iter()
                    .any(|v| v.id == "nonzero" && v.status == "failed" && v.duration_ms == Some(9))
            );
        }
        if matches!(h, Harness::Copilot | Harness::Antigravity) {
            let read = finish.tools.iter().find(|t| t.id == "action").unwrap();
            assert_eq!(read.name, "read");
            assert_eq!(read.paths, ["stock.csv"]);
            assert!(read.duration_ms.is_some());
            let shown = finish.presented_reply().unwrap();
            assert_eq!(shown.content, "Checking 📚\n\nHello");
            let segments = &shown.details["assistantPresentation"]["segments"];
            assert_eq!(segments[0]["kind"], "progress");
            assert_eq!(segments[0]["end"], 11);
            assert_eq!(segments[1]["kind"], "final");
            assert_eq!(segments[1]["start"], 13);
            assert_eq!(segments[1]["end"], 18);
            let mut continued = request(&docs, h, "interactive");
            continued.chat_id = finish.request.chat_id.clone();
            let resumed = engine.start_worker(continued, &a.id).unwrap();
            let terminal = wait(&engine, resumed.request.id, |r| {
                assert!(r.interaction.is_none(), "{r:?}");
                r.status.is_terminal()
            });
            assert_eq!(terminal.status, TurnStatus::Succeeded, "{terminal:?}");
            assert_eq!(terminal.session_id, finish.session_id);
            assert_eq!(
                fs::read_to_string(docs.join("acp-shell.txt")).unwrap(),
                "shell ran\n"
            );
            let session = finish.session_id.as_deref().unwrap();
            assert_eq!(
                fs::read_to_string(docs.join("acp-edit.txt")).unwrap(),
                format!("{session}\n{session}\n")
            );
            fs::remove_file(docs.join("acp-edit.txt")).unwrap();
            fs::remove_file(docs.join("acp-shell.txt")).unwrap();
        }
    }
    println!(
        "PASS live harness questions and streamed tool outcomes without approval cards for all five protocol fixtures."
    );
    let prompt = request(&docs, Harness::Codex, "wait");
    let origin = engine
        .start_worker_from(prompt, &a.id, "cli", None)
        .unwrap();
    wait(&engine, origin.request.id, |r| r.reply == "Hel");
    let task = origin.request.id;
    fs::write(docs.join("assignment.txt"), "Only this file was released").unwrap();
    fs::write(docs.join("private.txt"), "Private notes").unwrap();
    let receipt = Uuid::new_v4();
    let selected = vec!["assignment.txt".to_string()];
    let (child, copied, checkpoint) = engine
        .handoff_files(receipt, Some(&a.id), task, &b.id, None, "wait", &selected)
        .unwrap();
    assert_eq!(copied, selected);
    assert!(checkpoint.is_some());
    assert_eq!(
        fs::read_to_string(notes.join("assignment.txt")).unwrap(),
        "Only this file was released"
    );
    assert!(!notes.join("private.txt").exists());
    assert_eq!(
        engine
            .handoff_files(receipt, Some(&a.id), task, &b.id, None, "wait", &selected)
            .unwrap()
            .1,
        selected
    );
    assert!(
        engine
            .authorize_steer(&b.id, child.request.id, task)
            .is_ok()
    );
    assert!(
        engine
            .authorize_steer(&a.id, task, child.request.id)
            .is_err()
    );
    wait(&engine, child.request.id, |r| r.reply == "Hel");
    assert!(
        engine
            .report(
                Uuid::new_v4(),
                Some(&a.id),
                child.request.id,
                json!({"summary":"private","outcome":"partial"})
            )
            .is_err()
    );
    let file = notes.join("summary.txt");
    fs::write(file, "saved").unwrap();
    let result = engine
        .report(
            Uuid::new_v4(),
            Some(&b.id),
            child.request.id,
            json!({"outcome":"partial","summary":"Prepared a note","files":["summary.txt"]}),
        )
        .unwrap();
    assert_eq!(result["envelope"]["files"][0]["sizeBytes"], 5);
    let q = engine
        .ask(
            Uuid::new_v4(),
            Some(&b.id),
            child.request.id,
            "Which format?",
            &["Text".into()],
            "parent",
        )
        .unwrap();
    let qid = q["questionId"].as_str().unwrap();
    wait(&engine, child.request.id, |r| r.status.is_terminal());
    assert!(engine.has_unsettled_work(&b.id));
    assert!(
        engine
            .answer(Uuid::new_v4(), Some(&b.id), qid, "Text")
            .is_err()
    );
    let barrier = std::sync::Barrier::new(2);
    let mut answers = std::thread::scope(|scope| {
        let start = || {
            let receipt = Uuid::new_v4();
            barrier.wait();
            (receipt, engine.answer(receipt, Some(&a.id), qid, "Text"))
        };
        let one = scope.spawn(start);
        let two = start();
        vec![one.join().unwrap(), two]
    });
    assert_eq!(answers.iter().filter(|(_, r)| r.is_ok()).count(), 1);
    let (receipt, finished) = answers
        .drain(..)
        .find_map(|(id, r)| r.ok().map(|v| (id, v)))
        .unwrap();
    let viewed = engine
        .request_for(task, child.request_id.as_deref().unwrap())
        .unwrap();
    assert!(viewed["record"].get("content").is_none());
    assert!(
        engine
            .request_for(child.request.id, origin.request_id.as_deref().unwrap())
            .is_err()
    );
    assert_eq!(finished.request_id, child.request_id);
    assert_eq!(
        engine
            .answer_or_queue(receipt, Some(&a.id), qid, "Text")
            .unwrap()
            .unwrap()
            .request
            .id,
        receipt
    );
    let duplicate = engine
        .answer_or_queue(Uuid::new_v4(), Some(&a.id), qid, "Text")
        .unwrap_err();
    assert_eq!(duplicate.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(
        duplicate.to_string(),
        "This question already has an answer."
    );
    wait(&engine, finished.request.id, |r| r.status.is_terminal());
    assert_eq!(
        engine
            .answer(receipt, Some(&a.id), qid, "Text")
            .unwrap()
            .request
            .id,
        receipt
    );
    assert!(
        engine
            .answer(Uuid::new_v4(), Some(&a.id), qid, "Another answer")
            .is_err()
    );
    let result = engine
        .request(child.request_id.as_deref().unwrap())
        .unwrap();
    assert_eq!(result["record"]["state"], "done");
    assert_eq!(result["results"][0]["envelope"]["outcome"], "partial");
    assert_eq!(result["record"]["continuationCount"], 1);
    assert_eq!(
        result["questions"][0]["continuationTaskId"],
        receipt.to_string()
    );
    let agent = engine
        .start_agent(request(&docs, Harness::Codex, "wait"), "popover", None)
        .unwrap();
    wait(&engine, agent.request.id, |r| r.reply == "Hel");
    assert_eq!(agent.request.cwd, state.join("management"));
    assert!(agent.connected_folder_id.is_none());
    let agent_q = engine
        .ask(
            Uuid::new_v4(),
            None,
            agent.request.id,
            "When?",
            &[],
            "person",
        )
        .unwrap();
    wait(&engine, agent.request.id, |r| r.status.is_terminal());
    engine.stop(agent.request.id).unwrap();
    assert!(
        engine
            .answer(
                Uuid::new_v4(),
                None,
                agent_q["questionId"].as_str().unwrap(),
                "Now"
            )
            .is_err()
    );
    assert_eq!(
        engine.request(&agent.request.id.to_string()).unwrap()["record"]["state"],
        "stopped"
    );
    assert_eq!(
        amplefile_core::read_chat(&state.join("management"), &agent.request.chat_id)
            .unwrap()
            .len(),
        2
    );
    assert!(
        std::fs::read_to_string(
            notes
                .join(".amplefile/conversations")
                .join(format!("{}.jsonl", child.request.chat_id))
        )
        .unwrap()
        .lines()
        .all(|l| !l.contains("Prepared a note"))
    );
    engine.stop(task).unwrap();
    wait(&engine, task, |r| r.status.is_terminal());
    engine.shutdown();
    drop(engine);
    let reopened = Engine::open_with_programs(&state, paths).unwrap();
    let recovered = reopened
        .request(child.request_id.as_deref().unwrap())
        .unwrap();
    assert_eq!(recovered["record"]["state"], "done");
    assert_eq!(recovered["record"]["owner"]["connectedFolderName"], b.name);
    assert_eq!(recovered["results"], result["results"]);
    assert_eq!(reopened.requests(Some(&a.id)).unwrap().len(), 8);
    println!(
        "PASS machine-local Agent Chat, request lineage, folder-scoped handoff, report file digest, exactly-once answer, stopped questions, and restart."
    );
}

fn copilot_instructions_suite() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let work = scratch.path().join("work");
    fs::create_dir(&work).unwrap();
    let folder = amplefile_core::Registry::connect(&state, &work).unwrap();
    let engine = Engine::open_with_programs(
        &state,
        HashMap::from([(Harness::Copilot, env::current_exe().unwrap())]),
    )
    .unwrap();
    let inspect = || {
        let mut turn = request(
            &work,
            Harness::Copilot,
            "inspect Copilot standing instructions",
        );
        turn.chat_id = "copilot-instructions".into();
        let id = turn.id;
        engine.start_worker(turn, &folder.id).unwrap();
        let done = wait(&engine, id, |record| record.status.is_terminal());
        assert_eq!(done.status, TurnStatus::Succeeded, "{done:?}");
        fs::read_to_string(work.join("copilot-prompt.txt")).unwrap()
    };
    let first = inspect();
    assert!(first.starts_with("<amplefile_instructions>\n\nAmpleFile's standing instructions"));
    assert!(first.contains("You are this Connected Folder's Worker"));
    assert!(!inspect().contains("<amplefile_instructions>"));
    amplefile_core::set_worker_instructions(&state, &folder.id, "Use metric units.", true).unwrap();
    let edited = inspect();
    assert!(edited.starts_with("<amplefile_instructions>"));
    assert!(edited.contains("Use metric units."));
    assert!(!inspect().contains("<amplefile_instructions>"));
    amplefile_core::set_worker_instructions(&state, &folder.id, "", false).unwrap();
    fs::remove_file(work.join("copilot-prompt.txt")).unwrap();
    engine.shutdown();
    println!(
        "PASS Copilot receives standing instructions on the first prompt and after an instruction edit."
    );
}

fn request_latest_turn() {
    for first_turn_fails in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        let folder = amplefile_core::Registry::connect(&state, &source).unwrap();
        let programs = HashMap::from([(Harness::Codex, env::current_exe().unwrap())]);
        let e = Engine::open_with_programs(&state, programs).unwrap();
        let first = e
            .start_worker(
                request(
                    &source,
                    Harness::Codex,
                    if first_turn_fails {
                        "fail on signal"
                    } else {
                        "finish on signal"
                    },
                ),
                &folder.id,
            )
            .unwrap();
        wait(&e, first.request.id, |r| r.reply == "Hel");
        let owner = Some(folder.id.as_str());
        if !first_turn_fails {
            e.report(
                Uuid::new_v4(),
                owner,
                first.request.id,
                json!({
                    "summary":"The first attempt did not work.", "outcome":"failed"
                }),
            )
            .unwrap();
        }
        let question = e
            .ask_with_options(
                Uuid::new_v4(),
                owner,
                first.request.id,
                amplefile_engine::QuestionInput {
                    text: "What should I use next?",
                    options: &[],
                    respondent: "person",
                    asynchronous: true,
                },
            )
            .unwrap();
        fs::write(source.join("finish-turn"), b"ready").unwrap();
        let terminal = wait(&e, first.request.id, |r| r.status.is_terminal());
        assert_eq!(
            terminal.status,
            if first_turn_fails {
                TurnStatus::Failed
            } else {
                TurnStatus::Succeeded
            }
        );
        let next = e
            .answer(
                Uuid::new_v4(),
                owner,
                question["questionId"].as_str().unwrap(),
                "Use the new file.",
            )
            .unwrap();
        assert_eq!(
            wait(&e, next.request.id, |r| r.status.is_terminal()).status,
            TurnStatus::Succeeded
        );
        let rid = first.request_id.as_deref().unwrap();
        assert_eq!(next.request_id.as_deref(), Some(rid));
        let result = e.request(rid).unwrap();
        assert_eq!(result["record"]["state"], "done", "{result}");
        assert_eq!(result["record"]["turns"].as_array().unwrap().len(), 2);
        e.shutdown();
    }
}

fn free_text_answers() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let folders: Vec<_> = ["north", "south"]
        .into_iter()
        .map(|name| {
            let path = temp.path().join(name);
            fs::create_dir(&path).unwrap();
            amplefile_core::Registry::connect(&state, &path).unwrap()
        })
        .collect();
    let programs = HashMap::from([(Harness::Codex, env::current_exe().unwrap())]);
    let e = Engine::open_with_programs(&state, programs).unwrap();
    let chat = Uuid::new_v4().to_string();
    let asks: Vec<_> = folders
        .iter()
        .map(|folder| {
            let mut ask = request(&folder.root, Harness::Codex, "wait");
            ask.chat_id = chat.clone();
            let turn = e.start_worker(ask, &folder.id).unwrap();
            wait(&e, turn.request.id, |r| r.reply == "Hel");
            let question = e
                .ask(
                    Uuid::new_v4(),
                    Some(&folder.id),
                    turn.request.id,
                    "Which delivery format?",
                    &[],
                    "person",
                )
                .unwrap();
            wait(&e, turn.request.id, |r| r.status.is_terminal());
            (turn, question["questionId"].as_str().unwrap().to_owned())
        })
        .collect();
    let mut reply = request(&folders[0].root, Harness::Codex, "Send it as a text file.");
    reply.chat_id = chat.clone();
    let continued = e.start_worker(reply.clone(), &folders[0].id).unwrap();
    assert_eq!(continued.request_id, asks[0].0.request_id);
    wait(&e, continued.request.id, |r| r.status.is_terminal());
    let r = e.request(continued.request_id.as_deref().unwrap()).unwrap();
    assert_eq!(r["questions"][0]["questionId"], asks[0].1);
    assert_eq!(r["questions"][0]["state"], "answered");
    assert_eq!(r["questions"][0]["answer"], reply.prompt);
    assert_eq!(
        r["questions"][0]["continuationTaskId"],
        json!(continued.request.id)
    );
    assert_eq!(r["record"]["turns"].as_array().unwrap().len(), 2);
    assert_eq!(e.requests(Some(&folders[0].id)).unwrap().len(), 1);
    let untouched = e.request(asks[1].0.request_id.as_deref().unwrap()).unwrap();
    assert_eq!(untouched["questions"][0]["state"], "open");
    assert_eq!(untouched["record"]["state"], "waiting");
    assert_eq!(
        e.start_worker(reply, &folders[0].id).unwrap().request_id,
        continued.request_id
    );
    assert_eq!(amplefile_core::read_chat(&folders[0].root, &chat).unwrap().iter()
        .filter(|message| message.role == "user" && message.content == "Send it as a text file.").count(), 1);
    e.shutdown();
}

fn async_answers_and_parent_reads() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let source = temp.path().join("source");
    let dest = temp.path().join("dest");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&dest).unwrap();
    let parent_folder = amplefile_core::Registry::connect(&state, &source).unwrap();
    let child_folder = amplefile_core::Registry::connect(&state, &dest).unwrap();
    let programs = HashMap::from([(Harness::Codex, env::current_exe().unwrap())]);
    let e = Engine::open_with_programs(&state, programs.clone()).unwrap();
    let parent = e
        .start_worker(
            request(&source, Harness::Codex, "finish on signal"),
            &parent_folder.id,
        )
        .unwrap()
        .request
        .id;
    let scoped = Some(child_folder.id.as_str());
    let child = e
        .start_worker_from(
            request(&dest, Harness::Codex, "finish on signal"),
            &child_folder.id,
            "cli",
            Some(parent),
        )
        .unwrap();
    wait(&e, child.request.id, |r| r.reply == "Hel");
    let q = e
        .ask_with_options(
            Uuid::new_v4(),
            scoped,
            child.request.id,
            amplefile_engine::QuestionInput {
                text: "Which file?",
                options: &["Notes".into()],
                respondent: "person",
                asynchronous: true,
            },
        )
        .unwrap();
    assert_eq!(q["asynchronous"], true);
    let key = q["questionId"].as_str().unwrap();
    assert_eq!(
        e.request(&child.request.id.to_string()).unwrap()["record"]["state"],
        "working"
    );
    e.note_child_read(
        &Uuid::new_v4().to_string(),
        &child.request.id.to_string(),
        false,
    )
    .unwrap();
    assert!(
        e.request(&parent.to_string()).unwrap()["record"]
            .get("seenQuestionIds")
            .is_none()
    );
    e.note_child_read(&parent.to_string(), &child.request.id.to_string(), false)
        .unwrap();
    assert_eq!(
        e.request(&parent.to_string()).unwrap()["record"]["seenQuestionIds"],
        json!([key])
    );
    let receipt = Uuid::new_v4();
    assert!(
        e.answer_or_queue(receipt, scoped, key, "Notes")
            .unwrap()
            .is_none()
    );
    assert!(
        e.answer_or_queue(Uuid::new_v4(), scoped, key, "Other")
            .is_err()
    );
    assert!(
        e.answer_or_queue(Uuid::new_v4(), scoped, key, "Notes")
            .unwrap()
            .is_none()
    );
    let saved = e.answered_question(scoped, key).unwrap().0;
    assert_eq!(saved["answer"], "Notes");
    assert!(saved["continuationTaskId"].is_null());
    fs::write(dest.join("finish-turn"), "").unwrap();
    let deadline = Instant::now() + fixture_timeout();
    while e.get(receipt).is_err() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(15));
    }
    wait(&e, receipt, |r| r.status.is_terminal());
    e.note_child_read(&parent.to_string(), &receipt.to_string(), true)
        .unwrap();
    assert_eq!(
        e.request(&parent.to_string()).unwrap()["record"]["deliveredChildTaskIds"],
        json!([receipt])
    );
    fs::write(source.join("finish-turn"), "").unwrap();
    wait(&e, parent, |r| r.status.is_terminal());
    e.shutdown();
    drop(e);
    let e = Engine::open_with_programs(&state, programs).unwrap();
    assert_eq!(
        e.request(&parent.to_string()).unwrap()["record"]["turns"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        e.answered_question(scoped, key).unwrap().0["continuationTaskId"],
        receipt.to_string()
    );
    assert_eq!(
        e.request(&receipt.to_string()).unwrap()["record"]["turns"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    e.shutdown();
    println!(
        "PASS asynchronous question, durable queued answer, scoped parent observation, single continuation and no duplicate follow-up after restart."
    );
}
fn automatic_delivery_suite() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let docs = temp.path().join("docs");
    let notes = temp.path().join("notes");
    fs::create_dir(&docs).unwrap();
    fs::create_dir(&notes).unwrap();
    let owner = amplefile_core::Registry::connect(&state, &docs).unwrap();
    let target = amplefile_core::Registry::connect(&state, &notes).unwrap();
    let paths = catalog_programs(&state, &[Harness::Codex]);
    let engine = Engine::open_with_programs(&state, paths.clone()).unwrap();
    engine
        .choose_model(
            None,
            None,
            Some(amplefile_engine::ModelChoice {
                id: Harness::Codex,
                model: "fast".into(),
                thinking: None,
            }),
        )
        .unwrap();
    let parent = engine
        .start_worker(
            request(&docs, Harness::Codex, "finish on signal"),
            &owner.id,
        )
        .unwrap();
    wait(&engine, parent.request.id, |r| r.reply == "Hel");
    let child = engine
        .handoff(
            Uuid::new_v4(),
            Some(&owner.id),
            parent.request.id,
            &target.id,
            None,
            "finish on signal: private-worker-material",
        )
        .unwrap();
    wait(&engine, child.request.id, |r| r.reply == "Hel");
    engine
        .report(
            Uuid::new_v4(),
            Some(&target.id),
            child.request.id,
            json!({"summary":"A selected deliverable","outcome":"succeeded","data":{"format":"selected-table"}}),
        )
        .unwrap();
    fs::write(docs.join("finish-turn"), "").unwrap();
    wait(&engine, parent.request.id, |r| r.status.is_terminal());
    fs::write(notes.join("finish-turn"), "").unwrap();
    wait(&engine, child.request.id, |r| r.status.is_terminal());
    let deadline = Instant::now() + fixture_timeout();
    let follow = loop {
        let graph = engine.request(parent.request_id.as_ref().unwrap()).unwrap();
        let turns = graph["record"]["turns"].as_array().unwrap();
        if turns.len() == 2 {
            assert_eq!(
                graph["record"]["deliveredChildTaskIds"],
                json!([child.request.id])
            );
            break turns[1]["taskId"].as_str().unwrap().parse().unwrap();
        }
        assert!(
            Instant::now() < deadline,
            "No parent continuation: {graph:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let wake = wait(&engine, follow, |r| r.status.is_terminal());
    assert_eq!(wake.status, TurnStatus::Succeeded);
    assert!(wake.request.prompt.contains("A selected deliverable"));
    assert!(wake.request.prompt.contains("selected-table"));
    assert!(!wake.request.prompt.contains("private-worker-material"));
    assert!(!wake.request.prompt.contains("finish on signal"));
    let messages = amplefile_core::read_chat(&docs, &wake.request.chat_id).unwrap();
    let original_id = parent.user_message_id();
    let follow_up_id = wake.user_message_id();
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.id == original_id || message.id == follow_up_id)
            .map(|message| {
                (
                    message.id.as_str(),
                    message.role.as_str(),
                    message.kind.as_deref(),
                    message.content.as_str(),
                )
            })
            .collect::<Vec<_>>(),
        [
            (original_id.as_str(), "user", None, "finish on signal"),
            (
                follow_up_id.as_str(),
                "assistant",
                Some("assistant_continuation"),
                "Continuing with results or questions from delegated work.",
            ),
        ]
    );
    assert!(
        !messages
            .iter()
            .any(|message| message.content.contains("The following delegated tasks"))
    );
    engine.shutdown();
    drop(engine);
    let restarted = Engine::open_with_programs(&state, paths).unwrap();
    assert_eq!(restarted.list(None).unwrap().len(), 3);
    assert_eq!(
        restarted
            .request(parent.request_id.as_ref().unwrap())
            .unwrap()["record"]["continuationCount"],
        1
    );
    println!(
        "PASS one parent follow-up per settled child batch, release-only content and no redispatch on restart."
    );
}

fn manual_agent_delivery_suite() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let folder = scratch.path().join("Notes");
    fs::create_dir(&folder).unwrap();
    let notes = amplefile_core::Registry::connect(&state, &folder).unwrap();
    let programs = catalog_programs(&state, &[Harness::Codex]);
    let engine = Engine::open_with_programs(&state, programs).unwrap();
    fs::write(
        state.join("requests/settings.json"),
        r#"{"continuationsEnabled":false}"#,
    )
    .unwrap();
    engine
        .choose_model(
            None,
            None,
            Some(amplefile_engine::ModelChoice {
                id: Harness::Codex,
                model: "fast".into(),
                thinking: None,
            }),
        )
        .unwrap();
    let parent = engine
        .start_agent(
            request(&folder, Harness::Codex, "finish on signal"),
            "popover",
            None,
        )
        .unwrap();
    wait(&engine, parent.request.id, |r| r.reply == "Hel");
    let child = engine
        .handoff(
            Uuid::new_v4(),
            None,
            parent.request.id,
            &notes.id,
            None,
            "finish on signal",
        )
        .unwrap();
    wait(&engine, child.request.id, |r| r.reply == "Hel");
    fs::write(parent.request.cwd.join("finish-turn"), []).unwrap();
    wait(&engine, parent.request.id, |r| r.status.is_terminal());
    let scope = "amplefile-agent";
    let chat = &parent.request.chat_id;
    let request = parent.request_id.as_deref().unwrap();
    assert!(!engine.chat_work(scope, chat).unwrap().unwrap().can_continue);
    assert!(
        engine
            .continue_chat_work(Uuid::new_v4(), scope, chat, request)
            .is_err()
    );
    engine
        .report(
            Uuid::new_v4(),
            Some(&notes.id),
            child.request.id,
            json!({"summary":"Checked the notes","outcome":"succeeded"}),
        )
        .unwrap();
    fs::write(folder.join("finish-turn"), []).unwrap();
    wait(&engine, child.request.id, |r| r.status.is_terminal());
    assert!(engine.chat_work(scope, chat).unwrap().unwrap().can_continue);
    let resumed = engine
        .continue_chat_work(Uuid::new_v4(), scope, chat, request)
        .unwrap();
    assert!(resumed.is_agent);
    assert!(resumed.request.prompt.contains("Checked the notes"));
    assert!(!resumed.request.prompt.contains("finish on signal"));
    assert!(
        engine
            .continue_chat_work(Uuid::new_v4(), scope, chat, request)
            .is_err()
    );
    assert_eq!(
        wait(&engine, resumed.request.id, |r| r.status.is_terminal()).status,
        TurnStatus::Succeeded
    );
    assert_eq!(
        engine.request(request).unwrap()["record"]["continuationCount"],
        1
    );
    engine.shutdown();
}

fn background_jobs_suite() {
    use amplefile_engine::EngineOperation as Op;
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let cwd = tmp.path().join("files");
    fs::create_dir(&cwd).unwrap();
    let folder = amplefile_core::Registry::connect(&state, &cwd).unwrap();
    let programs = HashMap::from([(Harness::Codex, env::current_exe().unwrap())]);
    let e = Engine::open_with_programs(&state, programs.clone()).unwrap();
    let owner = Some(folder.id.as_str());
    let turn = e
        .start_worker(
            request(&cwd, Harness::Codex, "finish on signal"),
            &folder.id,
        )
        .unwrap();
    let task = turn.request.id;
    wait(&e, task, |r| r.reply == "Hel");
    let suffix = " Settings → Automations → Limits shows this number.";
    let limits = [
        (
            "x".repeat(4 * 1024 * 1024 + 1),
            vec![],
            "A question may be at most 4096 KB of text.",
        ),
        (
            "Choose".into(),
            (0..65).map(|i| i.to_string()).collect(),
            "A question may offer at most 64 choices.",
        ),
        (
            "Choose".into(),
            vec!["x".repeat(4097)],
            "Each choice may be at most 4 KB of text.",
        ),
    ];
    for (text, options, message) in limits {
        let refusal = e.ask_with_options(
            Uuid::new_v4(),
            owner,
            task,
            amplefile_engine::QuestionInput {
                text: &text,
                options: &options,
                respondent: "person",
                asynchronous: false,
            },
        );
        assert_eq!(
            refusal.unwrap_err().to_string(),
            format!("{message}{suffix}")
        );
    }
    for (result, message) in [
        (
            json!({"outcome":"succeeded","summary":"x".repeat(4 * 1024 * 1024 + 1)}),
            "A result summary may be at most 4096 KB of text.",
        ),
        (
            json!({"outcome":"succeeded","summary":"Done","data":"x".repeat(16 * 1024 * 1024)}),
            "Result details may be at most 16384 KB of JSON.",
        ),
    ] {
        assert_eq!(
            e.report(Uuid::new_v4(), owner, task, result)
                .unwrap_err()
                .to_string(),
            format!("{message}{suffix}")
        );
    }
    let too_long = Op::JobStart {
        task,
        command: "x".repeat(1024 * 1024 + 1),
        name: None,
        cwd: None,
        timeout: None,
        interactive: false,
        service: false,
    };
    assert_eq!(
        e.operate(Uuid::new_v4(), owner, too_long)
            .unwrap_err()
            .to_string(),
        format!(
            "A background job's command can be at most 1024 KiB; this one is 1025 KiB.{suffix}"
        )
    );
    let invalid_wait = e
        .harness_tool(
            task,
            Uuid::new_v4(),
            "job_start".into(),
            json!({"command": "exit 0", "wait": -0.25}),
        )
        .unwrap_err();
    assert_eq!(
        invalid_wait.to_string(),
        "The tool arguments do not match its schema."
    );
    // The released schema accepts fractional waits above the CLI's 600 s cap.
    let tool = e
        .harness_tool(
            task,
            Uuid::new_v4(),
            "job_start".into(),
            json!({
                "command": "printf 'Tool job finished\n'",
                "wait": 600.25,
            }),
        )
        .unwrap();
    let listed = e
        .harness_tool(task, Uuid::new_v4(), "job_output".into(), json!({}))
        .unwrap();
    let tool_job = listed["structuredContent"]["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|job| job["command"] == "printf 'Tool job finished\n'")
        .unwrap();
    assert_eq!(tool_job["surface"], "tool");
    assert_eq!(tool_job["state"], "exited", "{tool}");
    assert_eq!(tool_job["exitCode"], 0, "{tool}");
    let op = Op::JobStart {
        task,
        command: r#"test -t 0 || exit 1
printf 'ready for answer\n'
read -r reply
printf 'got %s\n' "$reply"
printf done > made-by-job.txt"#
            .into(),
        name: Some("Interactive fixture".into()),
        cwd: None,
        timeout: Some((fixture_timeout() * 2).as_secs()),
        interactive: true,
        service: false,
    };
    let receipt = Uuid::new_v4();
    let first = e.operate(receipt, owner, op.clone()).unwrap();
    assert_eq!(first["job"]["surface"], "cli");
    let job = first["job"]["jobId"].as_str().unwrap().to_owned();
    let mut observer = request(&cwd, Harness::Codex, "wait");
    observer.chat_id = "job-observer".into();
    let observer = e.start_worker(observer, &folder.id).unwrap();
    let list_jobs = || {
        e.harness_tool(
            observer.request.id,
            Uuid::new_v4(),
            "job_output".into(),
            json!({}),
        )
        .unwrap()
    };
    assert!(
        list_jobs()["structuredContent"]["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|listed| listed["jobId"] == job)
    );
    assert_eq!(e.operate(receipt, owner, op).unwrap()["job"]["jobId"], job);
    assert!(
        e.operate(
            Uuid::new_v4(),
            Some("unknown"),
            Op::JobShow { job: job.clone() }
        )
        .is_err()
    );
    let output = |pattern: Option<&str>, read: Option<Uuid>| Op::JobOutput {
        job: job.clone(),
        offset: None,
        limit: None,
        wait: Some(fixture_timeout().as_secs_f64()),
        until: pattern.map(str::to_owned),
        task: read,
    };
    let ready = e
        .operate(
            Uuid::new_v4(),
            owner,
            output(Some("ready for answer"), None),
        )
        .unwrap();
    assert!(
        ready["output"]["content"]
            .as_str()
            .unwrap()
            .contains("ready for answer"),
        "{ready}"
    );
    e.operate(
        Uuid::new_v4(),
        owner,
        Op::JobInput {
            task,
            job: job.clone(),
            text: "testing\n".into(),
            eof: false,
        },
    )
    .unwrap();
    let done = e
        .operate(Uuid::new_v4(), owner, output(None, Some(task)))
        .unwrap();
    assert!(
        !list_jobs()["structuredContent"]["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|listed| listed["jobId"] == job)
    );
    e.stop(observer.request.id).unwrap();
    assert_eq!(done["job"]["exitCode"], 0, "{done}");
    assert_eq!(done["job"]["history"]["status"], "captured", "{done}");
    assert_eq!(done["job"]["delivery"]["by"], "read");
    assert!(
        done["output"]["content"]
            .as_str()
            .unwrap()
            .contains("got testing")
    );
    let check = e
        .operate(
            Uuid::new_v4(),
            owner,
            Op::Checklist {
                task,
                items: json!([{"text":"Inspect job output","status":"done"}]),
            },
        )
        .unwrap();
    assert_eq!(check["items"][0]["status"], "done");
    let start = Op::JobStart {
        task,
        command: "while test ! -e finish-job; do sleep 0.02; done; printf 'background result\n'"
            .into(),
        name: None,
        cwd: None,
        timeout: Some((fixture_timeout() * 2).as_secs()),
        interactive: false,
        service: false,
    };
    let job2 = e.operate(Uuid::new_v4(), owner, start).unwrap()["job"]["jobId"]
        .as_str()
        .unwrap()
        .to_owned();
    let service = e
        .operate(
            Uuid::new_v4(),
            owner,
            Op::JobStart {
                task,
                command:
                    "while test ! -e finish-service; do sleep 0.02; done; printf 'service ended\n'"
                        .into(),
                name: Some("Fixture service".into()),
                cwd: None,
                timeout: Some((fixture_timeout() * 2).as_secs()),
                interactive: false,
                service: true,
            },
        )
        .unwrap()["job"]["jobId"]
        .as_str()
        .unwrap()
        .to_owned();
    let in_overview = || {
        let digest = e.overview(None).unwrap();
        let running = digest["running"].as_array().unwrap();
        running
            .iter()
            .filter(|row| row["ref"]["conversationId"] == turn.request.chat_id)
            .count()
    };
    assert_eq!(in_overview(), 1);
    fs::write(cwd.join("finish-turn"), "").unwrap();
    wait(&e, task, |r| r.status.is_terminal());
    assert!(e.has_unsettled_work(&folder.id));
    assert_eq!(in_overview(), 1, "a job still holds the request open");
    fs::write(cwd.join("finish-job"), "").unwrap();
    let deadline = Instant::now() + fixture_timeout();
    let wake_id = loop {
        let delivered = e
            .operate(Uuid::new_v4(), owner, Op::JobShow { job: job2.clone() })
            .unwrap();
        if let Some(id) = delivered["job"]["delivery"]["taskId"].as_str() {
            assert_eq!(delivered["job"]["delivery"]["by"], "follow_up");
            break Uuid::parse_str(id).unwrap();
        }
        assert!(
            Instant::now() < deadline,
            "Missing job continuation {:?}",
            e.request(&task.to_string())
        );
        std::thread::sleep(Duration::from_millis(15));
    };
    let wake = e
        .wait_for_turn(wake_id, fixture_timeout())
        .unwrap()
        .expect("The recorded job continuation did not finish.");
    assert_eq!(wake.status, TurnStatus::Succeeded, "{wake:?}");
    assert!(wake.request.prompt.contains("background result"));
    let request_id = turn.request_id.as_deref().unwrap();
    let check = || e.request(request_id).unwrap()["record"].clone();
    assert_eq!(check()["state"], "done");
    assert!(
        e.has_unsettled_work(&folder.id),
        "the live service must block folder removal"
    );
    assert_eq!(in_overview(), 0, "a service does not keep the request open");
    fs::write(cwd.join("finish-service"), []).unwrap();
    let until = Instant::now() + fixture_timeout();
    loop {
        let record = check();
        if record["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["jobId"] == service && row["state"] == "exited")
        {
            assert_eq!(record["state"], "done");
            assert_eq!(record["turns"].as_array().unwrap().len(), 2);
            assert!(
                !e.chat_work(&folder.id, &turn.request.chat_id)
                    .unwrap()
                    .unwrap()
                    .can_continue
            );
            break;
        }
        assert!(Instant::now() < until, "The service did not settle");
        std::thread::sleep(Duration::from_millis(15));
    }
    let holding = e
        .start_worker(request(&cwd, Harness::Codex, "wait"), &folder.id)
        .unwrap();
    wait(&e, holding.request.id, |r| r.reply == "Hel");
    let running = e
        .operate(
            Uuid::new_v4(),
            owner,
            Op::JobStart {
                task: holding.request.id,
                command: "printf 'started\n'; sleep 300".into(),
                name: None,
                cwd: None,
                timeout: None,
                interactive: false,
                service: false,
            },
        )
        .unwrap();
    let job3 = running["job"]["jobId"].as_str().unwrap().to_owned();
    e.operate(
        Uuid::new_v4(),
        owner,
        Op::JobOutput {
            job: job3.clone(),
            offset: None,
            limit: None,
            wait: Some(3.0),
            until: Some("started".into()),
            task: None,
        },
    )
    .unwrap();
    e.stop(holding.request.id).unwrap();
    let stopped = e
        .operate(
            Uuid::new_v4(),
            owner,
            Op::JobOutput {
                job: job3,
                offset: None,
                limit: None,
                wait: Some(6.0),
                until: None,
                task: None,
            },
        )
        .unwrap();
    assert_eq!(stopped["job"]["state"], "stopped");
    assert_eq!(stopped["job"]["stoppedBy"], "request");
    e.shutdown();
    drop(e);
    let fresh = Engine::open_with_programs(&state, programs).unwrap();
    let records = fresh.list(None).unwrap();
    assert_eq!(records.len(), 4);
    assert!(
        records
            .iter()
            .any(|record| record.request.id == observer.request.id)
    );
    println!(
        "PASS real PTY input, bounded scoped job reads, immutable admission, History, request Stop and exactly one background-job wake."
    );
}

fn working_copy_suite() {
    use amplefile_engine::{EngineOperation, WorktreeAction as Action};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("profile");
    let repo = tmp.path().join("source");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let result = std::process::Command::new("git")
            .args(args)
            .current_dir(&repo)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    git(&["init", "-q"]);
    let source = amplefile_core::Registry::connect(&root, &repo).unwrap();
    fs::write(repo.join("note.txt"), "committed").unwrap();
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=AmpleFile Test",
        "-c",
        "user.email=fixture@localhost",
        "commit",
        "-qm",
        "Fixture",
    ]);
    fs::write(repo.join("note.txt"), "uncommitted").unwrap();
    let e = Engine::open_with_programs(
        &root,
        HashMap::from([(Harness::Codex, env::current_exe().unwrap())]),
    )
    .unwrap();
    let parent = e
        .start_worker(request(&repo, Harness::Codex, "wait"), &source.id)
        .unwrap();
    wait(&e, parent.request.id, |r| r.reply == "Hel");
    let op = |action, id: Option<&str>| EngineOperation::Worktree {
        task: parent.request.id,
        action,
        id: id.map(str::to_owned),
        revision: None,
    };
    let receipt = Uuid::new_v4();
    let own = Some(source.id.as_str());
    let created = e.operate(receipt, own, op(Action::Create, None)).unwrap()["worktree"].clone();
    let id = created["id"].as_str().unwrap();
    let pin = created["connectedFolderId"].as_str().unwrap();
    assert_ne!(pin, source.id);
    assert_eq!(
        e.operate(receipt, own, op(Action::Create, None)).unwrap()["worktree"],
        created
    );
    let copy = Path::new(created["path"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(copy.join("note.txt")).unwrap(),
        "committed"
    );
    assert_eq!(
        amplefile_core::read_identity(copy).unwrap().unwrap().id,
        pin
    );
    let child = e
        .start_worker(request(copy, Harness::Codex, "wait"), pin)
        .unwrap();
    wait(&e, child.request.id, |r| r.reply == "Hel");
    assert!(
        e.operate(Uuid::new_v4(), own, op(Action::Archive, Some(id)))
            .is_err()
    );
    e.stop(child.request.id).unwrap();
    wait(&e, child.request.id, |r| r.status.is_terminal());
    fs::write(copy.join("private.txt"), "preserved").unwrap();
    e.operate(Uuid::new_v4(), own, op(Action::Archive, Some(id)))
        .unwrap();
    assert!(
        amplefile_core::Registry::load(&root)
            .unwrap()
            .select(pin)
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(copy.join("private.txt")).unwrap(),
        "preserved"
    );
    e.operate(Uuid::new_v4(), own, op(Action::Restore, Some(id)))
        .unwrap();
    assert_eq!(
        amplefile_core::Registry::load(&root)
            .unwrap()
            .select(pin)
            .unwrap()
            .root,
        copy
    );
    assert_eq!(
        fs::read_to_string(repo.join("note.txt")).unwrap(),
        "uncommitted"
    );
    e.shutdown();
    println!(
        "PASS real detached Git worktree with distinct portable identity, committed files only, busy archive refusal, retained changes and same-id restore."
    );
}

fn attachments_suite() {
    let t = tempfile::tempdir().unwrap();
    let st = t.path().join("state");
    let cwd = t.path().join("folder");
    fs::create_dir(&cwd).unwrap();
    let f = amplefile_core::Registry::connect(&st, &cwd).unwrap();
    let programs = Harness::ALL
        .into_iter()
        .map(|h| (h, env::current_exe().unwrap()))
        .collect();
    let e = Engine::open_with_programs(&st, programs).unwrap();
    let name = "explicit-picture.png";
    let path = cwd.join(name);
    image::RgbImage::new(2, 2).save(&path).unwrap();
    let evil = cwd.join("link.png");
    std::os::unix::fs::symlink(&path, &evil).unwrap();
    assert!(
        e.start_worker_message(
            request(&cwd, Harness::Codex, "invalid"),
            &f.id,
            "cli",
            None,
            &["link.png".into()],
            &[],
        )
        .is_err()
    );
    fs::write(cwd.join(" note.txt"), "an explicit note about saffron").unwrap();
    fs::write(cwd.join("note.txt "), "second selected note").unwrap();
    fs::write(cwd.join("note.txt"), "a private unselected note").unwrap();
    let selected = cwd.join("note.txt ").to_string_lossy().into_owned();
    let refs = amplefile_engine::agent_references(&st, std::slice::from_ref(&selected)).unwrap();
    assert_eq!(refs[0].target, selected);
    let reserved = amplefile_engine::worker_file_references(
        &st,
        &cwd,
        &f.id,
        &[".AmpleFile/connected-folder.json".into()],
    )
    .unwrap_err();
    assert_eq!(
        reserved.to_string(),
        "Reserved metadata cannot be attached."
    );
    for h in Harness::ALL {
        let req = request(&cwd, h, "verify attachment");
        let t = e
            .start_worker_message(
                req.clone(),
                &f.id,
                "cli",
                None,
                &[name.into(), " note.txt".into(), "note.txt ".into()],
                &[],
            )
            .unwrap();
        let r = wait(&e, t.request.id, |r| r.status.is_terminal());
        assert_eq!(r.status, TurnStatus::Succeeded, "{r:?}");
        assert_eq!(r.attachments[0].target, name);
        let chat = amplefile_core::read_chat(&cwd, &t.request.chat_id).unwrap();
        assert_eq!(chat[0].details["attachments"][0]["sourcePath"], name);
        assert_eq!(chat[0].details["attachments"][1]["sourcePath"], " note.txt");
        assert_eq!(chat[0].details["attachments"][2]["sourcePath"], "note.txt ");
        assert!(
            !serde_json::to_string(&chat)
                .unwrap()
                .contains("an explicit note about saffron")
        );
        assert!(!e.start_worker(req, &f.id).is_ok());
    }
    for h in [Harness::Codex, Harness::Pi, Harness::Antigravity] {
        let mut turn = request(&cwd, h, "wait to steer");
        turn.chat_id = format!("steer-{}", h.id());
        let live = e.start_worker(turn, &f.id).unwrap();
        wait(&e, live.request.id, |r| r.can_steer);
        assert!(
            e.steer(Uuid::new_v4(), Some("other"), live.request.id, "invalid")
                .is_err()
        );
        let ack = e
            .steer(
                Uuid::new_v4(),
                Some(&f.id),
                live.request.id,
                "Use the new instructions",
            )
            .unwrap();
        assert_eq!(ack["accepted"], true);
        let done = wait(&e, live.request.id, |r| r.status.is_terminal());
        assert_eq!(done.reply, "followed the steer");
        assert!(!done.can_steer);
        let messages = amplefile_core::read_chat(&cwd, &done.request.chat_id).unwrap();
        assert!(
            messages
                .iter()
                .any(|m| m.content == "Use the new instructions"
                    && m.details["delivery"] == "steer"
                    && m.details["turnId"] == done.request.id.to_string())
        );
    }
    println!(
        "PASS Codex, Pi and Antigravity live steering, scoped acknowledgement, same turn identity and portable history."
    );
    let custom_refusal = e
        .compact(
            Uuid::new_v4(),
            Some(&f.id),
            &format!("chat-{}", Harness::ClaudeCode.id()),
            Some("Keep the plan"),
        )
        .unwrap_err();
    assert_eq!(
        custom_refusal.to_string(),
        "This harness takes no compaction instructions. Compact the Chat without instructions."
    );
    for h in Harness::ALL {
        let chat = format!("chat-{}", h.id());
        let before = amplefile_core::read_chat(&cwd, &chat).unwrap();
        let instructions = (h == Harness::Pi).then_some("Keep the plan");
        let task = e
            .compact(Uuid::new_v4(), Some(&f.id), &chat, instructions)
            .unwrap();
        let done = wait(&e, task.request.id, |r| r.status.is_terminal());
        assert_eq!(done.status, TurnStatus::Succeeded, "{done:?}");
        assert!(done.compaction);
        assert!(done.offers_compaction());
        let after = amplefile_core::read_chat(&cwd, &chat).unwrap();
        let (notice, kept) = after.split_last().unwrap();
        assert_eq!(notice.kind.as_deref(), Some("context_compaction"));
        assert_eq!(notice.role, "system");
        assert_eq!(
            serde_json::to_value(kept).unwrap(),
            serde_json::to_value(before).unwrap()
        );
    }
    let pi_session = e
        .list(Some("chat-pi"))
        .unwrap()
        .into_iter()
        .find(|turn| !turn.compaction)
        .unwrap()
        .session_id;
    let mut switched = request(&cwd, Harness::Codex, "use Codex for this turn");
    switched.chat_id = "chat-pi".into();
    let switched = e.start_worker(switched, &f.id).unwrap();
    wait(&e, switched.request.id, |turn| turn.status.is_terminal());
    e.choose_model(
        Some(&f.id),
        Some("chat-pi"),
        Some(amplefile_engine::ModelChoice {
            id: Harness::Pi,
            model: "fixture/small".into(),
            thinking: None,
        }),
    )
    .unwrap();
    let compact = e
        .compact(
            Uuid::new_v4(),
            Some(&f.id),
            "chat-pi",
            Some("Keep the plan"),
        )
        .unwrap();
    let compact = wait(&e, compact.request.id, |turn| turn.status.is_terminal());
    assert_eq!(compact.status, TurnStatus::Succeeded, "{compact:?}");
    assert_eq!(compact.request.harness, Harness::Pi);
    assert_eq!(compact.session_id, pi_session);
    fs::write(cwd.join("no-acp-compaction"), "").unwrap();
    let refused = e
        .compact(Uuid::new_v4(), Some(&f.id), "chat-copilot", None)
        .unwrap();
    let refused = wait(&e, refused.request.id, |r| r.status.is_terminal());
    assert!(!refused.offers_compaction());
    assert_eq!(
        refused.error.as_deref(),
        Some("This harness does not offer /compact for this Chat.")
    );
    println!(
        "PASS silent compaction for five harnesses, including advertised ACP commands, Pi instructions and explicit refusals."
    );
    let prompt = request(&cwd, Harness::Codex, "verify Agent references");
    fs::write(cwd.join("agent.txt"), "explicit-agent-attachment-body").unwrap();
    let t = e
        .start_agent_message(
            prompt,
            "popover",
            None,
            &["agent.txt".into(), "https://example.test/fixture".into()],
            std::slice::from_ref(&f.id),
        )
        .unwrap();
    let r = wait(&e, t.request.id, |r| r.status.is_terminal());
    assert_eq!(r.status, TurnStatus::Succeeded);
    assert_eq!(
        r.attachments[0].target,
        cwd.join("agent.txt").to_string_lossy()
    );
    assert_eq!(r.attachments[1].kind, "url");
    assert_eq!(
        r.addressed_connected_folder_ids,
        std::slice::from_ref(&f.id)
    );
    let messages = amplefile_core::read_chat(&r.request.cwd, &r.request.chat_id).unwrap();
    let prompt = messages
        .iter()
        .find(|message| message.role == "user")
        .unwrap();
    assert_eq!(prompt.details["addressedConnectedFolderIds"], json!([f.id]));
    println!(
        "PASS all five vendor wire formats for explicitly attached images, portable Worker paths, machine-local Agent references, symlink refusal and replay identity."
    );
}
fn copy_and_overview_suite() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let dir = scratch.path().join("docs");
    fs::create_dir(&dir).unwrap();
    let folder = amplefile_core::Registry::connect(&state, &dir).unwrap();
    let e = Engine::open_with_programs(
        &state,
        HashMap::from([(Harness::Codex, env::current_exe().unwrap())]),
    )
    .unwrap();
    let initial = e.overview(None).unwrap();
    assert_eq!(initial["cursor"], "");
    let one = e
        .start_worker(
            request(&dir, Harness::Codex, "private request content"),
            &folder.id,
        )
        .unwrap();
    let task = one.request.id;
    let settled = wait(&e, task, |r| r.status.is_terminal());
    let chat = &settled.request.chat_id;
    let receipt = Uuid::new_v4();
    let copy = e
        .copy_chat(receipt, &folder.id, chat, Some("Branch"))
        .unwrap();
    assert_eq!(copy["sessionForked"], true, "{copy}");
    assert_eq!(copy["copiedMessages"], 2);
    assert_eq!(
        e.copy_chat(receipt, &folder.id, chat, Some("Branch"))
            .unwrap(),
        copy
    );
    assert!(
        e.copy_chat(receipt, &folder.id, chat, Some("Something else"))
            .is_err()
    );
    let branch = copy["conversation"]["id"].as_str().unwrap();
    let msgs = amplefile_core::read_chat(&dir, branch).unwrap();
    assert!(msgs.iter().all(|m| !m.details.contains_key("requestId") && m.id!=settled.assistant_message_id()));
    let mut q = request(&dir, Harness::Codex, "another direction");
    q.chat_id = branch.to_string();
    let current = e.start_worker(q, &folder.id).unwrap();
    assert_ne!(current.session_id, settled.session_id);
    assert!(current.session_id.is_some());
    wait(&e, current.request.id, |r| r.status.is_terminal());
    let held = e
        .start_worker(request(&dir, Harness::Codex, "wait"), &folder.id)
        .unwrap();
    wait(&e, held.request.id, |r| r.reply == "Hel");
    assert!(
        e.authorize_copy(&folder.id, chat, Some(held.request.id), None)
            .is_ok()
    );
    assert!(
        e.authorize_copy(&folder.id, branch, Some(held.request.id), None)
            .is_err()
    );
    assert!(
        e.authorize_copy(&folder.id, chat, None, Some(held.request.id))
            .is_err()
    );
    let while_running = e.copy_chat(Uuid::new_v4(), &folder.id, chat, None).unwrap();
    assert_eq!(while_running["copiedMessages"], 2);
    assert_ne!(while_running["sessionForked"], true);
    assert!(e.stop_agent(&held.request.id.to_string()).is_err());
    e.stop(held.request.id).unwrap();
    wait(&e, held.request.id, |r| r.status.is_terminal());
    let agent = e
        .start_agent(request(&dir, Harness::Codex, "wait"), "popover", None)
        .unwrap();
    wait(&e, agent.request.id, |r| r.reply == "Hel");
    assert!(
        e.authorize_copy(&folder.id, chat, None, Some(agent.request.id))
            .is_ok()
    );
    let v = e.overview(None).unwrap();
    assert!(
        v["running"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["kind"] == "agent-request")
    );
    assert!(!v.to_string().contains("private request content"));
    let cursor = v["cursor"].as_str().unwrap();
    assert_eq!(
        e.mark_overview_seen("popover", cursor).unwrap()["advanced"],
        true
    );
    assert_eq!(
        e.mark_overview_seen("popover", cursor).unwrap()["advanced"],
        false
    );
    assert_eq!(e.overview(None).unwrap()["seen"]["popover"], cursor);
    assert!(e.mark_overview_seen("other", cursor).is_err());
    let chat = &agent.request.chat_id;
    assert_eq!(
        e.while_agent_chat_settled(chat, || Ok(()))
            .and_then(|change| change.finish())
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::WouldBlock
    );
    e.ask(
        Uuid::new_v4(),
        None,
        agent.request.id,
        "Which file?",
        &[],
        "person",
    )
    .unwrap();
    wait(&e, agent.request.id, |r| r.status.is_terminal());
    assert_eq!(
        e.request(&agent.request.id.to_string()).unwrap()["record"]["state"],
        "waiting"
    );
    assert_eq!(
        e.while_agent_chat_settled(chat, || Ok(()))
            .and_then(|change| change.finish())
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(
        e.worker_chat_activity()
            .iter()
            .any(|row| row.folder == "amplefile-agent" && row.chat == *chat && row.question)
    );
    assert_eq!(
        e.stop_agent(&agent.request.id.to_string()).unwrap()["stopped"],
        true
    );
    assert_eq!(
        e.stop_agent(&agent.request.id.to_string()).unwrap()["stopped"],
        false
    );
    e.while_agent_chat_settled(chat, || Ok(()))
        .unwrap()
        .finish()
        .unwrap();

    let other = e
        .start_agent(request(&dir, Harness::Codex, "wait"), "popover", None)
        .unwrap();
    wait(&e, other.request.id, |r| r.reply == "Hel");
    let stopped = e.stop_agent(&other.request.id.to_string()).unwrap();
    assert_eq!(stopped["ampleFileAgentAborted"], true);
    assert_eq!(
        wait(&e, other.request.id, |r| r.status.is_terminal()).status,
        TurnStatus::Stopped
    );
    e.shutdown();
    println!(
        "PASS settled Chat copies, independent Codex fork, running source prefix, owner-aware copy and stop, private overview and monotonic seen cursor."
    );
}

fn codex_catalog_suite() {
    let temp = tempfile::tempdir().unwrap();
    let exe = env::current_exe().unwrap();
    let engine = Engine::open_with_programs(
        temp.path(),
        Harness::ALL.map(|h| (h, exe.clone())).into_iter().collect(),
    )
    .unwrap();
    let dir = temp.path().join("native-engine-v1");
    let processes = dir.join("codex-discovery-processes");
    for (account, readiness, has_models) in [
        (
            json!({"account":{"type":"chatgpt"}}),
            HarnessReadiness::Connected,
            true,
        ),
        (
            json!({"account":null,"requiresOpenaiAuth":true}),
            HarnessReadiness::SignInNeeded,
            false,
        ),
        (
            json!({"account":null,"requiresOpenaiAuth":false}),
            HarnessReadiness::ProtocolReady,
            true,
        ),
    ] {
        fs::write(
            dir.join("codex-discovery-account.json"),
            account.to_string(),
        )
        .unwrap();
        fs::write(&processes, "").unwrap();
        let entry = engine
            .model_catalog(true)
            .into_iter()
            .find(|e| e.status.harness == Harness::Codex)
            .unwrap();
        assert_eq!(entry.status.readiness, readiness);
        assert_eq!(!entry.models.is_empty(), has_models);
        assert_eq!(fs::read_to_string(&processes).unwrap(), "app-server\n");
        if readiness == HarnessReadiness::SignInNeeded {
            let work = tempfile::tempdir().unwrap();
            let owner = amplefile_core::Registry::connect(temp.path(), work.path()).unwrap();
            let turn = engine
                .start_worker(request(work.path(), Harness::Codex, "wait"), &owner.id)
                .unwrap();
            wait(&engine, turn.request.id, |t| t.reply == "Hel");
            assert_eq!(engine.image_settings().unwrap()["models"], json!([]));
            let picture = |input| {
                engine
                    .harness_tool(
                        turn.request.id,
                        Uuid::new_v4(),
                        "generate_image".into(),
                        input,
                    )
                    .unwrap_err()
                    .to_string()
            };
            assert_eq!(
                picture(json!({"prompt":"Draw a tree"})),
                "No picture maker is set up. If you have a picture tool of your own, make the picture with that. Otherwise tell the person that pictures need Codex signed in (Settings → AI Providers → AI Agent Apps) or an OpenAI or Google API key (Settings → AI Providers → Image Providers)."
            );
            assert_eq!(
                picture(json!({"prompt":"Draw a tree", "model":{"provider":"codex","id":"codex"}})),
                "Codex is not ready to make pictures. Leave the model out to use another, or ask the person to sign in to Codex in Settings → AI Providers."
            );
            engine.stop(turn.request.id).unwrap();
            wait(&engine, turn.request.id, |t| t.status.is_terminal());
        }
    }
    engine.shutdown();
    println!(
        "PASS one Codex app-server per account and model discovery, signed-in, signed-out and external-auth configurations."
    );
}

fn claude_login_suite() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let cwd = dir.path().join("work");
    fs::create_dir(&cwd).unwrap();
    let program = env::current_exe().unwrap();
    let programs = Harness::ALL
        .map(|h| (h, program.clone()))
        .into_iter()
        .collect::<HashMap<_, _>>();
    let h = Harness::ClaudeCode;
    let engine = Engine::open_with_programs(&state, programs.clone()).unwrap();
    let login_file = state.join("native-engine-v1/claude-fixture-login.json");
    let configure = |method: &str, expiry: &str| {
        fs::write(
            &login_file,
            json!({
                "loggedIn": true,
                "authMethod": method,
                "apiProvider": "firstParty",
                "loginExpiresAt": expiry,
                "email": "fixture@example.invalid"
            })
            .to_string(),
        )
        .unwrap();
    };
    let ready = |engine: &Engine, refresh| {
        engine
            .model_catalog(refresh)
            .into_iter()
            .find(|v| v.status.harness == h)
            .unwrap()
            .status
            .readiness
    };
    let run = |engine: &Engine, message: &str| {
        let turn = engine.start(request(&cwd, h, message)).unwrap();
        wait(engine, turn.request.id, |r| r.status.is_terminal())
    };
    configure("claude.ai", "2199-01-01T00:00:00Z");
    assert_eq!(ready(&engine, true), HarnessReadiness::Connected);
    assert_eq!(
        run(&engine, "vendor-unavailable").status,
        TurnStatus::Failed
    );
    assert_eq!(ready(&engine, false), HarnessReadiness::Connected);
    let failed = run(&engine, "vendor-expired-grant");
    assert_eq!(failed.status, TurnStatus::Failed);
    assert!(failed.error.unwrap().contains("OAuth session expired"));
    assert_eq!(ready(&engine, false), HarnessReadiness::SignInNeeded);
    let mark = fs::read_to_string(state.join("native-engine-v1/claude-oauth-rejection")).unwrap();
    assert!(mark.len() == 64 && mark.bytes().all(|v| v.is_ascii_hexdigit()));
    engine.shutdown();
    drop(engine);
    let engine = Engine::open_with_programs(&state, programs).unwrap();
    assert_eq!(ready(&engine, false), HarnessReadiness::SignInNeeded);
    configure("apiKey", "2199-01-01T00:00:00Z");
    assert_eq!(ready(&engine, true), HarnessReadiness::Connected);
    configure("claude.ai", "2199-01-02T00:00:00Z");
    assert_eq!(ready(&engine, true), HarnessReadiness::Connected);
    fs::write(
        state.join("native-engine-v1/claude-fixture-expire-after-read"),
        b"",
    )
    .unwrap();
    assert_eq!(ready(&engine, true), HarnessReadiness::SignInNeeded);
    configure("claude.ai", "2000-01-01T00:00:00Z");
    assert_eq!(ready(&engine, true), HarnessReadiness::SignInNeeded);
    engine.shutdown();
    eprintln!(
        "PASS Claude OAuth terminal rejection invalidates cached models, persists across restart and is scoped to the rejected grant. Transport failures preserve readiness."
    );
}
fn installed_suite() {
    use std::os::unix::fs::symlink;
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let folder_path = scratch.path().join("folder");
    fs::create_dir(&folder_path).unwrap();
    let f = amplefile_core::Registry::connect(&state, &folder_path).unwrap();
    let tmp = state.join("engine");
    let target = env::current_exe().unwrap();
    for d in [
        "tools/pi/bin",
        "tools/github-copilot-cli/1.0.121/npm/bin",
        "tools/codex/1.2.3/bin",
        "userdata",
        "caches",
    ] {
        fs::create_dir_all(tmp.join(d)).unwrap();
    }
    let pi = tmp.join("tools/pi/bin/pi");
    symlink(&target, &pi).unwrap();
    let copilot = tmp.join("tools/github-copilot-cli/1.0.121/npm/bin/copilot");
    symlink(&target, &copilot).unwrap();
    fs::write(tmp.join("caches/copilot.json"), r#"{"version":"1.0.121"}"#).unwrap();
    let codex = tmp.join("tools/codex/1.2.3/bin/codex");
    symlink(&target, &codex).unwrap();
    fs::write(
        tmp.join("tools/codex/active.json"),
        r#"{"version":"1.2.3"}"#,
    )
    .unwrap();
    fs::write(
        tmp.join("tools/codex/1.2.3/.install-complete.json"),
        r#"{"version":"1.2.3","target":"fixture"}"#,
    )
    .unwrap();
    fs::write(
        tmp.join("tools/codex/1.2.3/codex-package.json"),
        r#"{"layoutVersion":1,"version":"1.2.3","target":"fixture","entrypoint":"bin/codex"}"#,
    )
    .unwrap();
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let agy = tmp.join(format!("tools/antigravity-acp/{os}-{arch}"));
    let rid = "a".repeat(64);
    let release = agy.join("versions").join(&rid);
    fs::create_dir_all(&release).unwrap();
    fs::write(
        agy.join("active.json"),
        json!({"releaseId":rid}).to_string(),
    )
    .unwrap();
    symlink(&target, release.join("antigravity")).unwrap();
    fs::write(
        release.join(".install-complete.json"),
        json!({
            "releaseId": rid,
            "executable": {
                "name": "antigravity",
                "bytes": fs::metadata(&target).unwrap().len()
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        tmp.join("userdata/settings.json"),
        json!({
            "providerInstances": {
                "codex": {
                    "driver": "codex",
                    "config": {
                        "setupMode": "managed"
                    }
                },
                "antigravity": {
                    "driver": "antigravity"
                },
                "claudeAgent": {
                    "enabled": false
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let e = Engine::open(&state).unwrap();
    for (h, expected) in [
        (Harness::Pi, pi),
        (Harness::Copilot, copilot),
        (Harness::Codex, codex),
        (Harness::Antigravity, release.join("antigravity")),
    ] {
        assert_eq!(e.executable(h), Some(expected));
        assert!(
            e.model_catalog(false)
                .iter()
                .any(|c| c.status.harness == h && c.ready())
        );
        let t = e
            .start_worker(request(&folder_path, h, "from the installed binary"), &f.id)
            .unwrap();
        assert_eq!(
            wait(&e, t.request.id, |t| t.status.is_terminal()).status,
            TurnStatus::Succeeded
        );
    }
    assert!(e.executable(Harness::ClaudeCode).is_none());
    println!(
        "PASS managed Pi symlink, active Codex and Antigravity release records and pinned Copilot discovery across model readiness and real Engine entrypoints."
    );
}

fn retention_suite() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    for sub in ["requests/results", "jobs"] {
        fs::create_dir_all(state.join(sub)).unwrap();
    }
    let old = "req-20250101000000-01234567";
    let hold = "req-20250101000000-abcdef01";
    let fresh = "req-20260101000000-abcdef02";
    let question = "q-20250101000000-12345678";
    let job = "job-20250101000000-98765432";
    let at = "2025-01-01T00:00:00.000Z";
    let new_at = "2099-01-01T00:00:00.000Z";
    let mut record = fs::File::create(state.join("requests/requests.jsonl")).unwrap();
    for (id, root, when) in [(old, old, at), (hold, hold, at), (fresh, hold, new_at)] {
        writeln!(
            record,
            "{}",
            json!({
                "schema": "amplefile.request.v1",
                "requestId": id,
                "rootId": root,
                "state": "done",
                "settledAt": when,
                "turns": [],
                "owner": {
                    "conversationId": "archive"
                },
                "results": [],
                "questionIds": if id==old{vec![question]}else{vec![]}
            })
        )
        .unwrap();
    }
    fs::write(
        state.join("requests/questions.jsonl"),
        format!(
            "{}\n",
            json!({"requestId":old,"questionId":question,"state":"answered"})
        ),
    )
    .unwrap();
    fs::create_dir_all(state.join("requests/results").join(old)).unwrap();
    fs::write(
        state
            .join("requests/results")
            .join(old)
            .join("summary.json"),
        "old",
    )
    .unwrap();
    fs::create_dir_all(state.join("jobs").join(job)).unwrap();
    fs::write(state.join("jobs").join(job).join("output.log"), "expired").unwrap();
    fs::write(
        state.join("jobs/jobs.jsonl"),
        format!(
            "{}\n",
            json!({
                "schema": "amplefile.job.v1",
                "jobId": job,
                "requestId": old,
                "state": "exited",
                "settledAt": at,
                "createdAt": at,
                "name": "fixture"
            })
        ),
    )
    .unwrap();
    let e = Engine::open_with_programs(state, HashMap::new()).unwrap();
    let outcome = e.purge_if_due().unwrap();
    assert_eq!(outcome["requestsPurged"], 1, "{outcome}");
    assert_eq!(outcome["jobsPurged"], 1);
    assert_eq!(e.purge_if_due().unwrap()["due"], false);
    assert!(e.request(old).is_err());
    assert!(e.request(hold).is_ok() && e.request(fresh).is_ok());
    assert!(!state.join("jobs").join(job).exists());
    assert!(!state.join("requests/results").join(old).exists());
    drop(e);
    let e = Engine::open_with_programs(state, HashMap::new()).unwrap();
    assert!(e.request(old).is_err());
    assert!(e.request(hold).is_ok());
    println!(
        "PASS released 30-day request and job retention, recent-child retention for a whole family, payload cleanup and restart."
    );
}

fn budget_suite() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let dir = tmp.path().join("work");
    fs::create_dir(&dir).unwrap();
    let owner = amplefile_core::Registry::connect(&state, &dir).unwrap();
    let programs = Harness::ALL
        .into_iter()
        .map(|h| (h, env::current_exe().unwrap()))
        .collect::<HashMap<_, _>>();
    let engine = Engine::open_with_provider_budget(&state, programs.clone(), Some(0.25)).unwrap();
    let root = request(&dir, Harness::Codex, "wait");
    let parent = engine.start_agent(root, "cli", None).unwrap();
    for i in 0..2 {
        let mut child = request(&dir, Harness::ClaudeCode, "hello");
        child.chat_id = format!("cost-{i}");
        let id = child.id;
        engine
            .start_worker_from(child, &owner.id, "cli", Some(parent.request.id))
            .unwrap();
        wait(&engine, id, |r| r.status.is_terminal());
        let record = engine.request(parent.request_id.as_ref().unwrap()).unwrap()["record"].clone();
        if i == 0 {
            assert!(record["limitHit"].is_null());
        } else {
            assert_eq!(record["limitHit"]["limit"], "providerBudget");
            assert_eq!(record["state"], "failed");
        }
    }
    let error = engine
        .start_worker_from(
            request(&dir, Harness::ClaudeCode, "hello"),
            &owner.id,
            "cli",
            Some(parent.request.id),
        )
        .unwrap_err();
    assert!(error.to_string().contains("0.25"), "{error}");
    engine.shutdown();
    drop(engine);
    let again = Engine::open_with_provider_budget(&state, programs, Some(0.25)).unwrap();
    let r = again.request(parent.request_id.as_ref().unwrap()).unwrap();
    assert_eq!(r["record"]["limitHit"]["limit"], "providerBudget");
    for id in r["record"]["childRequestIds"].as_array().unwrap() {
        let u = again.request(id.as_str().unwrap()).unwrap()["record"]["usage"].clone();
        assert_eq!(u["amountUsd"], 0.25);
        assert_eq!(u["turns"], 1);
    }
}

fn native_background_wait_suite() {
    let cases = [
        (Harness::ClaudeCode, false),
        (Harness::Antigravity, false),
        #[cfg(target_os = "linux")]
        (Harness::ClaudeCode, true),
    ];
    for (harness, detached) in cases {
        let scratch = tempfile::tempdir().unwrap();
        let state = scratch.path().join("state");
        let work = scratch.path().join("work");
        fs::create_dir(&work).unwrap();
        let folder = amplefile_core::Registry::connect(&state, &work).unwrap();
        let engine = Engine::open_with_programs(
            &state,
            HashMap::from([(harness, env::current_exe().unwrap())]),
        )
        .unwrap();
        let turn = engine
            .start_worker(
                request(
                    &work,
                    harness,
                    if detached {
                        "verify detached background wait"
                    } else {
                        "verify native background wait"
                    },
                ),
                &folder.id,
            )
            .unwrap();
        let task = turn.request.id;
        wait(&engine, task, |record| {
            record.reply == "Background work started"
        });
        let call = |args| {
            engine.harness_tool(
                task,
                Uuid::new_v4(),
                "amplefile_engine_background_wait".into(),
                args,
            )
        };
        assert!(call(json!({"taskIds":[]})).is_err());
        if harness == Harness::ClaudeCode {
            assert!(
                call(json!({"taskIds":["fixture-child"]}))
                    .unwrap_err()
                    .to_string()
                    .contains("None of these IDs")
            );
            let result =
                call(json!({"taskIds":["fixture-shell","fixture-child","fixture-shell"]})).unwrap();
            assert_eq!(
                result["structuredContent"],
                json!({"matched":["fixture-shell"],"unmatched":["fixture-child"]})
            );
        } else {
            let cleared =
                call(json!({"taskIds":["shell-token-from-model"],"waiting":false})).unwrap();
            assert_eq!(
                cleared["structuredContent"]["matched"],
                json!(["shell-token-from-model"])
            );
            let reset = call(json!({"taskIds":["shell-token-from-model"]})).unwrap();
            assert_eq!(
                reset["structuredContent"]["matched"],
                json!(["shell-token-from-model"])
            );
        }
        fs::write(work.join("return-from-prompt"), []).unwrap();
        let received = wait(&engine, task, |record| {
            record.reply.contains("The prompt returned")
        });
        assert_eq!(received.status, TurnStatus::Running);
        assert!(
            engine
                .wait_for_turn(task, Duration::from_millis(350))
                .unwrap()
                .is_none()
        );
        fs::write(work.join("finish-background"), []).unwrap();
        let completed = wait(&engine, task, |record| record.status.is_terminal());
        assert_eq!(completed.status, TurnStatus::Succeeded, "{completed:?}");
        let (step_id, status, result) = match (harness, detached) {
            (Harness::ClaudeCode, true) => (
                "fixture-bash",
                "complete",
                "The background process exited. The harness did not report its output or exit status.",
            ),
            (Harness::ClaudeCode, false) => (
                "fixture-bash",
                "succeeded",
                "Fixture shell finished with code 0",
            ),
            _ => (
                "fixture-shell",
                "succeeded",
                "Exit code 0\nFixture command output",
            ),
        };
        let step = completed
            .tools
            .iter()
            .find(|step| step.id == step_id)
            .unwrap();
        assert_eq!(step.detail.as_deref(), Some(result));
        assert_eq!(step.status, status);
        if detached {
            assert!(work.join("provider-returning").is_file());
            assert!(work.join("detached-finished").is_file());
        }
        assert!(call(json!({"taskIds":["fixture-shell"]})).is_err());
        engine.shutdown();
    }
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let work = scratch.path().join("work");
    fs::create_dir(&work).unwrap();
    let folder = amplefile_core::Registry::connect(&state, &work).unwrap();
    let harness = Harness::ClaudeCode;
    let engine = Engine::open_with_programs(
        &state,
        HashMap::from([(harness, env::current_exe().unwrap())]),
    )
    .unwrap();
    let task = engine
        .start_worker(
            request(&work, harness, "verify opaque background disconnect"),
            &folder.id,
        )
        .unwrap()
        .request
        .id;
    wait(&engine, task, |record| {
        record.reply == "Background work started"
    });
    engine
        .harness_tool(
            task,
            Uuid::new_v4(),
            "amplefile_engine_background_wait".into(),
            json!({"taskIds":["fixture-shell"]}),
        )
        .unwrap();
    fs::write(work.join("return-from-prompt"), []).unwrap();
    let completed = wait(&engine, task, |record| record.status.is_terminal());
    assert_eq!(completed.status, TurnStatus::Failed);
    assert!(completed.error.as_deref().is_some_and(|error| {
        error.contains("disconnected before confirming that its background work ended")
    }));
    engine.shutdown();
    println!(
        "PASS Claude Code and Antigravity retain a Worker turn while its native background command is awaited."
    );
}
