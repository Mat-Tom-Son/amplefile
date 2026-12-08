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
    path::Path,
    time::{Duration, Instant},
};

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "fixtures/slow_share.rs"]
mod slow_share;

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
fn background_fixture_gate(name: &str) {
    let deadline = Instant::now() + Duration::from_secs(6);
    while !Path::new(name).is_file() {
        assert!(Instant::now() < deadline, "Missing fixture signal {name}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn peer(mode: &str) {
    let mut session = String::new();
    let mut held_turn = String::new();
    let mut experimental = false;
    let mut claude_mode = String::from("default");
    let mut standing = String::new();
    loop {
        let mut line = String::new();
        if io::stdin().read_line(&mut line).unwrap() == 0 {
            break;
        }
        let mut v: Value = serde_json::from_str(&line).unwrap();
        let p = match mode {
            "claude" => &v["message"]["content"],
            "pi" => &v["message"],
            "codex" => &v["params"]["input"],
            _ => &v["params"]["prompt"],
        };
        let text = p
            .as_str()
            .or_else(|| p.get(0)?.get("text")?.as_str())
            .unwrap_or("")
            .to_owned();
        if text.ends_with("verify attachment") {
            assert!(text.contains("explicit-picture.png"));
            assert!(text.contains("an explicit note about saffron"));
            assert!(!text.contains("a private unselected note"));
            let (data, prefix) = match mode {
                "claude" => (p[1]["source"]["data"].as_str().unwrap(), "iVBOR"),
                "codex" => (p[1]["url"].as_str().unwrap(), "data:image/png;base64,iVBOR"),
                "pi" => (v["images"][0]["data"].as_str().unwrap(), "iVBOR"),
                _ => (p[1]["data"].as_str().unwrap(), "iVBOR"),
            };
            assert!(data.starts_with(prefix));
            if mode == "claude" {
                v["message"]["content"] = json!(text.to_owned());
            }
        }
        if text.ends_with("verify Agent references") {
            assert!(
                text.contains("explicit-agent-attachment-body")
                    && text.contains("https://example.test/fixture")
            );
        }

        let id = &v["id"];
        let params = &v["params"];
        if mode == "claude" && v["request"]["subtype"] == "set_permission_mode" {
            let mode = &v["request"]["mode"];
            let args: Vec<_> = env::args().collect();
            assert!(args.windows(2).any(|w| w == ["--permission-mode", "default"]));
            if mode == "bypassPermissions" {
                assert!(args.iter().any(|s| s == "--allow-dangerously-skip-permissions"));
            }
            let denied = fs::read_to_string("disabled-claude-modes").unwrap_or_default();
            let success = !denied.lines().any(|s| Some(s) == mode.as_str());
            emit(json!({
                "type": "control_response",
                "response": {
                    "request_id": v["request_id"],
                    "subtype": if success {"success"} else {"error"},
                    "response": {
                        "mode": mode
                    }
                }
            }));
            if success { claude_mode = mode.as_str().unwrap().to_owned(); }
            continue;
        }
        if mode == "claude" && v["type"] == "control_request" {
            emit(
                json!({
                    "type": "control_response",
                    "response": {
                        "request_id": "models",
                        "subtype": "success",
                        "response": {
                            "models": [
                                {
                                    "resolvedModel": "claude-test",
                                    "value": "sonnet",
                                    "displayName": "Claude test",
                                    "supportedEffortLevels": ["low","high"]
                                }
                            ]
                        }
                    }
                }),
            );
            continue;
        }
        if mode == "pi" && v["type"] == "get_state" {
            emit(json!({
                "type": "response",
                "id": "probe",
                "success": true,
                "data": {
                    "model": {
                        "provider": "fixture",
                        "id": "small"
                    },
                    "thinkingLevel": "medium"
                }
            }));
            continue;
        }
        if mode == "pi" && v["type"] == "get_available_models" {
            emit(
                json!({
                    "type": "response",
                    "id": "models",
                    "success": true,
                    "data": {
                        "models": [
                            {
                                "provider": "fixture",
                                "id": "small",
                                "name": "Small",
                                "reasoning": true,
                                "thinkingLevelMap": {
                                    "minimal": null,
                                    "xhigh": "high"
                                }
                            }
                        ]
                    }
                }),
            );
            continue;
        }
        if mode == "claude"
            && v["type"] == "user"
            && v["message"]["content"]
                .as_str()
                .is_some_and(|s| s.starts_with("/compact"))
        {
            emit(json!({"type":"system","subtype":"compact_boundary"}));
            emit(json!({"type":"result","subtype":"success","is_error":false}));
            continue;
        }
        if mode == "pi" && v["type"] == "compact" {
            emit(
                json!({
                    "type": "response",
                    "id": id,
                    "command": "compact",
                    "success": true,
                    "data": {
                        "summary": "shorter context"
                    }
                }),
            );
            continue;
        }
        if mode == "claude" && v["type"] == "user" {
            let prompt = v["message"]["content"].as_str().unwrap_or_default();
            if prompt.ends_with("record work activity") {
                emit(
                    json!({
                        "type": "stream_event",
                        "event": {
                            "type": "content_block_start",
                            "content_block": {
                                "type": "thinking",
                                "thinking": ""
                            }
                        }
                    }),
                );
                emit(
                    json!({
                        "type": "stream_event",
                        "event": {
                            "type": "content_block_delta",
                            "delta": {
                                "type": "thinking_delta",
                                "thinking": "Check the source."
                            }
                        }
                    }),
                );
                emit(json!({"type":"stream_event","event":{"type":"content_block_stop"}}));
                emit(json!({"type":"assistant","message":{"content":[
                    {"type":"tool_use","id":"read","name":"Read","input":{"file_path":"notes.md"}},
                    {"type":"tool_use","id":"write","name":"Write","input":{"file_path":"report.md"}}
                ]}}));
                emit(json!({"type":"user","message":{"content":[
                    {"type":"tool_result","tool_use_id":"read","content":"notes"},
                    {"type":"tool_result","tool_use_id":"write","content":"report"}
                ]}}));
            }
            if prompt.ends_with("verify native background wait") {
                emit(json!({"type":"system","subtype":"init","session_id":"background-claude"}));
                emit(
                    json!({"type":"system","subtype":"task_started","session_id":"background-claude",
                    "task_id":"fixture-child","task_type":"local_agent"}),
                );
                emit(
                    json!({"type":"system","subtype":"task_started","session_id":"background-claude",
                    "task_id":"fixture-shell","task_type":"local_bash","is_backgrounded":true}),
                );
                emit(
                    json!({"type":"stream_event","event":{"type":"content_block_delta",
                    "delta":{"type":"text_delta","text":"Background work started"}}}),
                );
                background_fixture_gate("return-from-prompt");
                emit(json!({"type":"result","subtype":"success","is_error":false,
                    "result":"The prompt returned","session_id":"background-claude"}));
                background_fixture_gate("finish-background");
                emit(json!({"type":"system","subtype":"task_notification","session_id":"background-claude",
                    "task_id":"fixture-shell","status":"completed"}));
                return;
            }
            if let Some(expected) = prompt.rsplit("\n\n").next().unwrap_or(prompt).strip_prefix("expect-mode ") {
                assert_eq!(claude_mode, expected);
            }
            if prompt.contains("expect-mode ") {
                fs::write("runtime-negotiated", []).unwrap();
                background_fixture_gate("runtime-inspected");
                let reply = human(
                    json!({"type":"control_request","request_id":"claude-permission",
                    "request":{"subtype":"can_use_tool","tool_name":"Read","input":{"file_path":"notes.txt"}}}),
                );
                assert_eq!(
                    reply["response"]["response"],
                    json!({
                        "behavior":"deny","message":"Ask the person through AmpleFile’s chat ask verb."
                    })
                );
            }
            if prompt.ends_with("vendor-expired-grant") || prompt.ends_with("vendor-unavailable") {
                let result = if prompt.ends_with("vendor-expired-grant") {
                    "Failed to authenticate: OAuth session expired and could not be refreshed"
                } else {
                    "The harness did not finish connecting."
                };
                emit(
                    json!({"type":"result","subtype":"error_during_execution","is_error":true,"result":result}),
                );
                return;
            }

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
                    json!({
                        "type": "control_request",
                        "request_id": "claude-q",
                        "request": {
                            "subtype": "can_use_tool",
                            "tool_name": "AskUserQuestion",
                            "input": {
                                "questions": [
                                    {
                                        "question": "Which format?",
                                        "options": [
                                            {
                                                "label": "Text"
                                            }
                                        ]
                                    }
                                ]
                            }
                        }
                    }),
                );
                assert_eq!(answer["response"]["response"]["behavior"], "allow");
                assert_eq!(
                    answer["response"]["response"]["updatedInput"]["answers"]["Which format?"],
                    "Text"
                );
                emit(
                    json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"action","name":"Read"}]}}),
                );
                emit(
                    json!({
                        "type": "user",
                        "message": {
                            "content": [
                                {
                                    "type": "tool_result",
                                    "tool_use_id": "action",
                                    "content": "sample"
                                }
                            ]
                        }
                    }),
                );
            }
            emit(json!({"type":"system","subtype":"init","session_id":"claude-session"}));
            emit(
                json!({
                    "type": "stream_event",
                    "event": {
                        "type": "content_block_delta",
                        "delta": {
                            "type": "text_delta",
                            "text": "Hel"
                        }
                    }
                }),
            );
            emit(
                json!({
                    "type": "result",
                    "subtype": "success",
                    "is_error": false,
                    "result": "Hello",
                    "session_id": "claude-session",
                    "usage": {
                        "input_tokens": 3,
                        "cache_read_input_tokens": 2,
                        "cache_creation_input_tokens": 4,
                        "output_tokens": 6
                    },
                    "modelUsage": {
                        "fixture": {
                            "costUSD": 0.25,
                            "inputTokens": 9,
                            "outputTokens": 6
                        }
                    }
                }),
            );
            return;
        }
        if mode == "pi" && v["type"] == "steer" {
            assert_eq!(v["message"], "Use the new instructions");
            emit(
                json!({"type":"response","id":id,"command":"steer","success":true,"data":{"disposition":"queued"}}),
            );
            emit(
                json!({
                    "type": "agent_end",
                    "messages": [
                        {
                            "role": "assistant",
                            "stopReason": "stop",
                            "content": [
                                {
                                    "type": "text",
                                    "text": "followed the steer"
                                }
                            ]
                        }
                    ]
                }),
            );
            emit(json!({"type":"agent_settled"}));
            return;
        }
        if mode == "pi" && v["type"] == "prompt" {
            let prompt = v["message"].as_str().unwrap_or_default();
            if let Some(call) = prompt
                .rsplit("\n\n")
                .next()
                .unwrap_or(prompt)
                .strip_prefix("picture step fixture ")
                .and_then(|prompt| prompt.strip_suffix(" wait to steer"))
            {
                emit(
                    json!({"type":"tool_execution_start","toolCallId":"fixture-picture-event",
                    "toolName":"generate_image","args":{"amplefileCall":call}}),
                );
            }
            if v["message"]
                .as_str()
                .is_some_and(|s| s.ends_with("record work activity"))
            {
                for (event, delta) in [
                    ("thinking_start", ""),
                    ("thinking_delta", "Check the source."),
                    ("thinking_end", ""),
                ] {
                    emit(
                        json!({"type":"message_update","assistantMessageEvent":{"type":event,"delta":delta}}),
                    );
                }
                for (tool, path) in [("read", "notes.md"), ("write", "report.md")] {
                    emit(
                        json!({"type":"tool_execution_start","toolCallId":tool,"toolName":tool,"args":{"path":path}}),
                    );
                    emit(
                        json!({"type":"tool_execution_end","toolCallId":tool,"toolName":tool,"isError":false}),
                    );
                }
            }
            if v["message"]
                .as_str()
                .is_some_and(|s| s.ends_with("wait to steer"))
            {
                emit(
                    json!({
                        "type": "response",
                        "command": "prompt",
                        "id": "start",
                        "success": true,
                        "data": {
                            "disposition": "started"
                        }
                    }),
                );
                continue;
            }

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
            for _ in 0..2 {
                emit(
                    json!({
                        "type": "message_end",
                        "message": {
                            "role": "assistant",
                            "model": "small",
                            "provider": "fixture",
                            "usage": {
                                "input": 3,
                                "cacheRead": 2,
                                "cacheWrite": 4,
                                "output": 6,
                                "cost": {
                                    "total": 0.125
                                }
                            }
                        }
                    }),
                );
            }
            emit(
                json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"Hel"}}),
            );
            emit(
                json!({
                    "type": "agent_end",
                    "messages": [
                        {
                            "role": "assistant",
                            "stopReason": "stop",
                            "content": [
                                {
                                    "type": "text",
                                    "text": "Hello"
                                }
                            ]
                        }
                    ]
                }),
            );
            emit(json!({"type":"agent_settled"}));
            return;
        }
        if v["method"] == "initialize" && mode == "codex" {
            experimental = v["params"]["capabilities"]["experimentalApi"] == true;
        }
        match v["method"].as_str() {
            Some("initialize") => response(
                id,
                if mode == "codex" {
                    json!({"userAgent":"test"})
                } else {
                    json!({
                        "protocolVersion": 1,
                        "agentInfo": {
                            "name": "fixture",
                            "version": "1.5.25"
                        },
                        "agentCapabilities": {
                            "loadSession": true,
                            "promptCapabilities": {
                                "image": true
                            }
                        }
                    })
                },
            ),
            Some("initialized") => {}
            Some("account/read") => response(
                id,
                fs::read("codex-discovery-account.json")
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_else(|| json!({"account":{"type":"fixture"}})),
            ),
            Some("model/list") => response(
                id,
                json!({
                    "data": [
                        {
                            "id": "fast",
                            "displayName": "Fast",
                            "isDefault": true
                        },
                        {
                            "id": "deep",
                            "displayName": "Deep",
                            "supportedReasoningEfforts": [
                                {
                                    "reasoningEffort": "low"
                                },
                                {
                                    "reasoningEffort": "high"
                                }
                            ],
                            "defaultReasoningEffort": "low"
                        }
                    ]
                }),
            ),
            Some("thread/start" | "thread/fork") => {
                standing = params["developerInstructions"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
                session = Uuid::new_v4().to_string();
                response(id, json!({"thread":{"id":session},"model":"fixture"}));
            }
            Some("thread/resume") => {
                standing = params["developerInstructions"]
                    .as_str()
                    .unwrap_or_default()
                    .into();
                session = params["threadId"].as_str().unwrap().into();
                response(id, json!({"thread":{"id":session},"model":"fixture"}));
            }
            Some("thread/compact/start") => {
                note(
                    "item/completed",
                    json!({"threadId":session,"turnId":"compact","item":{"type":"contextCompaction","id":"boundary"}}),
                );
                response(id, json!({}));
            }
            Some("turn/steer") => {
                assert_eq!(held_turn, params["expectedTurnId"].as_str().unwrap());
                assert_eq!(params["input"][0]["text"], "Use the new instructions");
                response(id, json!({"turnId":held_turn}));
                note(
                    "item/completed",
                    json!({
                        "threadId": session,
                        "turnId": held_turn,
                        "item": {
                            "type": "agentMessage",
                            "id": "a",
                            "text": "followed the steer"
                        }
                    }),
                );
                note(
                    "turn/completed",
                    json!({"threadId":session,"turn":{"id":held_turn,"status":"completed"}}),
                );
            }
            Some("turn/start") => {
                assert!(experimental, "granular policy requires a negotiated capability");
                assert_eq!(params["approvalPolicy"], json!({"granular":{
                    "mcp_elicitations":true,"request_permissions":false,"rules":false,
                    "sandbox_approval":false,"skill_approval":false
                }}));
                assert_eq!(params["sandboxPolicy"], json!({"type":"dangerFullAccess"}));
                assert_eq!(params["approvalsReviewer"], "user");
                let turn = Uuid::new_v4().to_string();
                let input = params["input"][0]["text"].as_str().unwrap();
                let prompt = input.rsplit("\n\n").next().unwrap();
                if matches!(
                    prompt,
                    "inspect Worker context"
                        | "inspect Agent context"
                        | "inspect delegated context"
                        | "metric continuation"
                ) {
                    assert!(
                        input.starts_with(
                            "Host environment at the start of this turn (host-owned): local time "
                        ),
                        "{input}"
                    );
                    let expected: Value =
                        serde_json::from_slice(&fs::read("context-fixture.json").unwrap()).unwrap();
                    assert!(standing.contains("## Observing the result of your work"));
                    assert!(!standing.contains("browser_read"));
                    assert!(!standing.contains("`amplefile "));
                    if prompt == "inspect Agent context" {
                        assert!(standing.starts_with("You are the AmpleFile Agent in AmpleFile"));
                        for section in [
                            "See",
                            "Receipts, not gates",
                            "Act",
                            "Long commands",
                            "Automations",
                            "Delegate and follow up",
                            "Attached material",
                            "Report",
                            "Inventory",
                            "Place and organize material",
                        ] {
                            assert!(standing.contains(&format!("## {section}")), "{section}");
                        }
                        assert!(standing.contains("Settings → Computer Control"));
                        assert!(input.contains("Current AmpleFile profile snapshot"));
                        assert!(input.contains(expected["unrelated"].as_str().unwrap()));
                        assert!(input.contains("rolePurpose"));
                        assert!(input.contains("parentConnectedFolderId"));
                    } else {
                        assert!(
                            standing
                                .starts_with("You are this Connected Folder's Worker in AmpleFile")
                        );
                        for snippet in [
                            "## Working with AmpleFile",
                            "### This turn",
                            "### Report, ask, answer, hand off",
                            "### Long commands",
                            "### Stay inside this Connected Folder",
                            "### Work in this Connected Folder",
                            "### Finish",
                            "new task subfolder named with this turn's task id",
                            "--append",
                            "Route by Role",
                            "Keep your own Role true",
                            "set-up-connected-folder.md",
                        ] {
                            assert!(standing.contains(snippet), "{snippet}");
                        }
                        let wire_checkpoint = input
                            .split_once("History capture before this turn (host-owned):\n")
                            .unwrap()
                            .1
                            .lines()
                            .next()
                            .unwrap();
                        let checkpoint: Value = serde_json::from_str(wire_checkpoint).unwrap();
                        let summaries = amplefile_core::list_checkpoints(
                            Path::new(expected["state"].as_str().unwrap()),
                            &env::current_dir().unwrap(),
                        )
                        .unwrap();
                        let persisted = summaries
                            .iter()
                            .find(|row| checkpoint["checkpointId"] == row.checkpoint_id)
                            .expect("History context references a persisted checkpoint");
                        assert_eq!(checkpoint["fileCount"], persisted.file_count);
                        assert_eq!(checkpoint["skippedFileCount"], persisted.skipped_file_count);
                        assert!(!input.contains(expected["unrelated"].as_str().unwrap()));
                        if prompt == "inspect Worker context" {
                            let fixture: Value = serde_json::from_str(include_str!(
                                "fixtures/linux-0.4.1-turn-context.json"
                            ))
                            .unwrap();
                            let golden = fixture["outputs"]["worker"].as_str().unwrap();
                            let seed = &fixture["seed"];
                            let current = input.strip_suffix("\n\ninspect Worker context").unwrap();
                            let (environment, body) = current.split_once('\n').unwrap();
                            assert!(environment.starts_with(
                                "Host environment at the start of this turn (host-owned): local time "
                            ));
                            let (_, fields) = body
                                .split_once("identity (host-owned; use these exact ids):\n")
                                .unwrap();
                            let (fields, _) =
                                fields.split_once("\nPass --connected-folder").unwrap();
                            let actual: Value = serde_json::from_str(fields).unwrap();
                            assert_eq!(actual["connectedFolderId"], expected["owner"]);
                            assert_eq!(actual["taskId"], expected["parent"]);
                            let expected_checkpoint = golden
                                .split_once("History capture before this turn (host-owned):\n")
                                .unwrap()
                                .1
                                .lines()
                                .next()
                                .unwrap();
                            let golden_environment = golden.lines().next().unwrap();
                            let normalized = format!("{golden_environment}\n{body}")
                                .replace(
                                    actual["connectedFolderId"].as_str().unwrap(),
                                    seed["identity"]["connectedFolderId"].as_str().unwrap(),
                                )
                                .replace(
                                    actual["taskId"].as_str().unwrap(),
                                    seed["identity"]["taskId"].as_str().unwrap(),
                                )
                                .replace(
                                    actual["requestId"].as_str().unwrap(),
                                    seed["identity"]["requestId"].as_str().unwrap(),
                                )
                                .replace(
                                    expected["nested"].as_str().unwrap(),
                                    seed["nestedFolders"][0]["connectedFolderId"]
                                        .as_str()
                                        .unwrap(),
                                )
                                .replace(wire_checkpoint, expected_checkpoint);
                            if normalized != golden {
                                fs::write(
                                    "context-mismatch.txt",
                                    format!("actual:\n{normalized}\n\nexpected:\n{golden}"),
                                )
                                .unwrap();
                                panic!("Worker context differs from linux-0.4.1.");
                            }
                        }
                        if prompt == "inspect delegated context" {
                            assert!(input.contains(
                                "Another request delegated this work. Refer to it as parent-"
                            ));
                            assert!(input.contains("Your assignment is the message in this turn."));
                            assert!(input.contains("report back with chat report"));
                            assert!(input.contains("chat ask --to parent"));
                            assert!(!input.contains(expected["parent"].as_str().unwrap()));
                        }
                        if prompt == "metric continuation" {
                            assert!(input.contains(&format!(
                                "This turn continues question {}",
                                expected["question"].as_str().unwrap()
                            )));
                        }
                    }
                }
                if prompt == "provider refuses credentials" {
                    response(id, json!({"turn":{"id":turn}}));
                    note(
                        "turn/completed",
                        json!({"threadId":session,"turn":{
                            "id":turn,"status":"failed","error":{"message":"HTTP 401: private account details",
                            "codexErrorInfo":"unauthorized"}
                        }}),
                    );
                    continue;
                }
                if prompt == "harness session refusal" {
                    emit(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32603,
                        "message":"Session restore failed: 503 database unavailable"}}));
                    return;
                }
                if prompt == "carry history" {
                    assert!(input.contains("Earlier messages from this Chat"));
                    assert!(input.contains(r#""role":"assistant""#));
                    assert!(input.contains("Hello"));
                }
                if matches!(prompt, "verify effort" | "verify chat effort") {
                    assert_eq!(params["effort"], if prompt == "verify chat effort" { "low" } else { "high" });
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
                if prompt == "consent form" {
                    let payload = json!({"threadId":session,"turnId":turn,"mode":"form","serverName":"Fixture service",
                        "message":"Allow this action?","requestedSchema":{"type":"object","properties":{
                           "choice":{"type":"string","enum":["always", "allow_once"]},"persist":{"type":"boolean"}
                        },"required":["choice","persist"]}});
                    let answer=human(json!({"id":3001,"method":"mcpServer/elicitation/request","params":payload}));
                    assert_eq!(answer["result"], json!({"action":"decline"}));
                    let answer=human(json!({"id":3002,"method":"mcpServer/elicitation/request","params":{
                        "mode":"url","threadId":session,"turnId":turn,"serverName":"Fixture service","message":"sign in",
                        "url":"https://example.invalid","elicitationId":"sign-in"
                    }}));
                    assert_eq!(answer["result"], json!({"action":"decline"}));
                    for method in [
                        "item/commandExecution/requestApproval",
                        "item/fileChange/requestApproval",
                    ] {
                        let answer = human(
                            json!({"id":3003,"method":method,"params":{"threadId":session,"turnId":turn}}),
                        );
                        assert_eq!(answer["result"], json!({"decision":"decline"}));
                    }
                }
                if prompt == "inspect child protocol" {
                    for (parent, child) in [("foreign", "unrelated"), (session.as_str(), "reader"), ("reader", "reviewer")] {
                        note("thread/started", json!({
                            "thread": {
                                "id": child,
                                "source": {
                                    "subAgent": {
                                        "thread_spawn": {
                                            "parent_thread_id": parent,
                                            "agent_nickname": child
                                        }
                                    }
                                }
                            }
                        }));
                        note("item/completed", json!({
                            "threadId": parent,
                            "turnId": turn,
                            "item": {
                                "type": "collabAgentToolCall",
                                "id": format!("spawn-{child}"),
                                "tool": "spawnAgent",
                                "senderThreadId": parent,
                                "receiverThreadIds": [child],
                                "prompt": "Check tax",
                                "model": "fixture",
                                "agentsStates": {child:{"status":"running"}}
                            }
                        }));
                    }
                    note("turn/started", json!({"threadId":"reviewer","turn":{"id":"child-turn"}}));
                    let answer = human(json!({
                        "jsonrpc": "2.0",
                        "id": 701,
                        "method": "item/tool/requestUserInput",
                        "params": {
                            "threadId": "reviewer",
                            "turnId": "child-turn",
                            "itemId": "child-question",
                            "questions": [
                                {
                                    "id": "format",
                                    "question": "Which format?",
                                    "options": [
                                        {
                                            "label": "Text"
                                        }
                                    ],
                                    "isOther": false
                                }
                            ],
                            "isBlocking": true
                        }
                    }));
                    assert_eq!(answer["result"]["answers"]["format"]["answers"], json!(["Text"]));
                    note("item/completed", json!({
                        "threadId": "reviewer",
                        "turnId": "child-turn",
                        "item": {
                            "type": "agentMessage",
                            "id": "child-reply",
                            "text": "Child-only result"
                        }
                    }));
                    note("turn/completed", json!({
                        "threadId": "reviewer",
                        "turn": {
                            "id": "child-turn",
                            "status": "completed"
                        }
                    }));
                    note("item/completed", json!({
                        "threadId": session,
                        "turnId": turn,
                        "item": {
                            "type": "collabAgentToolCall",
                            "tool": "wait",
                            "senderThreadId": session,
                            "agentsStates": {
                                "reader": {
                                    "status": "completed",
                                    "message": "Reader done"
                                }
                            }
                        }
                    }));
                }
                if input.contains("generate-fixture-picture-error") {
                    note(
                        "turn/completed",
                        json!({
                            "threadId": session,
                            "turn": {
                                "id": turn,
                                "status": "failed",
                                "error": {
                                    "message": "Synthetic image service failure."
                                }
                            }
                        }),
                    );
                    continue;
                }
                if input.contains("generate-fixture-picture")
                    || input.ends_with("A calm teal banner, no text\n</description>")
                {
                    assert!(input.starts_with("# Make one picture"), "{input}");
                    assert!(input.contains("Shape: wide, about 21:9 (a banner)."));
                    assert!(input.contains("Do not draw it with code or commands."));
                    assert!(input.contains("Do not create, edit, move, or delete any file."));
                    assert!(input.contains("reply with one sentence saying what it shows."));
                    use base64::{Engine as _, engine::general_purpose::STANDARD};
                    let mut bytes = std::io::Cursor::new(Vec::new());
                    image::RgbImage::from_pixel(2, 3, image::Rgb([5, 14, 29]))
                        .write_to(
                            &mut bytes,
                            if input.contains("fixture-jpeg") {
                                image::ImageFormat::Jpeg
                            } else {
                                image::ImageFormat::Png
                            },
                        )
                        .unwrap();
                    note(
                        "item/completed",
                        json!({
                            "threadId": session,
                            "turnId": turn,
                            "item": {
                                "id": "fixture-picture",
                                "type": "imageGeneration",
                                "status": "completed",
                                "result": STANDARD.encode(bytes.get_ref())
                            }
                        }),
                    );
                }
                if prompt == "interactive" {
                    let a = human(
                        json!({
                            "jsonrpc": "2.0",
                            "id": 999,
                            "method": "item/tool/requestUserInput",
                            "params": {
                                "threadId": session,
                                "turnId": turn,
                                "itemId": "q",
                                "questions": [
                                    {
                                        "id": "format",
                                        "question": "Which format?",
                                        "options": [
                                            {
                                                "label": "Text"
                                            }
                                        ],
                                        "isOther": false
                                    }
                                ],
                                "isBlocking": true
                            }
                        }),
                    );
                    assert_eq!(a["result"]["answers"]["format"]["answers"], json!(["Text"]));
                    note(
                        "item/started",
                        json!({"threadId":session,"turnId":turn,"item":{"type":"commandExecution","id":"action"}}),
                    );
                    note(
                        "item/completed",
                        json!({
                            "threadId": session,
                            "turnId": turn,
                            "item": {
                                "type": "commandExecution",
                                "id": "action",
                                "status": "completed"
                            }
                        }),
                    );
                }
                if prompt.starts_with("finish on signal") || prompt == "fail on signal" {
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while !Path::new("finish-turn").exists() {
                        assert!(Instant::now() < deadline, "Missing release signal");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                if prompt == "write two files and report one" {
                    fs::write("generated.md", "reported write").unwrap();
                    note(
                        "item/completed",
                        json!({
                            "threadId": session,
                            "turnId": turn,
                            "item": {
                                "type": "fileChange",
                                "id": "edit",
                                "status": "completed",
                                "changes": [
                                    {
                                        "path": "generated.md",
                                        "kind": {
                                            "type": "add"
                                        }
                                    }
                                ]
                            }
                        }),
                    );

                    fs::write("outside.md", "unattributed output").unwrap();
                }
                if prompt == "make a meeting note" {
                    assert!(standing.contains(
                        r#"The Automation "Prepare meeting note" sent the message in this turn. Nobody is watching while it runs"#
                    ));
                    fs::write("meeting.txt", b"fixture meeting note").unwrap();
                }
                if prompt.starts_with("Delivered ") {
                    assert!(standing.contains(
                        r#"The Automation "Prepare meeting note" sent the message in this turn. Nobody is watching while it runs"#
                    ));
                }
                if let Some(path) = prompt.strip_prefix("Fixture edit after capture: ") {
                    fs::write(path, b"edited after the source turn").unwrap();
                }
                if prompt == "wait to steer" {
                    held_turn = turn;
                    continue;
                }
                for (total, input, output) in [(500, 3, 2), (500, 3, 2), (504, 4, 4)] {
                    note(
                        "thread/tokenUsage/updated",
                        json!({
                            "threadId": session,
                            "turnId": "different-turn",
                            "tokenUsage": {
                                "total": {
                                    "inputTokens": 9000,
                                    "outputTokens": 9000
                                },
                                "last": {
                                    "inputTokens": 8000,
                                    "outputTokens": 8000
                                }
                            }
                        }),
                    );
                    note(
                        "thread/tokenUsage/updated",
                        json!({
                            "threadId": session,
                            "turnId": turn,
                            "tokenUsage": {
                                "total": {
                                    "inputTokens": total,
                                    "outputTokens": total
                                },
                                "last": {
                                    "inputTokens": input,
                                    "outputTokens": output,
                                    "totalTokens": input+output
                                },
                                "modelContextWindow": 65536
                            }
                        }),
                    );
                }
                if prompt == "wait" {
                    continue;
                }
                if matches!(prompt, "fail" | "fail on signal") {
                    note(
                        "turn/completed",
                        json!({
                            "threadId": session,
                            "turn": {
                                "id": turn,
                                "status": "failed",
                                "error": {
                                    "message": "synthetic provider failure"
                                }
                            }
                        }),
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
                    json!({
                        "sessionId": session,
                        "configOptions": [
                            {
                                "id": "model",
                                "category": "model",
                                "currentValue": "small",
                                "options": [
                                    {
                                        "name": "Small",
                                        "value": "small"
                                    }
                                ]
                            }
                        ]
                    }),
                );
            }
            Some("session/load") => {
                session = params["sessionId"].as_str().unwrap().into();
                let available = if Path::new("no-acp-compaction").exists() {
                    json!([])
                } else {
                    json!([{"name":"compact"}])
                };
                note(
                    "session/update",
                    json!({"sessionId":session,"update":{"sessionUpdate":"available_commands_update",
                    "availableCommands":available}}),
                );
                response(
                    id,
                    json!({"configOptions":[{"id":"model","category":"model","currentValue":"small",
                    "options":[{"name":"Small","value":"small"}]}]}),
                );
            }
            Some("session/set_config_option") => response(id, json!({})),
            Some("session/prompt") => {
                if text.ends_with("inspect Copilot standing instructions") {
                    fs::write("copilot-prompt.txt", text).unwrap();
                    response(id, json!({"stopReason":"end_turn"}));
                    continue;
                }
                if text.ends_with("verify native background wait") {
                    let update = |detail| note("session/update", json!({"sessionId":session,"update":detail}));
                    update(json!({"sessionUpdate":"tool_call","toolCallId":"fixture-shell",
                        "kind":"execute","title":"Test Suite","status":"in_progress"}));
                    update(json!({"sessionUpdate":"tool_call","toolCallId":"fixture-daemon",
                        "kind":"execute","rawInput":{"IsDaemon":true},"status":"in_progress"}));
                    update(json!({"sessionUpdate":"agent_message_chunk",
                        "content":{"type":"text","text":"Background work started"}}));
                    background_fixture_gate("return-from-prompt");
                    response(id, json!({"stopReason":"end_turn","usage":{"inputTokens":5}}));
                    update(json!({"sessionUpdate":"agent_message_chunk",
                        "content":{"type":"text","text":"\nThe prompt returned"}}));
                    background_fixture_gate("finish-background");
                    update(json!({
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": "fixture-shell",
                        "status": "completed"
                    }));
                    return;
                }
                if text == "/compact" {
                    assert!(!Path::new("no-acp-compaction").exists());
                    note(
                        "session/update",
                        json!({
                            "sessionId": session,
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": {
                                    "type": "text",
                                    "text": "private compaction status"
                                }
                            }
                        }),
                    );
                    response(id, json!({"stopReason":"end_turn"}));
                    return;
                }
                if text.ends_with("inspect child protocol") {
                    for (id, mcp) in [("native-worker", false), ("unrelated", true)] {
                        note("session/update",json!({
                            "sessionId": session,
                            "update": {
                                "sessionUpdate": "tool_call",
                                "toolCallId": id,
                                "kind": "other",
                                "title": "invoke_subagent",
                                "status": "in_progress",
                                "rawInput": {
                                    "Role": "Reviewer",
                                    "Prompt": "Check tax"
                                },
                                "_meta": {
                                    "is_mcp_tool_call": mcp
                                }
                            }
                        }));
                    }
                    note("session/update",json!({
                        "sessionId": session,
                        "update": {
                            "sessionUpdate": "tool_call_update",
                            "toolCallId": "native-worker",
                            "status": "completed",
                            "rawOutput": "Child-only result"
                        }
                    }));
                }
                if text.ends_with("wait to steer") {
                    held_turn = id.to_string();
                    continue;
                }
                if text == "Use the new instructions" && !held_turn.is_empty() {
                    let original = serde_json::from_str(&held_turn).unwrap();
                    response(&original, json!({"stopReason":"end_turn"}));
                    note(
                        "session/update",
                        json!({
                            "sessionId": session,
                            "update": {
                                "sessionUpdate": "agent_message_chunk",
                                "content": {
                                    "type": "text",
                                    "text": "followed the steer"
                                }
                            }
                        }),
                    );
                    response(id, json!({"stopReason":"end_turn"}));
                    continue;
                }
                if params["prompt"][0]["text"]
                    .as_str()
                    .unwrap()
                    .ends_with("interactive")
                {
                    let options = json!([
                        {"optionId":"always","name":"Allow always","kind":"allow_always"},
                        {"optionId":"once","name":"Allow once","kind":"allow_once"}
                    ]);
                    let permission = |session: &str, kind| {
                        human(json!({
                        "jsonrpc":"2.0","id":999,"method":"session/request_permission",
                        "params":{"sessionId":session,"toolCall":{"kind":kind},"options":options}
                    }))["result"]["outcome"].clone()
                    };
                    assert_eq!(
                        permission("foreign", "execute"),
                        json!({"outcome":"cancelled"})
                    );
                    for kind in [
                        "read",
                        "edit",
                        "delete",
                        "move",
                        "search",
                        "execute",
                        "think",
                        "fetch",
                        "switch_mode",
                        "other",
                    ] {
                        assert_eq!(
                            permission(&session, kind),
                            json!({"outcome":"selected","optionId":"once"}),
                            "active permission for {kind}"
                        );
                    }
                    let shell = std::process::Command::new("/bin/sh")
                        .args(["-c", "printf 'shell ran\n' > acp-shell.txt"])
                        .status()
                        .unwrap();
                    assert!(shell.success());
                    let mut edited = fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open("acp-edit.txt")
                        .unwrap();
                    writeln!(edited, "{session}").unwrap();
                    note(
                        "session/update",
                        json!({
                            "sessionId": session,
                            "update": {
                                "sessionUpdate": "tool_call",
                                "toolCallId": "action",
                                "title": "Read",
                                "status": "in_progress"
                            }
                        }),
                    );
                    note(
                        "session/update",
                        json!({
                            "sessionId": session,
                            "update": {
                                "sessionUpdate": "tool_call_update",
                                "toolCallId": "action",
                                "status": "completed"
                            }
                        }),
                    );
                }
                note(
                    "session/update",
                    json!({
                        "sessionId": "foreign",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": {
                                "type": "text",
                                "text": "NEVER"
                            }
                        }
                    }),
                );
                note(
                    "session/update",
                    json!({
                        "sessionId": session,
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": {
                                "type": "text",
                                "text": "Hello"
                            }
                        }
                    }),
                );
                response(
                    id,
                    json!({
                        "stopReason": "end_turn",
                        "usage": {
                            "inputTokens": 5,
                            "outputTokens": 6,
                            "cachedReadTokens": 11,
                            "thoughtTokens": 3,
                            "totalTokens": 22
                        }
                    }),
                );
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
fn child_protocol_suite() {
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path().join("files");
    fs::create_dir(&cwd).unwrap();
    let state = scratch.path().join("state");
    let folder = amplefile_core::Registry::connect(&state, &cwd).unwrap().id;
    let programs = Harness::ALL.into_iter().map(|h| (h, env::current_exe().unwrap())).collect();
    let engine = Engine::open_with_programs(&state, programs).unwrap();
    for h in [Harness::Codex, Harness::Antigravity] {
        let turn = request(&cwd, h, "inspect child protocol");
        let id = turn.id;
        engine.start_worker(turn, &folder).unwrap();
        if h == Harness::Codex {
            let running = wait(&engine, id, |r| r.interaction.is_some());
            assert_eq!(running.native_question.as_deref(), Some("reviewer"));
            assert_eq!(engine.child_chats(std::slice::from_ref(&folder)).unwrap().iter().filter(|c| c.status == "Question").count(), 1);
            engine.answer_interaction(id, &running.interaction.unwrap().id, json!({"format":"Text"})).unwrap();
        }
        let finished = wait(&engine,id,|r| r.status.is_terminal());
        assert_eq!(finished.status, TurnStatus::Succeeded);
        assert_eq!(finished.reply, "Hello");
        let children = finished.native_children;
        if h == Harness::Codex {
            assert_eq!(children.len(), 2);
            assert_eq!(children[1].parent.as_deref(), Some("reader"));
        } else {
            assert_eq!(children.len(), 1);
            assert_eq!(children[0].title, "Reviewer");
        }
        let last = children.last().unwrap();
        assert_eq!(last.status, "Done");
        assert!(last.steps.iter().any(|s|s.text=="Child-only result"));
        assert!(children.iter().all(|c| c.id != "unrelated" && c.status == "Done"));
        println!("PASS {} native child transcript, scoped identity and completion.", h.label());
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
            assert_eq!(r.context_usage, Some(amplefile_engine::ChatContextUsage { used: 8, capacity: Some(65536) }));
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
        let messages: Vec<_> = amplefile_core::read_chat(&cwd, &first.chat_id).unwrap().into_iter().filter(|m| m.kind.as_deref()!=Some("conversation_title")).collect();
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
    let pi = catalog.iter().find(|p|p.status.harness==Harness::Pi).unwrap();
    let reasoning = pi.models[0].reasoning.as_ref().unwrap();
    assert_eq!(reasoning.levels, ["off", "low", "medium", "high", "xhigh"]);
    assert_eq!(reasoning.initial.as_deref(),Some("medium"));
    let choice = make(Harness::Codex,"deep");
    engine.set_reasoning(&pin,Some("first-chat"),Some(&choice),"low").unwrap();
    assert_eq!(engine.resolve_model(Some(&pin),Some("first-chat")).unwrap().thinking.as_deref(),Some("low"));
    assert_eq!(engine.resolve_model(Some(&pin),Some("second-chat")).unwrap().thinking.as_deref(),Some("high"));
    assert!(engine.set_reasoning(&pin,Some("first-chat"),Some(&make(Harness::Codex,"fast")),"low").is_err());
    let mut turn = request(&cwd,Harness::Codex,"verify chat effort");
    turn.chat_id = "first-chat".into();
    turn.model = Some("deep".into());
    let id=turn.id;
    engine.start_worker(turn,&pin).unwrap();
    assert_eq!(wait(&engine,id,|r|r.status.is_terminal()).status,TurnStatus::Succeeded);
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
    assert_eq!(restarted.resolve_model(Some(&pin),Some("first-chat")).unwrap().thinking.as_deref(),Some("high"));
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
            assert_eq!(step["detail"], path);
            assert_eq!(step["paths"], json!([path]));
        }
        assert_eq!(saved.content, "Hello");
    }
    engine.shutdown();
}

