//! The resident host and the transport validate against the same per-owner tools.
use serde_json::{Value, json};
pub(crate) fn scoped(worker: bool) -> Vec<Value> {
    let text = json!({"type":"string","minLength":1});
    let strings = json!({"type":"array","items":text});
    let number = |max: u64| json!({"type":"integer","minimum":0,"maximum":max});
    let flag = json!({"type":"boolean"});
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false
            }
        })
    };
    let mut recall = json!({
        "query":{"type":"string","minLength":1,"maxLength":1000,"description":"What to look for, in words or as a description of the meaning."},
        "kinds":{"type":"array","items":{"type":"string","enum":["files","chats"]},"uniqueItems":true},
        "limit":{"type":"integer","minimum":1,"maximum":20,"description":"How many hits; default 8, at most 20."}
    });
    let description;
    if worker {
        description = include_str!("../resources/instructions/recall-worker.md").trim_end();
        recall["scope"] = json!({
            "type": "string",
            "enum": ["folder","tree"],
            "description": "folder (default): this Connected Folder. tree: also the Connected Folders nested inside it, grouped by owner."
        });
        recall["exact"] = json!({
            "type": "boolean",
            "description": "Find this literal word or phrase in the source text. Use for questions about files that mention particular words."
        });
        recall["path"] = json!({
            "type": "string",
            "description": "Only files at or under this path, relative to this Connected Folder."
        });
        recall["kinds"]["description"] = json!(
            "Use [\"files\"] for questions about files. Include \"chats\" only when the person asks about conversations or both sources. The default includes both."
        );
    } else {
        description = include_str!("../resources/instructions/recall-agent.md").trim_end();
        recall["scope"] = json!({
            "type": "string",
            "enum": ["everywhere","connected-folder","my-chats"],
            "description": "everywhere (default): every Connected Folder, grouped by folder. connected-folder: one folder, named by connectedFolder. my-chats: your own earlier Chats."
        });
        recall["connectedFolder"] = json!({
            "type": "string",
            "description": "A Connected Folder's id or name, for scope connected-folder."
        });
        recall["includeThisChat"] = json!({
            "type": "boolean",
            "description": "For my-chats: also search this Chat (not the request in progress); default false."
        });
        recall["kinds"]["description"] = json!(
            "For everywhere and connected-folder: search files, a folder's Chats, or both (default). Not used with my-chats."
        );
    }
    vec![
        tool("recall", description, recall, &["query"]),
        tool(
            "chat_ask",
            "Ask the person or parent a durable question. Set asynchronous to keep doing independent work; the answer is delivered once, including when it arrives before this turn ends. Otherwise end your turn after asking.",
            json!({
                "question": text,
                "options": strings,
                "to": {
                    "type": "string",
                    "enum": ["person","parent"]
                },
                "asynchronous": flag
            }),
            &["question"],
        ),
        tool(
            "chat_answer",
            "Answer a question from delegated work once. Name the Connected Folder that asked it.",
            json!({"question":text,"answer":text,"connectedFolder":text}),
            &["question", "answer"],
        ),
        tool(
            "chat_handoff",
            "Delegate work to a new Chat, or follow up in a child Chat. Defaults to this Connected Folder; name another with connectedFolder, as its id, its exact name, or its folder's absolute path. Pass assignment text directly; no shell quoting or own task ids are needed.",
            json!({"message":text,"connectedFolder":text,"conversation":text,"files":strings}),
            &["message"],
        ),
        tool(
            "chat_copy",
            "Branch your Chat or a child Chat from its last finished reply, optionally starting a new assignment in the copy.",
            json!({"conversation":text,"message":text,"title":text,"connectedFolder":text}),
            &[],
        ),
        tool(
            "chat_wait",
            "Read a delegated task's result, or wait up to 120 seconds. Returns immediately when the child needs an answer. Reading a completed result records delivery so it is not repeated.",
            json!({"task":text,"connectedFolder":text,"seconds":{"type":"number","minimum":0,"maximum":120}}),
            &["task"],
        ),
        tool(
            "chat_steer",
            "Redirect a running child turn after its current step. Name the task ID from the handoff or chat_children.",
            json!({"task":text,"connectedFolder":text,"message":text}),
            &["task", "message"],
        ),
        tool(
            "chat_stop",
            "Stop a child Chat and its outstanding delegated work and jobs. Only Chats you handed work to may be stopped.",
            json!({"conversation":text,"connectedFolder":text}),
            &["conversation"],
        ),
        tool(
            "orchestrator_capabilities",
            "List locally available agent apps and models for a child task.",
            json!({"search":{"type":"string","maxLength":200}}),
            &[],
        ),
        tool(
            "delegate_task",
            "Start a child Chat in this folder with an independent assignment. The child receives only the assignment. Keep the task ID for status or cancellation.",
            json!({
                "task": text,
                "target": {
                    "type": "object",
                    "properties": {
                        "providerInstanceId": text,
                        "driverKind": text,
                        "model": text
                    },
                    "additionalProperties": false
                },
                "title": text,
                "role": {
                    "enum": [
                        "implementation",
                        "research",
                        "review",
                        "design",
                        "test",
                        "general"
                    ]
                },
                "mode": {
                    "enum": ["async","wait"]
                },
                "timeoutMs": number(45000),
                "clientRequestId": text,
                "runtimeMode": {
                    "enum": ["inherit","full-access"]
                },
                "interactionMode": {
                    "enum": ["inherit","default"]
                }
            }),
            &["task"],
        ),
        tool(
            "task_status",
            "Read the selected result, activity state and any outstanding question for a child you started.",
            json!({"taskId":text}),
            &["taskId"],
        ),
        tool(
            "task_cancel",
            "Stop and drain one child you started and its descendants.",
            json!({"taskId":text,"reason":text,"clientRequestId":text}),
            &["taskId"],
        ),
        tool(
            "amplefile_engine_thread_read",
            "Read this Chat or a directly delegated local Chat, with bounded pages of messages or tool activity.",
            json!({
                "threadId": text,
                "view": {
                    "enum": ["messages","activity"]
                },
                "itemId": text,
                "textOffset": number(u32::MAX as u64),
                "afterPosition": {
                    "type": "integer",
                    "minimum": -1
                },
                "beforePosition": number(u32::MAX as u64),
                "limit": number(100),
                "runLimit": number(50),
                "maxCharsPerItem": number(20000)
            }),
            &["threadId"],
        ),
        tool(
            "amplefile_engine_thread_send",
            "Send a message to a directly delegated child. Start an idle child or steer its live turn.",
            json!({"threadId":text,"message":text,"mode":{"enum":["auto","steer"]},"clientRequestId":text}),
            &["threadId", "message"],
        ),
        tool(
            "amplefile_engine_thread_wait",
            "Wait for a directly delegated Child for up to 45 seconds, including its dependent work.",
            json!({"threadId":text,"runId":text,"timeoutMs":number(45000),"untilDelegatedWorkSettled":flag}),
            &["threadId"],
        ),
        tool(
            crate::background_wait::NAME,
            "Keep thread Working for a background shell/Monitor: pass `taskIds` once started (not subagents, delegates, dev servers). `waiting=false` clears.",
            json!({"taskIds":{"type":"array","minItems":1,"maxItems":20,"items":text},"waiting":flag}),
            &["taskIds"],
        ),
        tool(
            "amplefile_engine_pending_request",
            "List or read eligible live questions. Answer only a directly delegated child's question.",
            json!({
                "action": {
                    "enum": ["list","read","respond"]
                },
                "threadId": text,
                "requestId": text,
                "answers": {
                    "type": "object"
                }
            }),
            &["action"],
        ),
        tool(
            "tool_search",
            "Find product tools by name or purpose and obtain their argument schemas.",
            json!({"query":{"type":"string","maxLength":500}}),
            &["query"],
        ),
        tool(
            "tool_call",
            "Invoke a discovered product tool by exact name. Put amplefileCall on tool_call itself and only the tool's inputs in arguments.",
            json!({"name":text,"arguments":{"type":"object"}}),
            &["name"],
        ),
        tool(
            "generate_image",
            if worker {
                "Make a new picture from a description: illustrations, banners, backgrounds, and any other image the person asks for. It shows in the Chat, where the person can copy it or add it to the folder; give a path only to save it in the folder yourself."
            } else {
                "Make a new picture from a description: illustrations, banners, backgrounds, and any other image the person asks for. The result gives the picture's file; give a path to save it in the folder instead."
            },
            json!({
                "prompt":{"type":"string","minLength":1,"maxLength":32000,"description":"A full description of the picture: subject, composition, style, mood, colors, and any text it must show."},
                "path":{"type":"string","minLength":1,"maxLength":1024,"description":"Only to save it in this folder: a path relative to the folder, for example Images/garden.png. Leave it out to show the picture in the Chat without adding a file."},
                "shape":{"type":"string","enum":["wide","square","tall"],"description":"wide (about 21:9, for banners), square, or tall. Defaults to square."},
                "temporary":{"type":"boolean","description":"Keep the picture out of this folder even when a path supplies its name."},
                "references":{"type":"array","maxItems":4,"items":{"type":"string","minLength":1,"maxLength":1024},"description":"Up to 4 existing pictures in this folder (PNG, JPEG, WebP, or GIF; relative or absolute paths) to use as examples of style or content. Pass them when the person points at pictures to match, or asks for a new version of one. Leave it out otherwise."},
                "model":{"type":"object","properties":{"provider":text,"id":text},"required":["provider","id"],"additionalProperties":false,"description":"A specific image model, as provider (openai, google, or codex) and id; leave it out to use the one chosen in Settings."}
            }),
            &["prompt"],
        ),
    ]
}
pub(crate) fn validate(schema: &Value, value: &Value) -> std::io::Result<()> {
    let fail = || crate::invalid("The tool arguments do not match its schema.");
    if schema["enum"]
        .as_array()
        .is_some_and(|choices| !choices.contains(value))
    {
        return Err(fail());
    }
    match schema["type"].as_str() {
        Some("object") => {
            let map = value.as_object().ok_or_else(fail)?;
            if schema["required"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|k| k.as_str().is_none_or(|key| !map.contains_key(key)))
            {
                return Err(fail());
            }
            for (k, v) in map {
                if let Some(child) = schema["properties"].get(k) {
                    validate(child, v)?
                } else if schema["additionalProperties"] == false {
                    return Err(fail());
                }
            }
        }
        Some("array") => {
            let a = value.as_array().ok_or_else(fail)?;
            let len = a.len() as u64;
            if schema["minItems"].as_u64().is_some_and(|min| len < min)
                || schema["maxItems"].as_u64().is_some_and(|max| len > max)
            {
                return Err(fail());
            }
            for item in a {
                validate(&schema["items"], item)?
            }
        }
        Some("string") => {
            let n = value.as_str().ok_or_else(fail)?.chars().count() as u64;
            if schema["minLength"].as_u64().is_some_and(|m| n < m)
                || schema["maxLength"].as_u64().is_some_and(|m| n > m)
            {
                return Err(fail());
            }
        }
        Some("integer" | "number") => {
            let n = value.as_f64().ok_or_else(fail)?;
            if schema["type"] == "integer" && !value.is_i64() && !value.is_u64()
                || schema["minimum"].as_f64().is_some_and(|m| n < m)
                || schema["maximum"].as_f64().is_some_and(|m| n > m)
                || schema["exclusiveMinimum"].as_f64().is_some_and(|m| n <= m)
            {
                return Err(fail());
            }
        }
        Some("boolean") if !value.is_boolean() => return Err(fail()),
        _ => {}
    }
    Ok(())
}
