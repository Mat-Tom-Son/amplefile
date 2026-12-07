//! Named AmpleFile tools for external agents. The context is pinned by the
//! Engine. Every mutation uses the same installed product CLI and act receipt
//! as the desktop, with explicit scope and request identity.
use crate::{TurnRecord, Uuid, invalid};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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
    task: Uuid,
    folder: Option<String>,
    #[serde(default)]
    chat: String,
}
impl ToolServer {
    pub fn for_turn(root: &Path, r: &TurnRecord) -> Option<Self> {
        r.request_id.as_ref()?;
        let exe = env::current_exe().ok()?;
        let dir = exe.parent()?;
        let host = dir.join("amplefile-engine").canonicalize().ok()?;
        let cli = dir.join("amplefile").canonicalize().ok()?;
        if host.parent() != Some(dir) || cli.parent() != Some(dir) {
            return None;
        }
        Some(Self {
            host,
            root: root.into(),
            task: r.request.id,
            folder: r.connected_folder_id.clone(),
            chat: r.request.chat_id.clone(),
        })
    }
    pub fn context(&self) -> io::Result<String> {
        Ok(serde_json::to_string(self)?)
    }
    pub fn mcp(&self) -> io::Result<Value> {
        Ok(json!({"command":self.host,"args":["--harness-tools"],"env":{ENV:self.context()?}}))
    }
    pub fn acp(&self) -> io::Result<Value> {
        Ok(
            json!({"name":"amplefile","command":self.host,"args":["--harness-tools"],"env":[{"name":ENV,"value":self.context()?}]}),
        )
    }
    pub fn catalog(&self) -> Vec<Value> {
        let text = json!({"type":"string","minLength":1});
        let strings = json!({"type":"array","items":text});
        let tool = |name: &str, description: &str, properties: Value, required: &[&str]| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"additionalProperties":false,"required":required}});
        let mut list = vec![
            tool(
                "checklist",
                "Save this request's ordered checklist. Send every item, or an empty list to clear it.",
                json!({"items":{"type":"array","maxItems":200,"items":{"type":"object","properties":{"text":text,"status":{"enum":["todo","doing","done"]}},"required":["text","status"],"additionalProperties":false}}}),
                &["items"],
            ),
            tool(
                "job_start",
                "Start a background shell command owned by this task. The job continues when the turn ends.",
                json!({"command":text,"name":text,"cwd":text,"timeout":{"type":"integer","minimum":1},"wait":{"type":"integer","minimum":0,"maximum":600},"until":text,"interactive":{"type":"boolean"},"service":{"type":"boolean"}}),
                &["command"],
            ),
            tool(
                "job_output",
                "Read the end of a background job's output or a page of lines. Omit job to list this Chat's jobs.",
                json!({"job":text,"offset":{"type":"integer","minimum":1},"limit":{"type":"integer","minimum":1,"maximum":2000},"wait":{"type":"integer","minimum":0,"maximum":600},"until":text}),
                &[],
            ),
            tool(
                "job_input",
                "Send input or EOF to a terminal job in this Chat.",
                json!({"job":text,"text":{"type":"string"},"eof":{"type":"boolean"}}),
                &["job", "text"],
            ),
            tool(
                "job_stop",
                "Stop the background job and drain its process group.",
                json!({"job":text}),
                &["job"],
            ),
            tool(
                "chat_ask",
                "Ask a question on this task. A recorded answer continues the same request.",
                json!({"question":text,"options":strings,"to":{"enum":["person","parent"]}}),
                &["question"],
            ),
            tool(
                "chat_answer",
                "Deliver one answer to a question addressed to this Chat.",
                json!({"question":text,"answer":text}),
                &["question", "answer"],
            ),
            tool(
                "chat_children",
                "Read the requests handed off by this task.",
                json!({}),
                &[],
            ),
            tool(
                "chat_report",
                "Release a result for this task. Include only the data and file paths you choose to share.",
                json!({"summary":text,"outcome":{"enum":["succeeded","partial","failed"]},"data":{},"files":strings}),
                &["summary", "outcome"],
            ),
            tool(
                "chat_handoff",
                "Assign a task to a named Connected Folder's Worker, linked to your current task.",
                json!({"connectedFolder":text,"message":text,"conversation":text}),
                &["connectedFolder", "message"],
            ),
        ];
        if self.folder.is_some() {
            list.extend([
                tool("worktree","Manage a detached Git working copy of this Connected Folder. Archiving keeps the copy's files.",json!({"action":{"enum":["list","create","archive","restore"]},"ref":text,"id":text}),&["action"]),
                tool("folder_context","Read the identity and context of this Connected Folder.",json!({}),&[]),
                tool("folder_search","Search names and file contents in this Connected Folder.",json!({"query":text,"path":text,"cursor":text,"limit":{"type":"integer","minimum":1,"maximum":250}}),&["query"]),
            ]);
        } else {
            list.push(tool(
                "connected_folders",
                "List the registered Connected Folders for delegation.",
                json!({}),
                &[],
            ));
        }
        list
    }
    fn arguments(&self, name: &str, input: &Value, id: &Value) -> io::Result<Vec<String>> {
        let spec = self
            .catalog()
            .into_iter()
            .find(|t| t["name"] == name)
            .ok_or_else(|| invalid("Unknown tool for this owner."))?;
        let props = spec["inputSchema"]["properties"].as_object().unwrap();
        let data = input
            .as_object()
            .ok_or_else(|| invalid("Expected tool arguments."))?;
        if data.keys().any(|k| !props.contains_key(k))
            || spec["inputSchema"]["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| !data.contains_key(f.as_str().unwrap()))
        {
            return Err(invalid("Invalid arguments for this tool."));
        }
        let group = if self.folder.is_some() {
            "chat"
        } else {
            "agent"
        };
        let mut args: Vec<String> = match name {
            "checklist" => vec!["requests".into(), "checklist".into()],
            "worktree" => vec!["worktrees".into(), "manage".into()],
            "job_output" if data.get("job").is_none() => vec![
                "jobs".into(),
                "list".into(),
                "--conversation".into(),
                self.chat.clone(),
            ],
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
                | "job_start"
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
                | "job_start"
                | "job_stop"
        ) {
            let digest = Sha256::digest(serde_json::to_vec(&json!([self.task, id, name, data]))?);
            let mut bytes = [0; 16];
            bytes.copy_from_slice(&digest[..16]);
            bytes[6] = bytes[6] & 15 | 0x40;
            bytes[8] = bytes[8] & 63 | 0x80;
            args.extend(["--request-id".into(), Uuid::from_bytes(bytes).to_string()]);
        }
        if name == "job_stop" {
            args.extend(["--parent-task".into(), self.task.to_string()]);
        }
        for (key, val) in data {
            if name == "job_start" && matches!(key.as_str(), "wait" | "until") {
                continue;
            }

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
    fn invoke(&self, name: &str, args: &Value, id: &Value) -> io::Result<Value> {
        let cli = env::current_exe()?
            .parent()
            .ok_or_else(|| invalid("Missing product CLI directory."))?
            .join("amplefile");
        let mut child = Command::new(cli)
            .args(self.arguments(name, args, id)?)
            .env("AMPLEFILE_CLI_STATE_DIR", &self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Both pipes must be drained even after retaining the maximum visible result.
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (stdout, stderr) = std::thread::scope(|scope| {
            let err = scope.spawn(move || bounded_output(stderr));
            let out = bounded_output(stdout);
            (
                out,
                err.join()
                    .unwrap_or_else(|_| Err(io::Error::other("Error reading tool diagnostics."))),
            )
        });
        let success = child.wait()?.success();
        let stdout = stdout?;
        let text = if stdout.is_empty() { stderr? } else { stdout };
        if name == "job_start" && success {
            let data: Value = serde_json::from_str(&text)?;
            let job = data["data"]["job"]["jobId"]
                .as_str()
                .ok_or_else(|| invalid("The CLI did not return a job id."))?;
            let mut follow = json!({"job":job,"wait":args["wait"].as_u64().unwrap_or(3)});
            if let Some(pattern) = args.get("until") {
                follow["until"] = pattern.clone();
            }
            return self.invoke("job_output", &follow, id);
        }
        Ok(json!({"content":[{"type":"text","text":text}],"isError":!success}))
    }
}
fn bounded_output(mut stream: impl Read) -> io::Result<String> {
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
pub fn serve_harness_tools() -> io::Result<()> {
    let ctx: ToolServer =
        serde_json::from_str(&env::var(ENV).map_err(|_| invalid("Missing Engine tool context."))?)?;
    if ctx.host != env::current_exe()?.canonicalize()? || !fs::metadata(&ctx.root)?.is_dir() {
        return Err(invalid("Invalid Engine tool context."));
    }
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut output = io::stdout().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if !super::process::read_line(&mut input, &mut line)? {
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
                let result=match v["method"].as_str(){
                    Some("initialize")=>{let requested=params["protocolVersion"].as_str().unwrap_or("");let version=match requested{"2024-11-05"|"2025-03-26"|"2025-06-18"|"2025-11-25"=>requested,_=>"2025-11-25"};Ok(json!({"protocolVersion":version,"serverInfo":{"name":"amplefile","version":env!("CARGO_PKG_VERSION")},"capabilities":{"tools":{}}}))}
                    Some("tools/list")=>Ok(json!({"tools":ctx.catalog()})),
                    Some("tools/call")=>ctx.invoke(params["name"].as_str().unwrap_or(""),params.get("arguments").unwrap_or(&json!({})),id).or_else(|e|Ok(json!({"content":[{"type":"text","text":e.to_string()}],"isError":true}))),
                    Some("ping")=>Ok(json!({})),
                    _=>Err(io::Error::new(io::ErrorKind::Unsupported,"Unknown MCP method.")),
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