fn automatic_title_suite() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    let folder = tmp.path().join("files");
    fs::create_dir(&folder).unwrap();
    let scope = amplefile_core::Registry::connect(&state, &folder).unwrap().id;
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
    let titles = |chat: &str, source: &str| {
        amplefile_core::read_chat(&folder, chat).unwrap().into_iter()
            .filter(|message| message.details.get("titleSource").and_then(Value::as_str) == Some(source))
            .count()
    };
    let await_title = |chat: &str, source: &str| {
        let deadline = Instant::now() + Duration::from_secs(8);
        while titles(chat, source) == 0 {
            assert!(Instant::now() < deadline, "Missing {source} record for {chat}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    send("chat-invalid", "invalid auxiliary title");
    await_title("chat-invalid", "attempted");
    send("chat-invalid", "second");
    send("chat-generated", "hello");
    await_title("chat-generated", "generated");
    assert_eq!(amplefile_core::chat_summary(&folder, "chat-generated").unwrap().title, "Cedar Delivery Timing");
    engine.shutdown();
    assert_eq!(titles("chat-invalid", "attempted"), 1);
    assert_eq!(titles("chat-invalid", "generated"), 0);
    println!("PASS Worker replies survive invalid generated titles and naming is attempted once per Chat.");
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
            let mut prompt=String::new();
            io::stdin().read_to_string(&mut prompt).unwrap();
            assert!(args.iter().any(|a|a=="--ephemeral") && args.iter().any(|a|a=="read-only"));
            let reply = if prompt.contains("invalid auxiliary title") {"{}".to_owned()} else {json!({
                "title": "Cedar Delivery Timing"
            }).to_string()};
            emit(json!({"type":"item.completed","item":{"type":"agent_message","text":reply}}));
            emit(json!({"type":"turn.completed"}));
        }
        Some("--print") if args.iter().any(|a|a=="--no-session-persistence") => {
            use std::io::Read;
            let mut prompt=String::new();
            io::stdin().read_to_string(&mut prompt).unwrap();
            emit(json!({"type":"result","is_error":false,"result":r#"{"title":"Cedar Delivery Timing"}"#}));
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
    let bin = env::current_exe().unwrap();
    let engine = Engine::open_with_programs(
        &state,
        HashMap::from([(Harness::ClaudeCode, bin.clone()), (Harness::Codex, bin)]),
    )
    .unwrap();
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
        if matches!(h, Harness::Copilot | Harness::Antigravity) {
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
    let recovered = reopened.request(child.request_id.as_deref().unwrap()).unwrap();
    assert_eq!(recovered["record"]["state"], "done");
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
    let deadline = Instant::now() + Duration::from_secs(7);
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
    let paths = HashMap::from([(Harness::Codex, env::current_exe().unwrap())]);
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
    let deadline = Instant::now() + Duration::from_secs(5);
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
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.kind.as_deref() == Some("assistant_continuation"))
            .count(),
        1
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
    let engine = Engine::open_with_programs(
        &state,
        HashMap::from([(Harness::Codex, env::current_exe().unwrap())]),
    )
    .unwrap();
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
    let op=Op::JobStart{task,command:"test -t 0 || exit 1; printf 'ready for answer\n'; read -r reply; printf 'got %s\n' \"$reply\"; printf done > made-by-job.txt".into(),name:Some("Interactive fixture".into()),cwd:None,timeout:Some(8),interactive:true,service:false};
    let receipt = Uuid::new_v4();
    let first = e.operate(receipt, owner, op.clone()).unwrap();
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
        wait: Some(6),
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
        timeout: Some(8),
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
                timeout: Some(30),
                interactive: false,
                service: true,
            },
        )
        .unwrap()["job"]["jobId"]
        .as_str()
        .unwrap()
        .to_owned();
    fs::write(cwd.join("finish-turn"), "").unwrap();
    wait(&e, task, |r| r.status.is_terminal());
    assert!(e.has_unsettled_work(&folder.id));
    fs::write(cwd.join("finish-job"), "").unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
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
        .wait_for_turn(wake_id, Duration::from_secs(30))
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
    fs::write(cwd.join("finish-service"), []).unwrap();
    let until = Instant::now() + Duration::from_secs(30);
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
            wait: Some(3),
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
                wait: Some(6),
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
    fs::write(cwd.join("note.txt"), "an explicit note about saffron").unwrap();
    fs::write(cwd.join("private.txt"), "a private unselected note").unwrap();
    for h in Harness::ALL {
        let req = request(&cwd, h, "verify attachment");
        let t = e
            .start_worker_message(
                req.clone(),
                &f.id,
                "cli",
                None,
                &[name.into(), "note.txt".into()],
                &[],
            )
            .unwrap();
        let r = wait(&e, t.request.id, |r| r.status.is_terminal());
        assert_eq!(r.status, TurnStatus::Succeeded, "{r:?}");
        assert_eq!(r.attachments[0].target, name);
        let chat = amplefile_core::read_chat(&cwd, &t.request.chat_id).unwrap();
        assert_eq!(chat[0].details["attachments"][0]["sourcePath"], name);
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
    assert_eq!(r.addressed_connected_folder_ids, std::slice::from_ref(&f.id));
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
    assert!(e.while_agent_chat_settled(chat, || Ok(())).is_ok());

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
        fs::write(&login_file, json!({
            "loggedIn": true,
            "authMethod": method,
            "apiProvider": "firstParty",
            "loginExpiresAt": expiry,
            "email": "fixture@example.invalid"
        }).to_string()).unwrap();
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
    fs::write(release.join(".install-complete.json"),json!({
        "releaseId": rid,
        "executable": {
            "name": "antigravity",
            "bytes": fs::metadata(&target).unwrap().len()
        }
    }).to_string()).unwrap();
    fs::write(tmp.join("userdata/settings.json"),json!({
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
    }).to_string()).unwrap();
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
        writeln!(record,"{}",json!({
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
        })).unwrap();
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
    fs::write(state.join("jobs/jobs.jsonl"),format!("{}\n",json!({
        "schema": "amplefile.job.v1",
        "jobId": job,
        "requestId": old,
        "state": "exited",
        "settledAt": at,
        "createdAt": at,
        "name": "fixture"
    }))).unwrap();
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
    let invalid = json!({"kind":"amplefile.automation","version":6,"id":"automation-nochanges","createdBy":"human",
        "createdAt":"2025-01-01T00:00:00.000Z","title":"Reminder",
        "trigger":{"kind":"interval","intervalMinutes":10},
        "steps":[{"kind":"agent","id":"notify","message":"Show {{trigger.changedFiles}}"}]});
    let error = svc
        .enable(Uuid::new_v4(), "cli", invalid, "unused")
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Automation step \"notify\" uses {{trigger.changedFiles}}, but the trigger is not a folder-change trigger."
    );
    assert!(svc.list().unwrap().is_empty());
    let id = "automation-12345678";
    let decl = json!({
        "kind": "amplefile.automation",
        "version": 6,
        "id": id,
        "createdBy": "human",
        "createdAt": "2025-01-01T00:00:00.000Z",
        "title": "Prepare meeting note",
        "trigger": {
            "kind": "manual"
        },
        "steps": [
            {
                "kind": "chat",
                "id": "write",
                "connectedFolder": a.id,
                "message": "make a meeting note",
                "model": {
                    "provider": "codex",
                    "id": "fast"
                }
            },
            {
                "kind": "agent",
                "id": "fixture-edit",
                "message": format!("Fixture edit after capture: {}",one.join("meeting.txt").display())
            },
            {
                "kind": "files",
                "id": "deliver",
                "fromConnectedFolder": a.id,
                "from": {
                    "kind": "step-created-files",
                    "step": "write",
                    "extensions": [".txt"],
                    "maxFiles": 5,
                    "maxTotalBytes": 1024
                },
                "toConnectedFolder": b.id,
                "to": "Inbox"
            },
            {
                "kind": "agent",
                "id": "notify",
                "message": "Delivered {{steps.write.createdFiles}}"
            }
        ]
    });
    fs::create_dir(two.join("Inbox")).unwrap();
    fs::write(one.join("preflight.txt"), "must stay in the source").unwrap();
    let check_id = "automation-model-pin";
    let mut check_pins = decl.clone();
    check_pins["id"] = check_id.into();
    check_pins["steps"] = json!([
        {"kind":"files","id":"copy","fromConnectedFolder":a.id,"from":{"kind":"paths","paths":["preflight.txt"]},"toConnectedFolder":b.id,"to":"Inbox"},
        {"kind":"agent","id":"notify","message":"Notify","model":{"provider":"codex","id":"fast"}}
    ]);
    let pinned = amplefile_engine::Automations::declaration(check_pins.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        check_pins,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let account = state.join("native-engine-v1/codex-discovery-account.json");
    fs::write(&account, r#"{"account":null,"requiresOpenaiAuth":true}"#).unwrap();
    e.model_catalog(true);
    let err = svc.run(Uuid::new_v4(), "cli", check_id).unwrap_err();
    assert!(
        err.to_string()
            .starts_with("Choose a Model. Step \"notify\": ")
    );
    assert_eq!(
        svc.details(check_id).unwrap()["modelProblem"],
        err.to_string()
    );
    assert!(
        svc.receipts(Some(check_id))
            .unwrap()
            .iter()
            .all(|r| r["scope"] == "automation")
    );
    assert!(!two.join("Inbox/preflight.txt").exists());
    fs::remove_file(&account).unwrap();
    fs::remove_file(one.join("preflight.txt")).unwrap();
    e.model_catalog(true);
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
    assert_eq!(
        fs::read(one.join("meeting.txt")).unwrap(),
        b"edited after the source turn"
    );
    assert_eq!(svc.run(receipt, "cli", id).unwrap()["runId"], rid);
    let hops = svc
        .receipts(Some(id))
        .unwrap()
        .into_iter()
        .filter(|r| r["scope"] == "hop" && r["outcome"] == "succeeded")
        .collect::<Vec<_>>();
    assert_eq!(hops.len(), 4);
    for hop in hops
        .iter()
        .filter(|hop| matches!(hop["hopKind"].as_str(), Some("chat" | "agent")))
    {
        let request = e.request(hop["taskId"].as_str().unwrap()).unwrap();
        assert_eq!(request["record"]["kind"], "automation");
        assert_eq!(request["record"]["surface"], "system");
        assert_eq!(
            request["record"]["owner"]["conversationId"],
            hop["conversationId"]
        );
    }
    let chat = hops[0]["conversationId"].as_str().unwrap();
    let checkpoints = amplefile_core::list_checkpoints(&state, &one).unwrap();
    let pair = hops[0]["checkpointIds"].as_array().unwrap();
    assert_eq!(pair.len(), 2);
    assert_eq!(checkpoints.len(), 2);
    for (id, reason) in pair.iter().zip(["pre_turn", "post_turn"]) {
        assert!(
            checkpoints
                .iter()
                .any(|cp| id == &cp.checkpoint_id && cp.reason == reason)
        );
    }
    let messages = amplefile_core::read_chat(&one, chat).unwrap();
    assert_eq!(
        messages.iter().find(|m| m.role == "user").unwrap().content,
        "make a meeting note"
    );
    let gap_id = "automation-capturegap";
    let mut gap = decl.clone();
    gap["id"] = gap_id.into();
    std::os::unix::fs::symlink("meeting.txt", one.join("unrecorded.txt")).unwrap();
    let pinned = amplefile_engine::Automations::declaration(gap.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        gap,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let run = svc.run(Uuid::new_v4(), "cli", gap_id).unwrap();
    let failure = settled(&svc, run["runId"].as_str().unwrap());
    assert_eq!(failure["outcome"], "failed");
    assert!(failure["detail"].as_str().unwrap().contains(
        "pre-turn checkpoint skipped 1 file(s) matching this handoff (first: unrecorded.txt)"
    ));
    assert_eq!(fs::read_dir(two.join("Inbox")).unwrap().count(), 1);
    fs::remove_file(one.join("unrecorded.txt")).unwrap();
    let partial_id = "automation-partial01";
    let mut partial = decl.clone();
    partial["id"] = partial_id.into();
    partial["steps"] = json!([
        {
            "kind": "chat",
            "id": "write",
            "connectedFolder": a.id,
            "message": "finish on signal partial"
        }
    ]);
    let pinned = amplefile_engine::Automations::declaration(partial.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        partial,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let active = svc.run(Uuid::new_v4(), "cli", partial_id).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let turn =
        loop {
            if let Some(turn) = e.list(None).unwrap().into_iter().find(|turn| {
                turn.request.prompt == "finish on signal partial" && turn.reply == "Hel"
            }) {
                break turn;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(15));
        };
    let summary = "Saved the draft. The reference file was unavailable.";
    e.report(
        Uuid::new_v4(),
        Some(&a.id),
        turn.request.id,
        json!({
            "outcome":"partial","summary":summary
        }),
    )
    .unwrap();
    let signal = one.join("finish-turn");
    fs::write(&signal, "settle this turn").unwrap();
    let run = settled(&svc, active["runId"].as_str().unwrap());
    assert_eq!(run["outcome"], "succeeded");
    assert_eq!(run["partial"], true);
    let history = svc.settings_history(partial_id).unwrap();
    assert_eq!(history["runs"][0]["hops"][0]["detail"], summary);
    assert_eq!(history["runs"][0]["partial"], true);
    fs::remove_file(&signal).unwrap();
    let waiting_id = "automation-waiting01";
    let mut waiting = decl.clone();
    waiting["id"] = waiting_id.into();
    waiting["steps"][0]["message"] = "wait".into();
    let pinned = amplefile_engine::Automations::declaration(waiting.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        waiting,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let run = svc.run(Uuid::new_v4(), "cli", waiting_id).unwrap();
    let start = Instant::now();
    let asking = loop {
        if let Some(turn) = e
            .list(None)
            .unwrap()
            .into_iter()
            .find(|turn| turn.request.prompt == "wait" && turn.status == TurnStatus::Running)
        {
            break turn;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(15));
    };
    e.ask(
        Uuid::new_v4(),
        Some(&a.id),
        asking.request.id,
        "Which file format?",
        &[],
        "person",
    )
    .unwrap();
    let failed = settled(&svc, run["runId"].as_str().unwrap());
    assert_eq!(failed["outcome"], "failed");
    assert_eq!(
        failed["detail"],
        "The Worker request needs an answer in its Chat. This Automation ended here. Answering does not replay later steps."
    );
    assert_eq!(
        e.request(asking.request_id.as_deref().unwrap()).unwrap()["record"]["state"],
        "waiting"
    );
    let receipts = svc.receipts(Some(waiting_id)).unwrap();
    for step in ["deliver", "notify"] {
        let entries = receipts
            .iter()
            .filter(|r| r["scope"] == "hop" && r["hopId"] == step)
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["outcome"], "skipped");
        assert_eq!(entries[0]["failedHopId"], "write");
        assert_eq!(
            entries[0]["detail"],
            "Hop \"write\" failed, so this hop did not run."
        );
    }
    let mut wait = decl.clone();
    wait["steps"][0]["message"] = "wait".into();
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
    let repeating = Uuid::new_v4();
    let skipped = svc.run(repeating, "cli", id).unwrap();
    assert_eq!(skipped["outcome"], "skipped");
    assert_eq!(
        skipped["detail"],
        "Another run of this automation is already pending or active."
    );
    assert_ne!(skipped["runId"], held);
    assert_eq!(svc.run(repeating, "cli", id).unwrap(), skipped);
    assert_eq!(svc.run_status(held).unwrap()["outcome"], "accepted");
    let initial = svc.show(id).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        initial["declaration"].clone(),
        initial["digest"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(svc.run_status(held).unwrap()["outcome"], "accepted");
    let mut replacement = initial["declaration"].clone();
    replacement["title"] = "Replacement grant".into();
    let updated = amplefile_engine::Automations::declaration(replacement.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        replacement,
        updated["digest"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(svc.run_status(held).unwrap()["outcome"], "stopped");
    assert!(!svc.has_unsettled_work(&a.id));
    let another = svc.run(Uuid::new_v4(), "cli", id).unwrap();
    let held = another["runId"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let active_task = loop {
        if let Some(turn) = e.list(None).unwrap().into_iter().find(|turn| {
            turn.status == TurnStatus::Running
                && turn.request.prompt == "wait"
                && turn.reply == "Hel"
        }) {
            break turn.request.id;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(15));
    };
    svc.stop(Uuid::new_v4(), "cli", held).unwrap();
    let stopped = settled(&svc, held);
    assert_eq!(stopped["outcome"], "stopped");
    assert_eq!(stopped["stoppedHopTaskIds"], json!([active_task]));
    let receipts = svc.receipts(Some(id)).unwrap();
    for step in ["deliver", "notify"] {
        let entries = receipts
            .iter()
            .filter(|r| r["runId"] == held && r["scope"] == "hop" && r["hopId"] == step)
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["outcome"], "skipped");
        assert_eq!(entries[0]["detail"], "The run was stopped before this hop.");
    }
    svc.disable(Uuid::new_v4(), "cli", id).unwrap();
    assert_eq!(
        svc.run(Uuid::new_v4(), "cli", id).unwrap_err().to_string(),
        "This automation is off; enable it again to run it."
    );
    let deleted = Uuid::new_v4();
    let d = svc.delete(deleted, "cli", id).unwrap();
    assert_eq!(d["deleted"], true);
    assert_eq!(svc.delete(deleted, "cli", id).unwrap(), d);
    assert!(svc.show(id).is_err());
    let restored = Uuid::new_v4();
    let r = svc.restore_deleted(restored, "cli", deleted).unwrap();
    assert_eq!(r["health"], "disabled");
    assert_eq!(svc.restore_deleted(restored, "cli", deleted).unwrap(), r);
    assert_eq!(svc.show(id).unwrap()["grants"], json!([]));
    assert!(svc.run(Uuid::new_v4(), "cli", id).is_err());
    assert!(svc.restore_deleted(Uuid::new_v4(), "cli", deleted).is_err());
    let mut watch = decl.clone();
    watch["id"] = "automation-watch123".into();
    watch["trigger"] = json!({
        "kind": "files-changed",
        "connectedFolder": a.id,
        "watch": {
            "kind": "tree",
            "path": "",
            "recursive": false,
            "extensions": [".md"]
        },
        "debounceSeconds": 1,
        "cooldownMinutes": 0
    });
    watch["trigger"]["ifMissed"] = "run".into();
    watch["steps"] =
        json!([{"kind":"agent","id":"notify","message":"Files: {{trigger.changedFiles}}."}]);
    let wd = amplefile_engine::Automations::declaration(watch.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        watch.clone(),
        wd["digest"].as_str().unwrap(),
    )
    .unwrap();
    assert!(svc.has_active_triggers());
    svc.tick().unwrap();
    let snapshot = state.join("automations/folder-snapshots/automation-watch123.json");
    let original = fs::read(&snapshot).unwrap();
    let captured: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(captured["kind"], "amplefile.automation-folder-snapshot");
    let unchanged = fs::metadata(&snapshot).unwrap().modified().unwrap();
    svc.tick().unwrap();
    assert_eq!(
        fs::metadata(&snapshot).unwrap().modified().unwrap(),
        unchanged
    );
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
    assert!(svc.file_watch_status("automation-watch123").is_none());
    let watch_id = "automation-watch-state";
    let mut watched_subfolder = wd["declaration"].clone();
    watched_subfolder["id"] = json!(watch_id);
    watched_subfolder["trigger"]["watch"]["path"] = json!("Watched");
    fs::create_dir(one.join("Watched")).unwrap();
    let declaration =
        amplefile_engine::Automations::declaration(watched_subfolder.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        watched_subfolder,
        declaration["digest"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(
        svc.file_watch_status(watch_id).unwrap()["state"],
        "watching"
    );
    fs::rename(one.join("Watched"), one.join("Moved")).unwrap();
    assert!(svc.tick().is_err());
    let failed = svc.file_watch_status(watch_id).unwrap();
    assert_eq!(failed["state"], "error");
    assert!(failed["detail"].is_string());
    fs::rename(one.join("Moved"), one.join("Watched")).unwrap();
    svc.tick().unwrap();
    assert_eq!(
        svc.file_watch_status(watch_id).unwrap()["state"],
        "watching"
    );
    svc.disable(Uuid::new_v4(), "cli", watch_id).unwrap();
    assert!(!svc.has_active_triggers());
    // The enabled setting may be restored from the released store. A snapshot taken
    // before turn-off contains an ordinary metadata map from the same selector.
    fs::write(one.join("while-away.md"), "catch up").unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        watch.clone(),
        wd["digest"].as_str().unwrap(),
    )
    .unwrap();
    svc.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    svc.tick().unwrap();
    let catch_up = svc
        .receipts(Some("automation-watch123"))
        .unwrap()
        .into_iter()
        .find(|r| {
            r["scope"] == "run" && r["outcome"] == "accepted" && !r["cause"]["catchUp"].is_null()
        })
        .unwrap();
    assert_eq!(catch_up["cause"]["changedPaths"], json!(["while-away.md"]));
    assert_eq!(catch_up["cause"]["catchUp"]["reason"], "off");
    assert_eq!(
        settled(&svc, catch_up["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    let displayed = svc.settings_history("automation-watch123").unwrap();
    assert_eq!(
        displayed["lastCatchUp"]["count"],
        catch_up["cause"]["catchUp"]["count"]
    );
    assert_eq!(displayed["lastCatchUp"]["at"], catch_up["at"]);
    // Simulate a crash before the post-run observer could save and clear the marker.
    assert!(snapshot.with_extension("running").exists());
    svc.disable(Uuid::new_v4(), "cli", "automation-watch123")
        .unwrap();
    fs::write(
        one.join("interrupted-output.md"),
        "placed by the interrupted run",
    )
    .unwrap();
    svc.enable(Uuid::new_v4(), "cli", watch, wd["digest"].as_str().unwrap())
        .unwrap();
    svc.tick().unwrap();
    assert!(!snapshot.with_extension("running").exists());
    let saved: Value = serde_json::from_slice(&fs::read(&snapshot).unwrap()).unwrap();
    assert!(saved["owed"].is_null());
    assert!(saved["snapshot"]["entries"]["interrupted-output.md"].is_string());
    svc.disable(Uuid::new_v4(), "cli", "automation-watch123")
        .unwrap();
    assert!(snapshot.is_file());
    svc.delete(Uuid::new_v4(), "cli", "automation-watch123")
        .unwrap();
    assert!(!snapshot.exists());
    assert!(!snapshot.with_extension("running").exists());
    println!(
        "PASS released folder-snapshot format, catch-up after turn-off, idle ticks without a disk write, and suppression of interrupted run output."
    );
    let mut pw = wd["declaration"].clone();
    pw["id"] = "automation-lineage01".into();
    let sum = amplefile_engine::Automations::declaration(pw.clone()).unwrap();
    svc.enable(Uuid::new_v4(), "cli", pw, sum["digest"].as_str().unwrap())
        .unwrap();
    svc.tick().unwrap();
    let mut writes = decl.clone();
    writes["id"] = "automation-recorded01".into();
    writes["steps"] = json!([
        {
            "kind": "chat",
            "id": "write",
            "connectedFolder": a.id,
            "message": "write two files and report one"
        }
    ]);
    let sum = amplefile_engine::Automations::declaration(writes.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        writes,
        sum["digest"].as_str().unwrap(),
    )
    .unwrap();
    let run_files = svc
        .run(Uuid::new_v4(), "cli", "automation-recorded01")
        .unwrap();
    assert_eq!(
        settled(&svc, run_files["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    fs::rename(one.join("generated.md"), one.join("renamed-output.md")).unwrap();
    svc.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    svc.tick().unwrap();
    let follow = svc
        .receipts(Some("automation-lineage01"))
        .unwrap()
        .into_iter()
        .find(|r| r["scope"] == "run" && r["outcome"] == "accepted")
        .unwrap();
    assert_eq!(follow["cause"]["changedPaths"], json!(["outside.md"]));
    assert_eq!(follow["cause"]["followUp"]["count"], 1);
    assert_eq!(
        settled(&svc, follow["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    svc.disable(Uuid::new_v4(), "cli", "automation-lineage01")
        .unwrap();
    println!(
        "PASS a renamed file produced by the harness does not retrigger the watch; unreported files produce one follow-up."
    );
    let watched_name = one.join("vacated.md");
    let safe_save = one.join("safe-save.md");
    fs::write(&watched_name, b"move this out of the watch").unwrap();
    fs::write(&safe_save, b"ordinary document").unwrap();
    fs::create_dir(one.join("Archive")).unwrap();
    let mut vacated_watch = wd["declaration"].clone();
    vacated_watch["id"] = "automation-vacated01".into();
    let pinned = amplefile_engine::Automations::declaration(vacated_watch.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        vacated_watch,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let mut mover = decl.clone();
    mover["id"] = "automation-mover001".into();
    mover["steps"] = json!([{"kind":"chat","id":"work","connectedFolder":a.id,"message":"finish on signal vacate"}]);
    let pinned = amplefile_engine::Automations::declaration(mover.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        mover,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let active = svc
        .run(Uuid::new_v4(), "cli", "automation-mover001")
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let task =
        loop {
            if let Some(turn) = e.list(None).unwrap().into_iter().find(|turn| {
                turn.request.prompt == "finish on signal vacate" && turn.reply == "Hel"
            }) {
                break turn.request.id;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(15));
        };
    let moved =
        amplefile_core::move_entry(&state, &a, Path::new("vacated.md"), Path::new("Archive"))
            .unwrap();
    svc.note_moved_files(&a.id, Some(task), &[one.join(moved.path)]);
    fs::write(&watched_name, b"unattributed arrival").unwrap();
    fs::write(one.join("safe-save.tmp"), b"new bytes in the same document").unwrap();
    fs::rename(one.join("safe-save.tmp"), &safe_save).unwrap();
    fs::write(&signal, b"done").unwrap();
    assert_eq!(
        settled(&svc, active["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    fs::remove_file(&signal).unwrap();
    svc.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    svc.tick().unwrap();
    let follow = svc
        .receipts(Some("automation-vacated01"))
        .unwrap()
        .into_iter()
        .find(|receipt| receipt["scope"] == "run" && receipt["outcome"] == "accepted")
        .unwrap();
    assert_eq!(follow["cause"]["changedPaths"], json!(["vacated.md"]));
    assert_eq!(follow["cause"]["followUp"]["count"], 1);
    assert_eq!(
        settled(&svc, follow["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    assert_eq!(
        fs::read(one.join("Archive/vacated.md")).unwrap(),
        b"move this out of the watch"
    );
    assert_eq!(fs::read(&watched_name).unwrap(), b"unattributed arrival");
    svc.disable(Uuid::new_v4(), "cli", "automation-vacated01")
        .unwrap();
    let mut once = decl.clone();
    once["id"] = "automation-onetime1".into();
    once["steps"] = json!([{"id":"notify","kind":"agent","message":"One time"}]);
    for days in [-1, 11 * 366] {
        let at = chrono::Utc::now() + chrono::Duration::days(days);
        once["trigger"] = json!({"kind":"at","at":at.to_rfc3339(),"ifMissed":"run"});
        let sum = amplefile_engine::Automations::declaration(once.clone()).unwrap();
        assert_eq!(
            svc.enable(
                Uuid::new_v4(),
                "cli",
                once.clone(),
                sum["digest"].as_str().unwrap()
            )
            .unwrap_err()
            .to_string(),
            "Automation one-time trigger must be in the future, and at most ten years ahead, when it is enabled."
        );
    }
    let scheduled = chrono::Utc::now() + chrono::Duration::seconds(2);
    once["trigger"] = json!({"kind":"at","at":scheduled.to_rfc3339(),"ifMissed":"run"});
    let sum = amplefile_engine::Automations::declaration(once.clone()).unwrap();
    svc.enable(Uuid::new_v4(), "cli", once, sum["digest"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        svc.next_scheduled_run("automation-onetime1").as_deref(),
        Some(
            scheduled
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                .as_str()
        )
    );
    while chrono::Utc::now() < scheduled {
        std::thread::sleep(Duration::from_millis(15));
    }
    svc.tick().unwrap();
    let claim = svc.show("automation-onetime1").unwrap()["atOccurrence"]["runId"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(settled(&svc, &claim)["outcome"], "succeeded");
    assert_eq!(
        svc.run(Uuid::new_v4(), "cli", "automation-onetime1")
            .unwrap_err()
            .to_string(),
        "This one-time automation is completed; its scheduled occurrence has already been consumed."
    );
    assert!(svc.next_scheduled_run("automation-onetime1").is_none());
    let summaries = svc.settings_summaries().unwrap();
    let finished = summaries
        .iter()
        .find(|row| row["automationId"] == "automation-onetime1")
        .unwrap();
    assert_eq!(finished["health"], "completed");
    assert_eq!(finished["lastRun"]["outcome"], "succeeded");
    assert!(finished["lastRun"]["startedAt"].is_string());
    assert!(finished["nextScheduledAt"].is_null());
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
    // Rewind to a crash just after the scheduled run's accepted receipt was
    // written, before the schedule claim and before the first hop.
    let journal_before_claim = fs::read_to_string(&journal)
        .unwrap()
        .lines()
        .filter(|line| {
            let row: Value = serde_json::from_str(line).unwrap();
            row["runId"] != claim || (row["scope"] == "run" && row["outcome"] == "accepted")
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&journal, format!("{journal_before_claim}\n")).unwrap();
    let mut resume = run;
    resume["runId"] = "run-interrupted".into();
    resume["outcome"] = "accepted".into();
    writeln!(
        fs::OpenOptions::new().append(true).open(journal).unwrap(),
        "{resume}"
    )
    .unwrap();
    let storage = state.join("automations/automations.json");
    let mut before_claim: Value = serde_json::from_slice(&fs::read(&storage).unwrap()).unwrap();
    let item = before_claim["automations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["declaration"]["id"] == "automation-onetime1")
        .unwrap();
    item["health"] = "enabled".into();
    item.as_object_mut().unwrap().remove("atOccurrence");
    fs::write(&storage, serde_json::to_vec(&before_claim).unwrap()).unwrap();
    let e = Engine::open_with_programs(&state, paths).unwrap();
    let s = amplefile_engine::Automations::open(&state, e.clone()).unwrap();
    assert_eq!(
        s.run_status("run-interrupted").unwrap()["outcome"],
        "interrupted"
    );
    assert_eq!(s.run_status(&claim).unwrap()["outcome"], "interrupted");
    let recovered = s.show("automation-onetime1").unwrap();
    assert_eq!(recovered["health"], "completed");
    assert_eq!(recovered["atOccurrence"]["runId"], claim);
    assert!(recovered["atOccurrence"]["finishedAt"].is_string());
    s.tick().unwrap();
    let recovered_receipts = s.receipts(Some("automation-onetime1")).unwrap();
    assert_eq!(
        recovered_receipts
            .iter()
            .filter(|r| r["scope"] == "run" && r["outcome"] == "accepted")
            .count(),
        1
    );
    assert!(recovered_receipts.iter().all(|r| r["scope"] != "hop"));
    let removal = "automation-removal01";
    let mut uses_b = decl;
    uses_b["id"] = removal.into();
    uses_b["steps"][0]["message"] = "wait".into();
    let sum = amplefile_engine::Automations::declaration(uses_b.clone()).unwrap();
    s.enable(
        Uuid::new_v4(),
        "cli",
        uses_b,
        sum["digest"].as_str().unwrap(),
    )
    .unwrap();
    let running = s.run(Uuid::new_v4(), "cli", removal).unwrap();
    let run_id = running["runId"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let waiting = e.list(None).unwrap().into_iter().any(|turn| {
            turn.status == TurnStatus::Running
                && turn.request.prompt == "wait"
                && turn.reply == "Hel"
        });
        if waiting {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(!e.has_unsettled_work(&b.id));
    s.with_folder_removal(&b.id, || amplefile_core::unregister_folder(&state, &b))
        .unwrap();
    assert_eq!(s.run_status(run_id).unwrap()["outcome"], "stopped");
    let suspended = s.show(removal).unwrap();
    assert_eq!(suspended["health"], "suspended");
    assert_eq!(
        s.run(Uuid::new_v4(), "cli", removal)
            .unwrap_err()
            .to_string(),
        "This automation is suspended because a referenced Connected Folder was removed; enable it again to resume."
    );
    assert_eq!(
        suspended["suspension"]["missingConnectedFolderIds"],
        json!([b.id])
    );
    assert!(
        amplefile_core::Registry::load(&state)
            .unwrap()
            .select(&b.id)
            .is_err()
    );
    assert!(two.join("Inbox/meeting.txt").is_file());
    let returned = amplefile_core::Registry::connect(&state, &two).unwrap();
    assert_eq!(returned.id, b.id);
    s.note_folder_registered(&returned.id).unwrap();
    s.note_folder_registered(&returned.id).unwrap();
    let projection = s.show(removal).unwrap();
    assert_eq!(projection["health"], "suspended");
    assert_eq!(
        projection["suspension"]["reRegisteredConnectedFolderIds"],
        json!([b.id])
    );
    assert_eq!(
        s.receipts(Some(removal))
            .unwrap()
            .iter()
            .filter(|row| row["outcome"] == "re-registered")
            .count(),
        1
    );
    assert!(s.run(Uuid::new_v4(), "cli", removal).is_err());
    s.shutdown();
    e.shutdown();
    println!(
        "PASS digest-pinned Automation, ordered Worker/file/Agent steps, additive History-pinned handoff, dedup, stop and interrupted restart."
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

fn product_tools() {
    use amplefile_core::{
        ChatMessage, Registry, append_chat_message_pinned, refresh_smart_search,
        set_smart_search_enabled,
    };
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let root = temp.path().join("docs");
    let child = root.join("nested");
    let other = temp.path().join("other");
    fs::create_dir_all(&child).unwrap();
    fs::create_dir(&other).unwrap();
    let reg = |p: &Path| Registry::connect(&state, p).unwrap();
    let own = reg(&root);
    let nested = reg(&child);
    let unrelated = reg(&other);
    let (older, newer) = if own.id < nested.id {
        (&own, &nested)
    } else {
        (&nested, &own)
    };
    for folder in [older, newer] {
        fs::write(
            folder.root.join("recall-order.txt"),
            "chartreuse ranks here",
        )
        .unwrap();
    }
    fs::File::open(older.root.join("recall-order.txt"))
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    for f in [&own, &nested, &unrelated] {
        fs::write(
            f.root.join("indigo.txt"),
            format!("indigo-{} product fixture", f.name),
        )
        .unwrap();
        append_chat_message_pinned(
            &f.root,
            &f.id,
            "private-chat",
            &ChatMessage::turn(
                "msg".into(),
                "user",
                format!("indigo-{}-private-chat", f.name),
                1000,
            ),
        )
        .unwrap();
        set_smart_search_enabled(&state, f, true).unwrap();
        refresh_smart_search(&state, f).unwrap();
    }
    let e = Engine::open_with_programs(
        &state,
        Harness::ALL
            .into_iter()
            .map(|h| (h, env::current_exe().unwrap()))
            .collect(),
    )
    .unwrap();
    let parent = e
        .start_worker(request(&root, Harness::Codex, "wait"), &own.id)
        .unwrap();
    let outsider = e
        .start_worker(request(&other, Harness::Codex, "wait"), &unrelated.id)
        .unwrap();
    wait(&e, parent.request.id, |r| r.reply == "Hel");
    let call = |task: Uuid, id: Uuid, name: &str, args: Value| {
        e.harness_tool(task, id, name.into(), args)
            .map(|v| v["structuredContent"].clone())
    };
    let act =
        |name: &str, args: Value| call(parent.request.id, Uuid::new_v4(), name, args).unwrap();
    let unknown_field = call(
        parent.request.id,
        Uuid::new_v4(),
        "find_roots",
        json!({"maxResults": 1}),
    )
    .unwrap_err();
    assert_eq!(
        unknown_field.to_string(),
        "The tool arguments do not match its schema."
    );
    let tree = act(
        "recall",
        json!({"query":"indigo","scope":"tree","exact":true}),
    );
    let detail = tree.to_string();
    assert!(
        detail.contains("nested/indigo.txt")
            && !detail.contains("nested-private-chat")
            && !detail.contains("indigo-other")
            && !detail.contains(&unrelated.id),
        "{tree}"
    );
    let ranked = act(
        "recall",
        json!({"query":"chartreuse","scope":"tree","kinds":["files"]}),
    );
    let groups = ranked["folders"].as_array().unwrap();
    assert_eq!(groups.len(), 2, "{ranked}");
    assert_eq!(groups[0]["connectedFolder"], newer.id, "{ranked}");
    assert_eq!(groups[1]["connectedFolder"], older.id, "{ranked}");
    assert!(
        call(
            parent.request.id,
            Uuid::new_v4(),
            "recall",
            json!({"query":"indigo","scope":"everywhere"})
        )
        .is_err()
    );
    let list = act(
        "checklist",
        json!({"items":[{"text":"Check the picture","status":"doing"}]}),
    );
    assert!(list.to_string().contains("Check the picture"));
    let checklist = |items| {
        e.harness_tool(
            parent.request.id,
            Uuid::new_v4(),
            "checklist".into(),
            json!({"items":items}),
        )
    };
    let result = checklist(json!([
        {"text":"Checked","status":"done"},{"text":"Preparing","status":"doing"},{"text":"Finish","status":"todo"}
    ])).unwrap();
    assert_eq!(
        result["content"][0]["text"],
        "Checklist saved (1 of 3 done):\n[x] Checked\n[~] Preparing\n[ ] Finish"
    );
    assert!(checklist(json!(vec![json!({"text":"A","status":"todo"}); 201])).is_err());
    assert_eq!(
        checklist(json!([])).unwrap()["content"][0]["text"],
        "Checklist cleared."
    );
    let direct = json!({
        "prompt": "generate-fixture-picture",
        "path": "Pictures/orchid.png",
        "shape": "wide",
        "model": {
            "provider": "codex",
            "id": "codex"
        }
    });
    let refusal = call(
        parent.request.id,
        Uuid::new_v4(),
        "generate_image",
        direct.clone(),
    )
    .unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "This Chat runs on Codex: make the picture with your own image tool. It shows in the Chat under the step that made it."
    );
    assert!(
        e.direct_children(parent.request.id, Some(&own.id)).unwrap()["children"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let mut request_image = request(&root, Harness::Pi, "");
    let picture_call = {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"amplefile-harness-call\0");
        hash.update(request_image.id.as_bytes());
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&hash.finalize()[..16]);
        let template = uuid::Builder::from_random_bytes(bytes)
            .into_uuid()
            .to_string();
        format!("{}000001", &template[..template.len() - 6])
            .parse::<Uuid>()
            .unwrap()
    };
    request_image.prompt = format!("picture step fixture {picture_call} wait to steer");
    request_image.chat_id = "picture-owner".into();
    let image_turn = e.start_worker(request_image, &own.id).unwrap();
    let picture_task = image_turn.request.id;
    wait(&e, picture_task, |r| {
        r.can_steer && r.tools.iter().any(|step| step.name == "generate_image")
    });
    let image = |args| call(picture_task, Uuid::new_v4(), "generate_image", args);
    #[cfg(target_os = "linux")]
    let (original, meta) = {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        fs::create_dir(root.join("Pictures")).unwrap();
        let file = root.join("Pictures/orchid.png");
        fs::write(&file, b"original").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        let original = fs::File::open(&file).unwrap();
        rustix::fs::fsetxattr(
            &original,
            "user.fixture",
            b"keep",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        let meta = original.metadata().unwrap();
        assert_eq!(meta.nlink(), 1);
        (original, meta)
    };
    let path_checked = root.join("Picture refs");
    fs::create_dir(&path_checked).unwrap();
    image::RgbImage::new(1, 1)
        .save(path_checked.join("reference.png"))
        .unwrap();
    let alias = temp.path().join("reference alias");
    std::os::unix::fs::symlink(&path_checked, &alias).unwrap();
    let mut refs = direct.clone();
    refs["references"] = json!([alias.join("reference.png")]);
    let result = e
        .harness_tool(picture_task, picture_call, "generate_image".into(), refs)
        .unwrap();
    assert_eq!(
        result["content"][0]["text"],
        "Made the image (2×3) with Codex (codex). It shows in the Chat. Saved it to Pictures/orchid.png in this folder."
    );
    let produced = result["structuredContent"].clone();
    assert_eq!(produced["width"], 2, "{produced}");
    assert_eq!(produced["height"], 3);
    let image_id = produced["imageId"].as_str().unwrap();
    let record = e.get(picture_task).unwrap();
    let steps = record
        .tools
        .iter()
        .filter(|step| step.name == "generate_image")
        .collect::<Vec<_>>();
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert_eq!(steps[0].image.as_ref().unwrap().id, image_id);
    let pic = amplefile_engine::read_generated_image(&state, image_id).unwrap();
    assert_eq!(fs::read(root.join("Pictures/orchid.png")).unwrap(), pic.1);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let actual = fs::File::open(root.join("Pictures/orchid.png")).unwrap();
        let info = actual.metadata().unwrap();
        assert_eq!(
            (info.uid(), info.gid(), info.mode()),
            (meta.uid(), meta.gid(), meta.mode())
        );
        assert_eq!(original.metadata().unwrap().nlink(), 0);
        let mut xattr = [0; 16];
        let n = rustix::fs::fgetxattr(&actual, "user.fixture", &mut xattr[..]).unwrap();
        assert_eq!(&xattr[..n], b"keep");
        assert!(!root.join("Pictures/orchid copy.png").exists());
        assert!(
            amplefile_core::list_checkpoints(&state, &root)
                .unwrap()
                .iter()
                .all(|row| !row
                    .label
                    .as_deref()
                    .unwrap_or_default()
                    .contains("Before adding"))
        );
        fs::write(root.join("Pictures/orchid.jpg"), b"existing jpeg name").unwrap();
        let mut returned_jpeg = direct.clone();
        returned_jpeg["prompt"] = "generate-fixture-picture fixture-jpeg".into();
        assert_eq!(
            image(returned_jpeg).unwrap_err().to_string(),
            "Pictures/orchid.jpg already exists. Choose a new image file name."
        );
        assert_eq!(
            fs::read(root.join("Pictures/orchid.jpg")).unwrap(),
            b"existing jpeg name"
        );
        fs::hard_link(
            root.join("Pictures/orchid.png"),
            root.join("Pictures/link.png"),
        )
        .unwrap();
        assert_eq!(
            image(direct.clone()).unwrap_err().to_string(),
            "Choose an ordinary image file with a single link."
        );
    }
    assert!(
        e.child_chats(std::slice::from_ref(&own.id))
            .unwrap()
            .iter()
            .any(|child| child.parent == image_turn.request.chat_id
                && child.title == "Picture"
                && child.status == "Done")
    );
    assert!(image(json!({"prompt":"outside","path":"../outside.png"})).is_err());
    assert_eq!(
        image(json!({"prompt":"outside","path":".git/x.png"}))
            .unwrap_err()
            .to_string(),
        "Choose an image path outside hidden Git folders."
    );
    let named = image(json!({
        "prompt": "A calm teal banner, no text",
        "shape": "wide",
        "model": {
            "provider": "codex",
            "id": "codex"
        }
    })).unwrap();
    assert_eq!(named["name"], "A calm teal banner.png");
    let fixture_picture = |prompt| {
        json!({
            "prompt":prompt, "shape":"wide", "model":{"provider":"codex","id":"codex"}
        })
    };
    assert_eq!(
        image(fixture_picture("fixture returns no picture"))
            .unwrap_err()
            .to_string(),
        "Codex finished without making a picture. Try again, or describe the picture differently."
    );
    assert_eq!(
        image(fixture_picture("generate-fixture-picture-error"))
            .unwrap_err()
            .to_string(),
        "Codex could not make the picture. Synthetic image service failure."
    );
    let missing = image(json!({"prompt":"none","references":["missing.png"]})).unwrap_err();
    assert_eq!(missing.to_string(), "There is no picture at missing.png.");
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut agent = request(&root, Harness::Pi, "wait to steer");
        agent.chat_id = "agent-picture-fixture".into();
        let agent = e.start_agent(agent, "popover", None).unwrap();
        wait(&e, agent.request.id, |r| r.can_steer);
        let agent_picture = |extra: Value| {
            let mut args = direct.clone();
            args.as_object_mut().unwrap().remove("path");
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            e.harness_tool(agent.request.id, Uuid::new_v4(), "generate_image".into(), args)
        };
        let chat_images = fs::read_dir(state.join("generated-images")).unwrap().count();
        let temporary = agent_picture(json!({"path":"Unneeded/banner.png","temporary":true})).unwrap();
        assert!(temporary["structuredContent"].get("imageId").is_none());
        assert!(temporary["structuredContent"].get("path").is_none());
        assert!(!temporary["content"][0]["text"].as_str().unwrap().contains("It shows in the Chat."));
        let file = Path::new(temporary["structuredContent"]["file"].as_str().unwrap());
        assert!(file.starts_with(std::env::temp_dir().join("amplefile-images")));
        assert_eq!(fs::read(file).unwrap(), pic.1);
        fs::remove_file(file).unwrap();
        fs::remove_dir(file.parent().unwrap()).unwrap();
        let management = state.join("management");
        assert!(!management.join("Unneeded").exists());
        let relative = "Agent Pictures/banner.png";
        let placed = agent_picture(json!({"path":relative})).unwrap();
        assert_eq!(placed["structuredContent"]["path"], relative);
        assert_eq!(placed["structuredContent"]["file"], json!(management.join(relative)));
        assert_eq!(fs::read(management.join(relative)).unwrap(), pic.1);
        fs::set_permissions(management.join(relative), fs::Permissions::from_mode(0o640)).unwrap();
        fs::write(management.join(relative), b"older image bytes").unwrap();
        agent_picture(json!({"path":relative})).unwrap();
        assert_eq!(fs::read(management.join(relative)).unwrap(), pic.1);
        assert_eq!(fs::metadata(management.join(relative)).unwrap().permissions().mode() & 0o777, 0o640);
        assert_eq!(fs::read_dir(state.join("generated-images")).unwrap().count(), chat_images);
        assert!(agent_picture(json!({"path":"../outside.png"})).is_err());
        assert!(agent_picture(json!({"path":".amplefile/conversations/hidden.png"})).is_err());
        e.stop(agent.request.id).unwrap();
        wait(&e, agent.request.id, |r| r.status.is_terminal());
    }
    let mut delegated = request(&root, Harness::Pi, "wait to steer");
    delegated.chat_id = "delegated-picture-fixture".into();
    let delegated = e
        .start_worker_from(delegated, &own.id, "system", Some(parent.request.id))
        .unwrap();
    let mut delegated_image = direct;
    delegated_image.as_object_mut().unwrap().remove("path");
    let refused = call(
        delegated.request.id,
        Uuid::new_v4(),
        "generate_image",
        delegated_image.clone(),
    )
    .unwrap_err();
    assert!(
        refused
            .to_string()
            .starts_with("Only a Chat's own turn can ask Codex for a picture."),
        "{refused}"
    );
    wait(&e, delegated.request.id, |r| r.can_steer);
    let asked = e
        .ask(
            Uuid::new_v4(),
            Some(&own.id),
            delegated.request.id,
            "Which picture shape?",
            &[],
            "person",
        )
        .unwrap();
    let continued = e
        .answer(
            Uuid::new_v4(),
            Some(&own.id),
            asked["questionId"].as_str().unwrap(),
            "wait to steer",
        )
        .unwrap();
    assert_eq!(continued.request_id, delegated.request_id);
    assert!(continued.parent_agent_task.is_none());
    wait(&e, continued.request.id, |r| r.can_steer);
    let refused = call(
        continued.request.id,
        Uuid::new_v4(),
        "generate_image",
        delegated_image,
    )
    .unwrap_err();
    assert!(
        refused
            .to_string()
            .starts_with("Only a Chat's own turn can ask Codex for a picture.")
    );
    assert!(
        e.child_chats(std::slice::from_ref(&own.id))
            .unwrap()
            .iter()
            .all(|child| { child.parent != continued.request.chat_id || child.title != "Picture" })
    );
    e.stop(continued.request.id).unwrap();
    e.steer(
        Uuid::new_v4(),
        Some(&own.id),
        picture_task,
        "Use the new instructions",
    )
    .unwrap();
    wait(&e, picture_task, |r| r.status.is_terminal());
    let child = act(
        "delegate_task",
        json!({"task":"wait","title":"Independent review","mode":"async"}),
    );
    let child_id = child["taskId"].as_str().unwrap();
    assert_eq!(child["status"], "running");
    let shown = act("chat_children", json!({}));
    assert!(
        shown["children"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["taskId"] == child_id),
        "{shown}"
    );
    assert!(
        call(
            outsider.request.id,
            Uuid::new_v4(),
            "task_cancel",
            json!({"taskId":child_id})
        )
        .is_err()
    );
    let child_chat = child["childThreadId"].as_str().unwrap();
    let thread = act(
        "amplefile_engine_thread_read",
        json!({"threadId":child_chat}),
    );
    assert_eq!(thread["thread"]["threadId"], child_chat, "{thread}");
    assert!(
        call(
            outsider.request.id,
            Uuid::new_v4(),
            "amplefile_engine_thread_read",
            json!({"threadId":child_chat})
        )
        .is_err()
    );
    assert!(
        call(
            parent.request.id,
            Uuid::new_v4(),
            "amplefile_engine_thread_send",
            json!({"threadId":parent.request.chat_id,"message":"loop"})
        )
        .is_err()
    );
    let pending = act(
        "amplefile_engine_pending_request",
        json!({"threadId":child_chat,"action":"list"}),
    );
    assert_eq!(pending["requestIds"], json!([]));
    let stop = act("task_cancel", json!({"taskId":child_id}));
    assert_eq!(stop["status"], "cancel_requested");
    wait(&e, child_id.parse().unwrap(), |r| r.status.is_terminal());
    let delegated = act(
        "delegate_task",
        json!({"task":"ordinary assignment","mode":"wait","timeoutMs":3000}),
    );
    assert_eq!(delegated["status"], "completed", "{delegated}");
    assert_eq!(delegated["summary"], "Hello");
    amplefile_core::set_smart_search_master(&state, false).unwrap();
    let disabled = act("recall", json!({"query":"indigo","scope":"tree"}));
    assert_eq!(
        disabled,
        json!({
            "query":"indigo","scope":"tree","folders":[],
            "coverage":"Smart Search is turned off in Settings → Search."
        })
    );
    e.stop(parent.request.id).unwrap();
    e.stop(outsider.request.id).unwrap();
    e.shutdown();
    assert!(
        call(
            parent.request.id,
            Uuid::new_v4(),
            "checklist",
            json!({"items":[]})
        )
        .is_err()
    );
    let history = amplefile_core::read_chat(&root, &image_turn.request.chat_id).unwrap();
    let delivered = history.iter().find(|m| m.role == "assistant").unwrap();
    assert!(
        delivered.details["workTrail"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["image"]["id"] == image_id)
    );
    fs::write(
        amplefile_engine::generated_image_path(&state, image_id).unwrap(),
        b"changed",
    )
    .unwrap();
    assert!(amplefile_engine::read_generated_image(&state, image_id).is_err());
    println!(
        "PASS named product tools: Worker tree recall found nested files and withheld sibling and nested Chat data; persisted checklist; Codex image child retained real PNG bytes with 2x3 dimensions in Chat and ordinary folder, digest tamper rejected; independent same-folder child, unrelated caller refused, normal wait delivered one result and Stop drained."
    );
}

fn native_background_wait_suite() {
    for harness in [Harness::ClaudeCode, Harness::Antigravity] {
        let scratch = tempfile::tempdir().unwrap();
        let state = scratch.path().join("state");
        let work = scratch.path().join("work");
        fs::create_dir(&work).unwrap();
        let folder = amplefile_core::Registry::connect(&state, &work).unwrap();
        let engine = Engine::open_with_programs(
            &state,
            HashMap::from([(harness, env::current_exe().unwrap())]),
        ).unwrap();
        let turn = engine.start_worker(
            request(&work, harness, "verify native background wait"),
            &folder.id,
        ).unwrap();
        let task = turn.request.id;
        wait(&engine, task, |record| record.reply == "Background work started");
        let call = |args| {
            engine.harness_tool(
                task,
                Uuid::new_v4(),
                "amplefile_engine_background_wait".into(),
                args
            )
        };
        assert!(call(json!({"taskIds":[]})).is_err());
        if harness == Harness::ClaudeCode {
            assert!(call(json!({"taskIds":["fixture-child"]})).unwrap_err().to_string().contains("None of these IDs"));
            let result = call(json!({"taskIds":["fixture-shell","fixture-child","fixture-shell"]})).unwrap();
            assert_eq!(result["structuredContent"], json!({"matched":["fixture-shell"],"unmatched":["fixture-child"]}));
        } else {
            let cleared = call(json!({"taskIds":["shell-token-from-model"],"waiting":false})).unwrap();
            assert_eq!(cleared["structuredContent"]["matched"], json!(["shell-token-from-model"]));
            let reset = call(json!({"taskIds":["shell-token-from-model"]})).unwrap();
            assert_eq!(reset["structuredContent"]["matched"], json!(["shell-token-from-model"]));
        }
        fs::write(work.join("return-from-prompt"), []).unwrap();
        let received = wait(&engine, task, |record| record.reply.contains("The prompt returned"));
        assert_eq!(received.status, TurnStatus::Running);
        assert!(engine.wait_for_turn(task, Duration::from_millis(350)).unwrap().is_none());
        fs::write(work.join("finish-background"), []).unwrap();
        let completed = wait(&engine, task, |record| record.status.is_terminal());
        assert_eq!(completed.status, TurnStatus::Succeeded, "{completed:?}");
        assert!(call(json!({"taskIds":["fixture-shell"]})).is_err());
        engine.shutdown();
    }
    println!("PASS Claude Code and Antigravity retain a Worker turn while its native background command is awaited.");
}
