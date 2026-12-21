//! Named AmpleFile tools for external agents. The context is pinned by the
//! Engine. Every mutation uses the same installed product CLI and act receipt
//! as the desktop, with explicit scope and request identity.
use crate::{TurnRecord, Uuid, invalid};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
const ENV: &str = "AMPLEFILE_TOOL_CONTEXT";
#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct ToolServer {
    pub host: PathBuf,
    root: PathBuf,
    token: String,
    task: Uuid,
    folder: Option<String>,
    harness: crate::Harness,
    #[serde(default)]
    chat: String,
}
impl ToolServer {
    pub fn for_turn(engine: &crate::Engine, r: &TurnRecord) -> Option<Self> {
        if r.picture_child {
            return None;
        }
        r.request_id.as_ref()?;
        let mut ctx = Self::for_owner(engine, r).ok()?;
        let dir = ctx.host.parent()?;
        let host = dir.join("amplefile-engine").canonicalize().ok()?;
        if host.parent() != Some(dir) {
            return None;
        }
        ctx.host = host;
        Some(ctx)
    }
    pub(crate) fn for_owner(
        engine: &crate::Engine,
        record: &TurnRecord,
    ) -> crate::EngineResult<Self> {
        let token = crate::lock(&engine.inner.state)
            .active
            .get(&record.request.id)
            .ok_or_else(crate::harness_tool::wrong_turn)?
            .harness_token
            .clone();
        Ok(Self {
            host: engine.helper_executable()?,
            root: engine.inner.store.base.clone(),
            token,
            task: record.request.id,
            folder: record.connected_folder_id.clone(),
            harness: record.request.harness,
            chat: record.request.chat_id.clone(),
        })
    }
    pub(crate) fn resident_spec(worker: bool, name: &str) -> Option<Value> {
        Self::catalog_for(worker)
            .into_iter()
            .find(|t| t["name"] == name)
    }
    pub fn context(&self) -> crate::EngineResult<String> {
        Ok(serde_json::to_string(self)?)
    }
    pub fn mcp(&self) -> crate::EngineResult<Value> {
        Ok(json!({"command":self.host,"args":["--harness-tools"],"env":{ENV:self.context()?}}))
    }
    pub fn acp(&self) -> crate::EngineResult<Value> {
        Ok(json!({
            "name": "amplefile",
            "command": self.host,
            "args": ["--harness-tools"],
            "env": [
                {
                    "name": ENV,
                    "value": self.context()?
                }
            ]
        }))
    }
    fn available_tools(&self) -> Vec<Value> {
        let mut list = Self::catalog_for(self.folder.is_some());
        if !crate::background_wait::supported(self.harness) {
            list.retain(|tool| tool["name"] != crate::background_wait::NAME);
        }
        list
    }
    pub fn catalog(&self) -> Vec<Value> {
        let mut list = self.available_tools();
        let guide = crate::harness_tool::call_guide(self.task);
        for tool in &mut list {
            let schema = &mut tool["inputSchema"];
            schema["properties"]["amplefileCall"] = json!({
                "type": "string",
                "description": guide
            });
            if let Some(required) = schema["required"].as_array_mut() {
                required.push(json!("amplefileCall"));
            } else {
                schema["required"] = json!(["amplefileCall"]);
            }
        }
        list
    }
    fn catalog_for(worker: bool) -> Vec<Value> {
        let text = json!({"type":"string","minLength":1});
        let strings = json!({"type":"array","items":text});
        let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
            json!({
                "name": name,
                "description": description,
                "inputSchema": {
                    "type": "object",
                    "properties": properties,
                    "additionalProperties": false,
                    "required": required
                }
            })
        };
        let mut list = vec![
            tool(
                "checklist",
                "Keep a short checklist for this request that the person can see while you work. Send the whole list every time, in order; mark the item you are on as doing and finished ones as done. AmpleFile keeps it with the request and gives it back at the start of every later turn of this work, so a long task keeps its shape. An empty list clears it.",
                json!({
                    "items": {
                        "type": "array",
                        "description": "The whole checklist, in order.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "text": {
                                    "type": "string",
                                    "minLength": 1,
                                    "description": "One step, in a few plain words."
                                },
                                "status": {
                                    "type": "string",
                                    "enum": ["todo","doing","done"]
                                }
                            },
                            "required": ["text","status"],
                            "additionalProperties": false
                        }
                    }
                }),
                &["items"],
            ),
            tool(
                "job_start",
                "Start a shell command as a background job that keeps running after this call returns. Use it instead of bash for anything that may take more than a couple of minutes — exports, conversions, installs, builds, test suites, servers — or whose partial output decides your next step. Returns the job id and its output so far after waiting up to 3 seconds (wait), or as soon as it exits or a line matches until. A command that finishes inside the wait returns like bash. If your turn ends first, AmpleFile brings the job's result back to this Chat once when it ends.",
                json!({
                    "command":{"type":"string","minLength":1,"description":"The shell command, run like bash in this Chat's folder."},
                    "interactive":{"type":"boolean","description":"Allocate a real terminal (PTY). Send input with job_input, including newline or Ctrl-C as needed."},
                    "service":{"type":"boolean","description":"Keep a server or watcher alive independently of request completion. It still stops on quit and blocks deletion while running. Stop it explicitly when no longer needed; its exit does not wake a turn."},
                    "name":{"type":"string","maxLength":200,"description":"A short label the person sees, for example \"Export the video\". Defaults to the command."},
                    "cwd":{"type":"string","description":"Folder to run in: relative to this Chat's folder, or absolute. Defaults to this Chat's folder."},
                    "timeout":{"type":"number","exclusiveMinimum":0,"description":"Maximum lifetime of the entire command in seconds, not the call's return delay (use wait for that). No limit by default; interactive jobs need time for model/tool round trips."},
                    "wait":{"type":"number","minimum":0,"description":"Seconds to wait before returning, for early output or an exit. Defaults to 3; 0 returns at once."},
                    "until":{"type":"string","description":"A pattern (JavaScript regular expression); return as soon as a line of output matches it, for example \"ready|listening on\"."}
                }),
                &["command"],
            ),
            tool(
                "job_output",
                "Read a background job's state and output. Without job, lists this Chat's jobs and any running elsewhere in this folder. By default returns the end of the output (at most 2000 lines or 50 KB); offset and limit page through it from a line, and nextOffset reads only what is new. wait returns early when the job ends; until returns as soon as a line matches.",
                json!({
                    "job": text,
                    "offset": {
                        "type": "integer",
                        "minimum": 1
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 2000
                    },
                    "wait": {
                        "type": "number",
                        "minimum": 0
                    },
                    "until": text
                }),
                &[],
            ),
            tool(
                "job_input",
                "Send text or control characters to a running interactive terminal job. Include a newline to submit a line; \u{0003} sends Ctrl-C. Input may have effects: inspect output before retrying an uncertain call.",
                json!({
                    "job": {
                        "type": "string"
                    },
                    "text": {
                        "type": "string",
                        "description": "Exact characters to send, at most 64 KiB."
                    },
                    "eof": {
                        "type": "boolean",
                        "description": "Close the input stream after this text."
                    }
                }),
                &["job", "text"],
            ),
            tool(
                "job_stop",
                "Stop a background job: SIGTERM to its whole process group, then SIGKILL after 5 seconds. Returns its final state and the end of its output.",
                json!({"job":{"type":"string","minLength":1,"description":"The job id from job_start."}}),
                &["job"],
            ),
            tool(
                "chat_children",
                "Recover the stable task, Chat and Connected Folder ids of work this request delegated. Use after compaction when a child result or handle is no longer visible, then retrieve it again with chat_wait. Returns only your own direct children; it never lists unrelated Chats.",
                json!({}),
                &[],
            ),
            tool(
                "chat_report",
                "Submit your delegated result with summary, optional structured data and deliverable paths. The host supplies this turn's exact identity.",
                json!({
                    "summary": text,
                    "outcome": {
                        "type": "string",
                        "enum": ["succeeded","partial","failed"]
                    },
                    "data": {},
                    "files": strings
                }),
                &["summary", "outcome"],
            ),
        ];
        if worker {
            list.extend([
                tool(
                    "worktree",
                    "Create an isolated Git working copy from a committed revision (default HEAD), registered as a new Connected Folder. Delegate edits to its returned connectedFolderId with chat_handoff. Source files stay unchanged. List copies; archive an idle copy without deleting any files or Git history; restore it later. Only the creating Connected Folder manages these copies: keep archive/restore here, and delegate only file work to children. Changes are never automatically merged. Requires this Connected Folder to be a Git repository root.",
                    json!({
                        "action": { "type": "string", "enum": ["create", "list", "archive", "restore"] },
                        "ref": {
                            "type": "string",
                            "description": "Committed Git revision; local uncommitted changes are not copied."
                        },
                        "id": {
                            "type": "string",
                            "description": "Managed working copy id for archive or restore."
                        }
                    }),
                    &["action"],
                ),
                tool("folder_context","Read the identity and context of this Connected Folder.",json!({}),&[]),
                tool("folder_search","Search names and file contents in this Connected Folder.",json!({
                    "query": text,
                    "path": text,
                    "cursor": text,
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 250
                    }
                }),&["query"]),
            ]);
        } else {
            list.push(tool(
                "connected_folders",
                "List the registered Connected Folders for delegation.",
                json!({}),
                &[],
            ));
        }
        list.extend(crate::tool_catalog::scoped(worker));
        if !worker {
            list.retain(|tool| {
                !tool["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("chat_"))
            });
        }
        list.extend(amplefile_computer::catalog().iter().cloned());
        list
    }
    fn validate(&self, name: &str, input: &Value) -> crate::EngineResult<()> {
        let spec = Self::resident_spec(self.folder.is_some(), name)
            .ok_or_else(|| invalid("Unknown tool for this owner."))?;
        crate::tool_catalog::validate(&spec["inputSchema"], input).map_err(Into::into)
    }
    fn arguments(&self, name: &str, input: &Value, id: Uuid) -> crate::EngineResult<Vec<String>> {
        self.validate(name, input)?;
        let data = input
            .as_object()
            .ok_or_else(|| invalid("Invalid tool arguments."))?;
        let group = if self.folder.is_some() {
            "chat"
        } else {
            "agent"
        };
        let mut args: Vec<String> = match name {
            "checklist" => vec!["requests".into(), "checklist".into()],
            "worktree" => vec!["worktrees".into(), "manage".into()],
            tool if tool.starts_with("job_") => {
                vec!["jobs".into(), tool.trim_start_matches("job_").into()]
            }
            "folder_context" => vec!["context".into()],
            "folder_search" => vec!["search".into()],
            "connected_folders" => vec!["connected-folders".into(), "list".into()],
            tool => vec![group.into(), tool.trim_start_matches("chat_").into()],
        };
        if let Some(id) = &self.folder {
            args.extend(["--connected-folder".into(), id.clone()]);
        }
        if matches!(
            name,
            "chat_ask"
                | "chat_children"
                | "chat_report"
                | "chat_handoff"
                | "checklist"
                | "worktree"
                | "job_input"
        ) || name == "job_output" && data.get("job").is_some()
        {
            args.extend(["--task".into(), self.task.to_string()]);
        }
        if matches!(
            name,
            "chat_ask"
                | "chat_report"
                | "chat_handoff"
                | "chat_answer"
                | "checklist"
                | "worktree"
                | "job_input"
                | "job_stop"
        ) {
            args.extend(["--request-id".into(), id.to_string()]);
        }
        if name == "job_stop" {
            args.extend(["--parent-task".into(), self.task.to_string()]);
        }
        for (key, val) in data {
            let flag = match key.as_str() {
                "options" => "option",
                "files" => "file",
                "connectedFolder" => "to-connected-folder",
                "conversation" => "to-conversation",
                k => k,
            };
            let push = |args: &mut Vec<String>, v: &str| {
                args.push(format!("--{flag}={v}"));
            };
            match key.as_str() {
                "interactive" | "service" | "eof" => {
                    if val
                        .as_bool()
                        .ok_or_else(|| invalid("Expected true or false."))?
                    {
                        args.push(format!("--{flag}"));
                    }
                }
                "wait" | "timeout" | "offset" => push(
                    &mut args,
                    &val.as_u64()
                        .ok_or_else(|| invalid("Expected a nonnegative number."))?
                        .to_string(),
                ),
                "text" if name == "job_input" => push(
                    &mut args,
                    val.as_str()
                        .ok_or_else(|| invalid("Expected terminal input."))?,
                ),
                "items" | "data" => push(&mut args, &serde_json::to_string(val)?),
                "limit" => {
                    let num = val
                        .as_u64()
                        .filter(|n| (1..=if name == "job_output" { 2000 } else { 250 }).contains(n))
                        .ok_or_else(|| invalid("Invalid search limit."))?;
                    push(&mut args, &num.to_string())
                }
                "files" | "options" => {
                    for item in val.as_array().ok_or_else(|| invalid("Expected a list."))? {
                        push(
                            &mut args,
                            item.as_str().ok_or_else(|| invalid("Expected text."))?,
                        );
                    }
                }
                _ => push(
                    &mut args,
                    val.as_str()
                        .filter(|v| !v.is_empty())
                        .ok_or_else(|| invalid("Expected text."))?,
                ),
            }
        }
        args.push("--json".into());
        Ok(args)
    }
    pub(crate) fn execute<'a>(
        &self,
        mut name: &'a str,
        input: &'a Value,
        id: Uuid,
        resident: impl FnOnce(&str, &Value) -> io::Result<Value>,
    ) -> crate::EngineResult<Value> {
        self.validate(name, input)?;
        let empty = json!({});
        let mut args = input;
        if name == "tool_call" {
            name = input["name"]
                .as_str()
                .ok_or_else(|| invalid("Choose a tool."))?;
            if matches!(name, "tool_call" | "tool_search") {
                return Err(invalid("Choose a product tool.").into());
            }
            args = input.get("arguments").unwrap_or(&empty);
            self.validate(name, args)?;
        }
        if name == "tool_search" {
            let query = args["query"]
                .as_str()
                .filter(|s| s.encode_utf16().count() <= 500)
                .ok_or_else(|| invalid("Provide a search of up to 500 characters."))?;
            // The MCP envelope owns amplefileCall. A proxy's inner schema
            // must describe exactly what execute() validates as arguments.
            let result = crate::tool_search::search(
                self.available_tools(),
                query,
                self.harness == crate::Harness::Antigravity,
            )?;
            return Ok(
                json!({"content":[{"type":"text","text":serde_json::to_string(&result)?}],"structuredContent":result}),
            );
        }
        if matches!(
            name,
            "recall"
                | "checklist"
                | "generate_image"
                | "delegate_task"
                | "orchestrator_capabilities"
                | "task_cancel"
                | "task_status"
                | "job_start"
        ) || name == "job_output" && args.get("job").is_none()
            || amplefile_computer::catalog()
                .iter()
                .any(|t| t["name"] == name)
            || name.starts_with("chat_")
            || name.starts_with("amplefile_engine_")
        {
            resident(name, args).map_err(Into::into)
        } else {
            self.invoke(name, args, id)
        }
    }
    fn forward(
        &self,
        name: &str,
        input: &Value,
        resident: &mut impl FnMut(&Path, &str, Uuid, Uuid, &str, &Value) -> io::Result<Value>,
    ) -> crate::EngineResult<Value> {
        let mut arguments = input
            .as_object()
            .cloned()
            .ok_or_else(crate::harness_tool::wrong_turn)?;
        let call = arguments
            .remove("amplefileCall")
            .ok_or_else(crate::harness_tool::wrong_turn)?;
        let call = call.as_str().ok_or_else(crate::harness_tool::wrong_turn)?;
        let id = crate::harness_tool::call_id(self.task, call)?;
        resident(
            &self.root,
            &self.token,
            self.task,
            id,
            name,
            &Value::Object(arguments),
        )
        .map_err(Into::into)
    }
    fn invoke(&self, name: &str, args: &Value, id: Uuid) -> crate::EngineResult<Value> {
        let dir = self
            .host
            .parent()
            .ok_or_else(|| invalid("Missing product CLI directory."))?;
        let cli = dir
            .join(amplefile_core::identity::CLI_EXECUTABLE)
            .canonicalize()?;
        if cli.parent() != Some(dir) {
            return Err(invalid("Missing product CLI directory.").into());
        }
        let mut child = Command::new(cli)
            .args(self.arguments(name, args, id)?)
            .env("AMPLEFILE_CLI_STATE_DIR", &self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Both pipes must be drained even after retaining the maximum visible result.
        let stdout = child
            .stdout
            .take()
            .expect("The tool relay is spawned with piped stdout");
        let stderr = child
            .stderr
            .take()
            .expect("The tool relay is spawned with piped stderr");
        let (stdout, stderr) = std::thread::scope(|scope| {
            let err = scope.spawn(move || bounded_output(stderr));
            let out = bounded_output(stdout);
            (
                out,
                err.join().unwrap_or_else(|_| {
                    Err(crate::EngineError::failure(
                        "Error reading tool diagnostics.",
                    ))
                }),
            )
        });
        let success = child.wait()?.success();
        let stdout = stdout?;
        let text = if stdout.is_empty() { stderr? } else { stdout };
        if name == "job_stop" && success {
            let data: Value = serde_json::from_str(&text)?;
            let job = data["data"]["job"]["jobId"]
                .as_str()
                .ok_or_else(|| invalid("The CLI did not return a job id."))?;
            return self.invoke("job_output", &json!({"job": job, "wait": 0}), id);
        }
        Ok(json!({"content":[{"type":"text","text":text}],"isError":!success}))
    }
}
fn bounded_output(mut stream: impl Read) -> crate::EngineResult<String> {
    const LIMIT: usize = 256 * 1024;
    let mut out = Vec::new();
    (&mut stream).take(LIMIT as u64 + 1).read_to_end(&mut out)?;
    let truncated = out.len() > LIMIT;
    if truncated {
        out.truncate(LIMIT);
        io::copy(&mut stream, &mut io::sink())?;
    }
    let mut text = String::from_utf8_lossy(&out).into_owned();
    if truncated {
        text.push_str("\nOutput truncated.");
    }
    Ok(text)
}
pub fn serve_harness_tools_with(
    mut resident: impl FnMut(&Path, &str, Uuid, Uuid, &str, &Value) -> io::Result<Value>,
) -> crate::EngineResult<()> {
    let ctx: ToolServer =
        serde_json::from_str(&env::var(ENV).map_err(|_| invalid("Missing Engine tool context."))?)?;
    if ctx.host != env::current_exe()?.canonicalize()? || !fs::metadata(&ctx.root)?.is_dir() {
        return Err(invalid("Invalid Engine tool context.").into());
    }
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut output = io::stdout().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if !super::process::read_turn_line(&mut input, &mut line)? {
            break;
        }
        let parsed = serde_json::from_slice::<Value>(&line);
        let response = match parsed {
            Err(_) => {
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Invalid JSON"}})
            }
            Ok(v) => {
                let Some(id) = v.get("id") else { continue };
                let params = &v["params"];
                let result = match v["method"].as_str() {
                    Some("initialize") => {
                        let requested = params["protocolVersion"].as_str().unwrap_or("");
                        let version = match requested {
                            "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25" => requested,
                            _ => "2025-11-25",
                        };
                        Ok(json!({
                            "protocolVersion": version,
                            "serverInfo": {
                                "name": "amplefile",
                                "version": amplefile_core::identity::VERSION
                            },
                            "capabilities": {
                                "tools": {}
                            }
                        }))
                    }
                    Some("tools/list") => Ok(json!({"tools":ctx.catalog()})),
                    Some("tools/call") => {
                        let name = params["name"].as_str().unwrap_or("");
                        ctx.forward(name, &params["arguments"], &mut resident)
                    }
                    .or_else(|e| {
                        Ok(json!({"content":[{"type":"text","text":e.to_string()}],"isError":true}))
                    }),
                    Some("ping") => Ok(json!({})),
                    _ => Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "Unknown MCP method.",
                    )),
                };
                match result {
                    Ok(r) => json!({"jsonrpc":"2.0","id":id,"result":r}),
                    Err(e) => {
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":e.to_string()}})
                    }
                }
            }
        };
        serde_json::to_writer(&mut output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod release_job_contract {
    use super::*;

    #[test]
    fn job_start_schema_and_description_match_the_release() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../tests/fixtures/linux-0.4.1-turn-context.json"
        ))
        .unwrap();
        let job = ToolServer::resident_spec(true, "job_start").unwrap();
        for field in ["description", "inputSchema"] {
            assert_eq!(job[field], fixture["outputs"]["jobStart"][field]);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod mac_window_tools {
    use super::*;
    use crate::Harness;

    #[test]
    fn every_adapter_forwards_window_images_and_a_single_call_id() -> crate::EngineResult<()> {
        for harness in Harness::ALL {
            let server = ToolServer {
                host: PathBuf::new(),
                root: PathBuf::new(),
                token: String::new(),
                task: Uuid::new_v4(),
                folder: Some("fixture".to_owned()),
                harness,
                chat: String::new(),
            };
            let catalog = server.catalog();
            let observe = catalog.iter().find(|t| t["name"] == "observe_ui").unwrap();
            let schema = &observe["inputSchema"];
            assert!(
                schema["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("amplefileCall"))
            );
            assert!(
                schema["properties"]["mode"]["enum"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("visual"))
            );

            assert_eq!(
                schema["properties"]["amplefileCall"]["description"],
                crate::harness_tool::call_guide(server.task)
            );
            let call = format!("{}00000a", crate::harness_tool::call_prefix(server.task));
            let id = crate::harness_tool::call_id(server.task, &call)?;
            let args = json!({"root":"@r1","mode":"visual"});
            if harness == Harness::Antigravity {
                let search = server.execute(
                    "tool_search",
                    &json!({"query":"observe_ui"}),
                    id,
                    |_, _| unreachable!(),
                )?;
                let discovered = &search["structuredContent"]["tools"][0]["inputSchema"];
                assert_eq!(
                    discovered,
                    &ToolServer::resident_spec(true, "observe_ui").unwrap()["inputSchema"]
                );
                crate::tool_catalog::validate(discovered, &args)?;
            }
            let expected = json!({
                "content":[{"type":"text","text":"Window"},{"type":"image","mimeType":"image/png","data":"aW1hZ2U="}],
                "structuredContent":{"stateId":"state-window"}
            });
            for (tool, mut input) in [
                ("observe_ui", args.clone()),
                ("tool_call", json!({"name":"observe_ui","arguments":args})),
            ] {
                input["amplefileCall"] = json!(call);
                let response =
                    server.forward(tool, &input, &mut |_, _, task, received, name, params| {
                        assert_eq!(task, server.task);
                        assert_eq!(received, id);
                        server
                            .execute(name, params, received, |name, params| {
                                assert_eq!(name, "observe_ui");
                                assert_eq!(params, &args);
                                Ok(expected.clone())
                            })
                            .map_err(io::Error::from)
                    })?;
                assert_eq!(response, expected);
            }
        }
        Ok(())
    }
}
