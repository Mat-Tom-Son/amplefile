//! The same Rust executable is the external, deterministic protocol peer when
//! the Engine launches it with vendor arguments. No provider or credentials are used.
use amplefile_engine::{Engine, Harness, TurnRecord, TurnRequest, TurnStatus, Uuid};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Write},
    path::Path,
    time::{Duration, Instant},
};

fn emit(value: Value) {
    println!("{value}");
    io::stdout().flush().unwrap();
}
fn response(id: &Value, v: Value) {
    emit(json!({"jsonrpc":"2.0","id":id,"result":v}));
}
fn note(method: &str, params: Value) {
    emit(json!({"method":method,"params":params}));
}
fn human(event: Value) -> Value {
    emit(event);
    let mut line = String::new();
    io::stdin().read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}
fn peer(mode: &str) {
    let mut session = String::new();
    loop {
        let mut line = String::new();
        if io::stdin().read_line(&mut line).unwrap() == 0 {
            break;
        }
        let v: Value = serde_json::from_str(&line).unwrap();
        let id = &v["id"];
        let params = &v["params"];
        if mode == "claude" && v["type"] == "control_request" {
            emit(
                json!({"type":"control_response","response":{"request_id":"models","subtype":"success","response":{"models":[{"resolvedModel":"claude-test","value":"sonnet","displayName":"Claude test","supportedEffortLevels":["low","high"]}]}}}),
            );
            continue;
        }
        if mode == "pi" && v["type"] == "get_state" {
            emit(json!({"type":"response","id":"probe","success":true}));
            continue;
        }
        if mode == "pi" && v["type"] == "get_available_models" {
            emit(
                json!({"type":"response","id":"models","success":true,"data":{"models":[{"provider":"fixture","id":"small","name":"Small"}]}}),
            );
            continue;
        }
        if mode == "claude" && v["type"] == "user" {
            if v["message"]["content"]
                .as_str()
                .is_some_and(|s| s.ends_with("second"))
            {
                assert!(
                    env::args()
                        .collect::<Vec<_>>()
                        .windows(2)
                        .any(|p| p[0] == "--resume" && p[1] == "claude-session")
                );
            }
            if v["message"]["content"]
                .as_str()
                .unwrap()
                .ends_with("interactive")
            {
                let answer = human(
                    json!({"type":"control_request","request_id":"claude-q","request":{"subtype":"can_use_tool","tool_name":"Read","input":{"file_path":"notes.txt"}}}),
                );
                assert_eq!(answer["response"]["response"]["behavior"], "allow");
                emit(
                    json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"action","name":"Read"}]}}),
                );
                emit(
                    json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"action","content":"sample"}]}}),
                );
            }
            emit(json!({"type":"system","subtype":"init","session_id":"claude-session"}));
            emit(
                json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hel"}}}),
            );
            emit(
                json!({"type":"result","subtype":"success","is_error":false,"result":"Hello","session_id":"claude-session"}),
            );
            return;
        }
        if mode == "pi" && v["type"] == "prompt" {
            if v["message"].as_str().unwrap().ends_with("interactive") {
                let a = human(
                    json!({"id":"pi-q","type":"extension_ui_request","method":"confirm","title":"Continue?"}),
                );
                assert_eq!(a["confirmed"], true);
                emit(
                    json!({"type":"tool_execution_start","toolCallId":"action","toolName":"read"}),
                );
                emit(
                    json!({"type":"tool_execution_end","toolCallId":"action","toolName":"read","isError":false}),
                );
            }
            emit(json!({"type":"response","id":"start","success":true}));
            emit(
                json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"Hel"}}),
            );
            emit(
                json!({"type":"agent_end","messages":[{"role":"assistant","stopReason":"stop","content":[{"type":"text","text":"Hello"}]}]}),
            );
            return;
        }
        match v["method"].as_str() {
            Some("initialize") => response(
                id,
                if mode == "codex" {
                    json!({"userAgent":"test"})
                } else {
                    json!({"protocolVersion":1,"agentCapabilities":{"loadSession":true}})
                },
            ),
            Some("initialized") => {}
            Some("account/read") => response(id, json!({"account":{"type":"fixture"}})),
            Some("model/list") => response(
                id,
                json!({"data":[{"id":"fast","displayName":"Fast","isDefault":true},{"id":"deep","displayName":"Deep","supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"high"}],"defaultReasoningEffort":"low"}]}),
            ),
            Some("thread/start") => {
                session = Uuid::new_v4().to_string();
                response(id, json!({"thread":{"id":session}}));
            }
            Some("thread/resume") => {
                session = params["threadId"].as_str().unwrap().into();
                response(id, json!({"thread":{"id":session}}));
            }
            Some("turn/start") => {
                let turn = Uuid::new_v4().to_string();
                let input = params["input"][0]["text"].as_str().unwrap();
                let prompt = input.rsplit("\n\n").next().unwrap();
                if prompt == "carry history" {
                    assert!(input.contains("Earlier messages from this Chat"));
                    assert!(input.contains(r#""role":"assistant""#));
                    assert!(input.contains("Hello"));
                }
                if prompt == "verify effort" {
                    assert_eq!(params["effort"], "high");
                    assert!(env::var_os("AMPLEFILE_CLI_STATE_DIR").is_some());
                }
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open("harness-calls")
                    .unwrap()
                    .write_all(b"call\n")
                    .unwrap();
                note(
                    "item/agentMessage/delta",
                    json!({"threadId":"foreign","turnId":turn,"itemId":"a","delta":"NEVER"}),
                );
                note(
                    "item/agentMessage/delta",
                    json!({"threadId":session,"turnId":turn,"itemId":"a","delta":"Hel"}),
                );
                response(id, json!({"turn":{"id":turn}}));
                if prompt == "interactive" {
                    let a = human(
                        json!({"jsonrpc":"2.0","id":999,"method":"item/tool/requestUserInput","params":{"threadId":session,"turnId":turn,"itemId":"q","questions":[{"id":"format","question":"Which format?","options":[{"label":"Text"}],"isOther":false}],"isBlocking":true}}),
                    );
                    assert_eq!(a["result"]["answers"]["format"]["answers"], json!(["Text"]));
                    note(
                        "item/started",
                        json!({"threadId":session,"turnId":turn,"item":{"type":"commandExecution","id":"action"}}),
                    );
                    note(
                        "item/completed",
                        json!({"threadId":session,"turnId":turn,"item":{"type":"commandExecution","id":"action","status":"completed"}}),
                    );
                }
                if prompt == "make a meeting note" {
                    fs::write("meeting.txt", b"fixture meeting note").unwrap();
                }
                if prompt == "wait" {
                    continue;
                }
                if prompt == "fail" {
                    note(
                        "turn/completed",
                        json!({"threadId":session,"turn":{"id":turn,"status":"failed","error":{"message":"synthetic provider failure"}}}),
                    );
                    continue;
                }
                if prompt == "disconnect" {
                    return;
                }
                note(
                    "item/completed",
                    json!({"threadId":session,"turnId":turn,"item":{"type":"agentMessage","id":"a","text":"Hello"}}),
                );
                note(
                    "turn/completed",
                    json!({"threadId":session,"turn":{"id":turn,"status":"completed"}}),
                );
            }
            Some("session/new") => {
                session = Uuid::new_v4().to_string();
                response(
                    id,
                    json!({"sessionId":session,"configOptions":[{"id":"model","category":"model","currentValue":"small","options":[{"name":"Small","value":"small"}]}]}),
                );
            }
            Some("session/load") => {
                session = params["sessionId"].as_str().unwrap().into();
                response(id, json!({}));
            }
            Some("session/prompt") => {
                if params["prompt"][0]["text"]
                    .as_str()
                    .unwrap()
                    .ends_with("interactive")
                {
                    let a = human(
                        json!({"jsonrpc":"2.0","id":999,"method":"session/request_permission","params":{"sessionId":session,"toolCall":{"title":"Read notes?"},"options":[{"optionId":"once","name":"Allow once","kind":"allow_once"}]}}),
                    );
                    assert_eq!(a["result"]["outcome"]["optionId"], "once");
                    note(
                        "session/update",
                        json!({"sessionId":session,"update":{"sessionUpdate":"tool_call","toolCallId":"action","title":"Read","status":"in_progress"}}),
                    );
                    note(
                        "session/update",
                        json!({"sessionId":session,"update":{"sessionUpdate":"tool_call_update","toolCallId":"action","status":"completed"}}),
                    );
                }
                note(
                    "session/update",
                    json!({"sessionId":"foreign","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"NEVER"}}}),
                );
                note(
                    "session/update",
                    json!({"sessionId":session,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hello"}}}),
                );
                response(id, json!({"stopReason":"end_turn"}));
            }
            _ => {}
        }
    }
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
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let record = engine.get(id).unwrap();
        if done(&record) {
            return record;
        }
        assert!(Instant::now() < deadline, "Timeout: {record:?}");
        std::thread::sleep(Duration::from_millis(8));
    }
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
        assert!(r.session_id.is_some());
        assert_eq!(
            engine.start(first.clone()).unwrap().status,
            TurnStatus::Succeeded
        );
        let messages = amplefile_core::read_chat(&cwd, &first.chat_id).unwrap();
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
    assert_eq!(history.len(), 16);
    assert!(history.iter().all(|r| r.status.is_terminal()));
    println!(
        "PASS Stop drains, concurrent work is refused, and failed or disconnected turns retain partial text after restart."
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
        Some("auth") => emit(json!({"loggedIn":true})),
        Some("app-server") => peer("codex"),
        Some("--print") => peer("claude"),
        Some("--mode") => peer("pi"),
        Some("acp" | "--acp") => peer("acp"),
        _ => {
            suite();
            collaboration_suite();
            automation_suite();
        }
    }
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
    fs::create_dir(state.join("turns")).unwrap();
    let journal = json!({"schema":"amplefile.turn.v1","turnId":old,"requestId":"earlier-act","requestDigest":"fixture","userMessageId":"previous-user","userMessageCreatedAt":"2025-01-01T00:00:00.000Z","connectedFolderId":a.id,"conversationId":"imported","actorKind":"cli","status":"succeeded","userMessagePersisted":true,"acceptedAt":"2025-01-01T00:00:00.000Z","updatedAt":"2025-01-01T00:00:01.000Z","assistantText":"Older excerpt","messageId":"previous-reply"});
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
        let live = wait(&engine, id, |r| r.interaction.is_some());
        let q = live.interaction.unwrap();
        assert!(
            engine
                .answer_interaction(id, &q.id, json!({"unknown":"yes"}))
                .is_err()
        );
        let answer = match h {
            Harness::ClaudeCode => json!({"decision":"allow"}),
            Harness::Pi => json!({"decision":"yes"}),
            Harness::Codex => json!({"format":"Text"}),
            _ => json!({"decision":"once"}),
        };
        engine.answer_interaction(id, &q.id, answer).unwrap();
        let finish = wait(&engine, id, |r| r.status.is_terminal());
        assert_eq!(finish.status, TurnStatus::Succeeded, "{finish:?}");
        assert!(finish.interaction.is_none());
        assert!(
            finish
                .tools
                .iter()
                .any(|v| v.id == "action" && v.status == "succeeded")
        );
    }
    println!(
        "PASS live harness questions, person-selected permissions and streamed tool outcomes for all five protocol fixtures."
    );
    let prompt = request(&docs, Harness::Codex, "wait");
    let origin = engine
        .start_worker_from(prompt, &a.id, "cli", None)
        .unwrap();
    wait(&engine, origin.request.id, |r| r.reply == "Hel");
    let task = origin.request.id;
    let child = engine
        .handoff(
            Uuid::new_v4(),
            Some(&a.id),
            task,
            &b.id,
            Some("child"),
            "wait",
        )
        .unwrap();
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
    assert_eq!(result["record"]["state"], "partial");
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
        std::fs::read_to_string(notes.join(".amplefile/conversations/child.jsonl"))
            .unwrap()
            .lines()
            .all(|l| !l.contains("Prepared a note"))
    );
    engine.stop(task).unwrap();
    wait(&engine, task, |r| r.status.is_terminal());
    engine.shutdown();
    drop(engine);
    let reopened = Engine::open_with_programs(&state, paths).unwrap();
    assert_eq!(
        reopened
            .request(child.request_id.as_deref().unwrap())
            .unwrap()["record"]["state"],
        "partial"
    );
    assert_eq!(reopened.requests(Some(&a.id)).unwrap().len(), 6);
    println!(
        "PASS machine-local Agent Chat, request lineage, folder-scoped handoff, report file digest, exactly-once answer, stopped questions, and restart."
    );
}

fn automation_suite() {
    let temp = tempfile::tempdir().unwrap();
    let dir = env::var_os("AMPLEFILE_TEST_AUTOMATIONS").map(std::path::PathBuf::from);
    let tmp_root = dir.as_deref().unwrap_or(temp.path());
    fs::create_dir_all(tmp_root).unwrap();
    let state = tmp_root.join("state");
    let one = tmp_root.join("input");
    let two = tmp_root.join("output");
    fs::create_dir(&one).unwrap();
    fs::create_dir(&two).unwrap();
    let a = amplefile_core::Registry::connect(&state, &one).unwrap();
    let b = amplefile_core::Registry::connect(&state, &two).unwrap();
    let paths = Harness::ALL
        .into_iter()
        .map(|h| (h, env::current_exe().unwrap()))
        .collect::<HashMap<_, _>>();
    let e = Engine::open_with_programs(&state, paths.clone()).unwrap();
    e.choose_model(
        None,
        None,
        Some(amplefile_engine::ModelChoice {
            id: Harness::Codex,
            model: "fast".into(),
            thinking: None,
        }),
    )
    .unwrap();
    let svc = amplefile_engine::Automations::open(&state, e.clone()).unwrap();
    let id = "automation-12345678";
    let decl = json!({"kind":"amplefile.automation","version":6,"id":id,"createdBy":"human","createdAt":"2025-01-01T00:00:00.000Z","title":"Prepare meeting note","trigger":{"kind":"manual"},"steps":[
        {"kind":"chat","id":"write","connectedFolder":a.id,"message":"make a meeting note","model":{"provider":"codex","id":"fast"}},
        {"kind":"files","id":"deliver","fromConnectedFolder":a.id,"from":{"kind":"step-created-files","step":"write","extensions":[".txt"],"maxFiles":5,"maxTotalBytes":1024},"toConnectedFolder":b.id,"to":"Inbox"},
        {"kind":"agent","id":"notify","message":"Delivered {{steps.write.createdFiles}}"}]});
    fs::create_dir(two.join("Inbox")).unwrap();
    let pinned = amplefile_engine::Automations::declaration(decl.clone()).unwrap();
    assert!(
        svc.enable(Uuid::new_v4(), "cli", decl.clone(), "other")
            .is_err()
    );
    svc.enable(
        Uuid::new_v4(),
        "cli",
        decl.clone(),
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let receipt = Uuid::new_v4();
    let run = svc.run(receipt, "cli", id).unwrap();
    let rid = run["runId"].as_str().unwrap();
    fn settled(svc: &amplefile_engine::Automations, id: &str) -> Value {
        let start = Instant::now();
        loop {
            let r = svc.run_status(id).unwrap();
            if r["outcome"] != "accepted" {
                return r;
            }
            assert!(start.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    let done = settled(&svc, rid);
    assert_eq!(done["outcome"], "succeeded", "{done}");
    assert_eq!(
        fs::read(two.join("Inbox/meeting.txt")).unwrap(),
        b"fixture meeting note"
    );
    assert_eq!(svc.run(receipt, "cli", id).unwrap()["runId"], rid);
    let hops = svc
        .receipts(Some(id))
        .unwrap()
        .into_iter()
        .filter(|r| r["scope"] == "hop" && r["outcome"] == "succeeded")
        .collect::<Vec<_>>();
    assert_eq!(hops.len(), 3);
    let mut wait = decl.clone();
    wait["steps"] = json!([{"kind":"chat","id":"hold","connectedFolder":a.id,"message":"wait"}]);
    let next = amplefile_engine::Automations::declaration(wait.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        wait,
        next["digest"].as_str().unwrap(),
    )
    .unwrap();
    let r = svc.run(Uuid::new_v4(), "cli", id).unwrap();
    let held = r["runId"].as_str().unwrap();
    svc.stop(Uuid::new_v4(), "cli", held).unwrap();
    assert_eq!(settled(&svc, held)["outcome"], "stopped");
    svc.disable(Uuid::new_v4(), "cli", id).unwrap();
    assert!(svc.run(Uuid::new_v4(), "cli", id).is_err());
    let mut watch = decl.clone();
    watch["id"] = "automation-watch123".into();
    watch["trigger"] = json!({"kind":"files-changed","connectedFolder":a.id,"watch":{"kind":"tree","path":"","recursive":false,"extensions":[".md"]},"debounceSeconds":1,"cooldownMinutes":0});
    watch["steps"] =
        json!([{"kind":"agent","id":"notify","message":"Files: {{trigger.changedFiles}}."}]);
    let wd = amplefile_engine::Automations::declaration(watch.clone()).unwrap();
    svc.enable(Uuid::new_v4(), "cli", watch, wd["digest"].as_str().unwrap())
        .unwrap();
    assert!(svc.has_active_triggers());
    svc.tick().unwrap();
    fs::write(one.join("ignored.bin"), "ignored").unwrap();
    svc.tick().unwrap();
    fs::write(one.join("inbox.md"), "watched").unwrap();
    svc.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    svc.tick().unwrap();
    let accepted = svc
        .receipts(Some("automation-watch123"))
        .unwrap()
        .into_iter()
        .find(|r| r["scope"] == "run" && r["outcome"] == "accepted")
        .unwrap();
    assert_eq!(accepted["cause"]["changedPaths"], json!(["inbox.md"]));
    assert_eq!(
        settled(&svc, accepted["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    fs::rename(one.join("inbox.md"), one.join("renamed.md")).unwrap();
    svc.tick().unwrap();
    svc.disable(Uuid::new_v4(), "cli", "automation-watch123")
        .unwrap();
    assert!(!svc.has_active_triggers());
    let mut once = decl.clone();
    once["id"] = "automation-onetime1".into();
    once["trigger"] = json!({"kind":"at","at":"2020-01-01T00:00:00.000Z","ifMissed":"run"});
    once["steps"] = json!([{"id":"notify","kind":"agent","message":"One time"}]);
    let sum = amplefile_engine::Automations::declaration(once.clone()).unwrap();
    svc.enable(Uuid::new_v4(), "cli", once, sum["digest"].as_str().unwrap())
        .unwrap();
    svc.tick().unwrap();
    let claim = svc.show("automation-onetime1").unwrap()["atOccurrence"]["runId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(settled(&svc, &claim)["outcome"], "succeeded");
    svc.tick().unwrap();
    assert_eq!(
        svc.receipts(Some("automation-onetime1"))
            .unwrap()
            .iter()
            .filter(|r| r["scope"] == "run" && r["outcome"] == "accepted")
            .count(),
        1
    );
    println!(
        "PASS top-level file watch, extension filter, debounced exact changed path, one-time occurrence claim and manual-only scheduler idle."
    );
    svc.shutdown();
    e.shutdown();
    drop(svc);
    drop(e);
    let journal = state.join("automations/receipts.jsonl");
    let mut resume = run;
    resume["runId"] = "run-interrupted".into();
    resume["outcome"] = "accepted".into();
    writeln!(
        fs::OpenOptions::new().append(true).open(journal).unwrap(),
        "{resume}"
    )
    .unwrap();
    let e = Engine::open_with_programs(&state, paths).unwrap();
    let s = amplefile_engine::Automations::open(&state, e).unwrap();
    assert_eq!(
        s.run_status("run-interrupted").unwrap()["outcome"],
        "interrupted"
    );
    println!(
        "PASS digest-pinned Automation, ordered Worker/file/Agent steps, additive History-pinned handoff, dedup, stop and interrupted restart."
    );
}
