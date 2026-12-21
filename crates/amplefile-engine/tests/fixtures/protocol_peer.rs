//! Deterministic peer for each external harness protocol.
use super::*;

pub(super) fn emit(value: Value) {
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
pub(super) fn peer(mode: &str) {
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
            assert!(
                args.windows(2)
                    .any(|w| w == ["--permission-mode", "default"])
            );
            if mode == "bypassPermissions" {
                assert!(
                    args.iter()
                        .any(|s| s == "--allow-dangerously-skip-permissions")
                );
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
            if success {
                claude_mode = mode.as_str().unwrap().to_owned();
            }
            continue;
        }
        if mode == "claude" && v["type"] == "control_request" {
            emit(json!({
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
            }));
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
            emit(json!({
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
            }));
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
            emit(json!({
                "type": "response",
                "id": id,
                "command": "compact",
                "success": true,
                "data": {
                    "summary": "shorter context"
                }
            }));
            continue;
        }
        if mode == "claude" && v["type"] == "user" {
            let prompt = v["message"]["content"].as_str().unwrap_or_default();
            if prompt.ends_with("record work activity") {
                emit(json!({
                    "type": "stream_event",
                    "event": {
                        "type": "content_block_start",
                        "content_block": {
                            "type": "thinking",
                            "thinking": ""
                        }
                    }
                }));
                emit(json!({
                    "type": "stream_event",
                    "event": {
                        "type": "content_block_delta",
                        "delta": {
                            "type": "thinking_delta",
                            "thinking": "Check the source."
                        }
                    }
                }));
                emit(json!({"type":"stream_event","event":{"type":"content_block_stop"}}));
                emit(json!({"type":"assistant","message":{"content":[
                    {"type":"text","text":"Checking 📚"}
                ]}}));
                emit(json!({"type":"assistant","message":{"content":[
                    {"type":"tool_use","id":"read","name":"Read","input":{"file_path":"notes.md"}},
                    {"type":"tool_use","id":"write","name":"Write","input":{"file_path":"report.md"}}
                ]}}));
                emit(json!({"type":"user","message":{"content":[
                    {"type":"tool_result","tool_use_id":"read","content":"notes"},
                    {"type":"tool_result","tool_use_id":"write","content":"report"}
                ]}}));
            }
            if prompt.ends_with("verify native background wait")
                || prompt.ends_with("verify detached background wait")
                || prompt.ends_with("verify opaque background disconnect")
            {
                let detached = prompt.ends_with("verify detached background wait");
                let opaque = prompt.ends_with("verify opaque background disconnect");
                let pid = detached.then(|| {
                    let child = std::process::Command::new("/bin/sh")
                        .args(["-c", "for i in $(seq 1 400); do if test -f finish-background; then touch detached-finished; exit; fi; sleep .02; done"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn().unwrap();
                    let pid = child.id();
                    drop(child);
                    pid
                });
                emit(json!({"type":"system","subtype":"init","session_id":"background-claude"}));
                emit(
                    json!({"type":"system","subtype":"task_started","session_id":"background-claude",
                    "task_id":"fixture-child","task_type":"local_agent"}),
                );
                emit(
                    json!({"type":"system","subtype":"task_started","session_id":"background-claude",
                    "task_id":"fixture-shell","task_type":"local_bash","is_backgrounded":true,"pid":pid,
                    "tool_use_id":"fixture-bash"}),
                );
                emit(
                    json!({"type":"stream_event","event":{"type":"content_block_delta",
                    "delta":{"type":"text_delta","text":"Background work started"}}}),
                );
                background_fixture_gate("return-from-prompt");
                emit(json!({"type":"result","subtype":"success","is_error":false,
                    "result":"The prompt returned","session_id":"background-claude"}));
                if detached || opaque {
                    fs::write("provider-returning", []).unwrap();
                    return;
                }
                background_fixture_gate("finish-background");
                emit(
                    json!({"type":"system","subtype":"task_notification","session_id":"background-claude",
                    "task_id":"fixture-shell","status":"completed",
                    "summary":"Fixture shell finished with code 0"}),
                );
                return;
            }
            if let Some(expected) = prompt
                .rsplit("\n\n")
                .next()
                .unwrap_or(prompt)
                .strip_prefix("expect-mode ")
            {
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
                let answer = human(json!({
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
                }));
                assert_eq!(answer["response"]["response"]["behavior"], "allow");
                assert_eq!(
                    answer["response"]["response"]["updatedInput"]["answers"]["Which format?"],
                    "Text"
                );
                emit(
                    json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"action","name":"Read"}]}}),
                );
                emit(json!({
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
                }));
            }
            emit(json!({"type":"system","subtype":"init","session_id":"claude-session"}));
            emit(json!({
                "type": "stream_event",
                "event": {
                    "type": "content_block_delta",
                    "delta": {
                        "type": "text_delta",
                        "text": "Hel"
                    }
                }
            }));
            emit(json!({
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
            }));
            return;
        }
        if mode == "pi" && v["type"] == "steer" {
            assert_eq!(v["message"], "Use the new instructions");
            emit(
                json!({"type":"response","id":id,"command":"steer","success":true,"data":{"disposition":"queued"}}),
            );
            emit(json!({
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
            }));
            emit(json!({"type":"agent_settled"}));
            return;
        }
        if mode == "pi" && v["type"] == "prompt" {
            let prompt = v["message"].as_str().unwrap_or_default();
            if prompt.ends_with("late picture result fixture") {
                emit(json!({"type":"response","id":"start","command":"prompt","success":true}));
                emit(
                    json!({"type":"tool_execution_start","toolCallId":"late-picture",
                    "toolName":"generate_image","args":{}}),
                );
                background_fixture_gate("picture-result.json");
                let image = fs::read_to_string("picture-result.json").unwrap();
                emit(
                    json!({"type":"tool_execution_end","toolCallId":"late-picture",
                    "toolName":"generate_image","result":{"structuredContent":{"imageId":image}}}),
                );
                emit(json!({"type":"agent_settled"}));
                return;
            }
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
                emit(
                    json!({"type":"message_end","message":{"role":"assistant","stopReason":"toolUse","content":[
                        {"type":"text","text":"Checking 📚"},
                        {"type":"toolCall","name":"read"}
                    ]}}),
                );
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
                emit(json!({
                    "type": "response",
                    "command": "prompt",
                    "id": "start",
                    "success": true,
                    "data": {
                        "disposition": "started"
                    }
                }));
                continue;
            }

            if v["message"].as_str().unwrap().ends_with("interactive") {
                let a = human(
                    json!({"id":"pi-q","type":"extension_ui_request","method":"confirm","title":"Continue?"}),
                );
                assert_eq!(a["confirmed"], true);
                let answer = human(json!({
                    "id": "pi-select", "type": "extension_ui_request", "method": "select",
                    "title": "Which report?", "options": ["Annual report", "Quarterly report"]
                }));
                assert_eq!(answer["id"], "pi-select");
                assert_eq!(answer["value"], "Workshop notes");
                emit(
                    json!({"type":"tool_execution_start","toolCallId":"action","toolName":"read"}),
                );
                emit(
                    json!({"type":"tool_execution_end","toolCallId":"action","toolName":"read","isError":false}),
                );
            }
            emit(json!({"type":"response","id":"start","success":true}));
            for _ in 0..2 {
                emit(json!({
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
                }));
            }
            emit(
                json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"Hel"}}),
            );
            emit(json!({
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
            }));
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
                assert!(
                    experimental,
                    "granular policy requires a negotiated capability"
                );
                assert_eq!(
                    params["approvalPolicy"],
                    json!({"granular":{
                        "mcp_elicitations":true,"request_permissions":false,"rules":false,
                        "sandbox_approval":false,"skill_approval":false
                    }})
                );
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
                            let fixture: Value =
                                serde_json::from_str(include_str!("linux-0.4.1-turn-context.json"))
                                    .unwrap();
                            let preference = standing
                                .lines()
                                .find(|line| line.starts_with("- Remember what lasts:"));
                            assert_eq!(preference, fixture["outputs"]["workerPreference"].as_str());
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
                    assert_eq!(
                        params["effort"],
                        if prompt == "verify chat effort" {
                            "low"
                        } else {
                            "high"
                        }
                    );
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
                    let answer = human(
                        json!({"id":3001,"method":"mcpServer/elicitation/request","params":payload}),
                    );
                    assert_eq!(answer["result"], json!({"action":"decline"}));
                    let answer = human(
                        json!({"id":3002,"method":"mcpServer/elicitation/request","params":{
                            "mode":"url","threadId":session,"turnId":turn,"serverName":"Fixture service","message":"sign in",
                            "url":"https://example.invalid","elicitationId":"sign-in"
                        }}),
                    );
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
                    for (parent, child) in [
                        ("foreign", "unrelated"),
                        (session.as_str(), "reader"),
                        ("reader", "reviewer"),
                    ] {
                        note(
                            "thread/started",
                            json!({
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
                            }),
                        );
                        note(
                            "item/completed",
                            json!({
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
                            }),
                        );
                    }
                    note(
                        "turn/started",
                        json!({"threadId":"reviewer","turn":{"id":"child-turn"}}),
                    );
                    for item in [
                        json!({"type":"commandExecution","id":"child-command","command":"printf 'Check the figures'"}),
                        json!({"type":"fileChange","id":"child-edit","changes":[
                            {"path":"figures.txt","diff":"- draft figures\n+ verified figures"}
                        ]}),
                    ] {
                        note(
                            "item/completed",
                            json!({"threadId":"reviewer","turnId":"child-turn","item":item}),
                        );
                    }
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
                    assert_eq!(
                        answer["result"]["answers"]["format"]["answers"],
                        json!(["Text"])
                    );
                    note(
                        "item/completed",
                        json!({
                            "threadId": "reviewer",
                            "turnId": "child-turn",
                            "item": {
                                "type": "agentMessage",
                                "id": "child-reply",
                                "text": "Child-only result"
                            }
                        }),
                    );
                    note(
                        "turn/completed",
                        json!({
                            "threadId": "reviewer",
                            "turn": {
                                "id": "child-turn",
                                "status": "completed"
                            }
                        }),
                    );
                    note(
                        "item/completed",
                        json!({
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
                        }),
                    );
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
                let native_picture = prompt == "native picture step";
                if native_picture
                    || input.contains("generate-fixture-picture")
                    || input.ends_with("A calm teal banner, no text\n</description>")
                {
                    if !native_picture {
                        assert!(input.starts_with("# Make one picture"), "{input}");
                        assert!(input.contains("Shape: wide, about 21:9 (a banner)."));
                        assert!(input.contains("Do not draw it with code or commands."));
                        assert!(input.contains("Do not create, edit, move, or delete any file."));
                        assert!(input.contains("reply with one sentence saying what it shows."));
                    }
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
                                "tool": "image_gen.imagegen",
                                "status": "completed",
                                "result": STANDARD.encode(bytes.get_ref())
                            }
                        }),
                    );
                }
                if prompt == "interactive" {
                    let a = human(json!({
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
                    }));
                    assert_eq!(a["result"]["answers"]["format"]["answers"], json!(["Text"]));
                    note(
                        "item/completed",
                        json!({"threadId":session,"turnId":turn,"item":{"type":"agentMessage","id":"a","text":"📚","phase":"commentary"}}),
                    );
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
                                "exitCode": 0,
                                "durationMs": 47,
                                "status": "completed"
                            }
                        }),
                    );
                    note(
                        "item/completed",
                        json!({"threadId":session,"turnId":turn,"item":{
                            "type":"commandExecution","id":"nonzero","exitCode":1,"durationMs":9
                        }}),
                    );
                }
                if prompt.starts_with("finish on signal") || prompt == "fail on signal" {
                    let deadline = Instant::now() + super::fixture_timeout();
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
                    json!({"threadId":session,"turnId":turn,"item":{"type":"agentMessage","id":if prompt == "interactive" {"b"} else {"a"},"text":"Hello","phase":"final_answer"}}),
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
                    let update = |detail| {
                        note(
                            "session/update",
                            json!({"sessionId":session,"update":detail}),
                        )
                    };
                    update(
                        json!({"sessionUpdate":"tool_call","toolCallId":"fixture-shell",
                        "kind":"execute","title":"Test Suite","status":"in_progress"}),
                    );
                    update(
                        json!({"sessionUpdate":"tool_call","toolCallId":"fixture-daemon",
                        "kind":"execute","rawInput":{"IsDaemon":true},"status":"in_progress"}),
                    );
                    update(json!({"sessionUpdate":"agent_message_chunk",
                        "content":{"type":"text","text":"Background work started"}}));
                    background_fixture_gate("return-from-prompt");
                    response(
                        id,
                        json!({"stopReason":"end_turn","usage":{"inputTokens":5}}),
                    );
                    update(json!({"sessionUpdate":"agent_message_chunk",
                        "content":{"type":"text","text":"\nThe prompt returned"}}));
                    background_fixture_gate("finish-background");
                    update(json!({
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": "fixture-shell",
                        "rawOutput":{"combinedOutput":"Fixture command output","exitCode":0}
                    }));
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
                        note(
                            "session/update",
                            json!({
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
                            }),
                        );
                    }
                    note(
                        "session/update",
                        json!({
                            "sessionId": session,
                            "update": {
                                "sessionUpdate": "tool_call_update",
                                "toolCallId": "native-worker",
                                "status": "completed",
                                "rawOutput": "Child-only result"
                            }
                        }),
                    );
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
                    for text in ["Checking ", "📚\n\n"] {
                        note(
                            "session/update",
                            json!({
                                "sessionId": session,
                                "update": {"sessionUpdate": "agent_message_chunk",
                                    "content": {"type": "text", "text": text}}
                            }),
                        );
                    }
                    note(
                        "session/update",
                        json!({
                            "sessionId": session,
                            "update": {
                                "sessionUpdate": "tool_call",
                                "toolCallId": "action",
                                "kind": "read",
                                "title": "File stock.csv",
                                "locations": [{"path":"stock.csv"}],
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
