use crate::{
    TurnRecord,
    process::{self, Sink, Wire},
};
use serde_json::{Value, json};
use std::{
    io,
    time::{Duration, Instant},
};

fn field<'a>(v: &'a Value, key: &str) -> crate::EngineResult<&'a str> {
    v[key]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("The harness did not supply {key}."),
            )
        })
        .map_err(Into::into)
}
use crate::turn_failure::{self, harness as fail};

pub fn codex_init(wire: &mut Wire) -> crate::EngineResult<Value> {
    codex_initialize(wire, false)
}

fn codex_initialize(wire: &mut Wire, experimental: bool) -> crate::EngineResult<Value> {
    let info = wire.call("initialize", json!({
        "clientInfo": {"name": "amplefile", "title": "AmpleFile", "version": amplefile_core::identity::VERSION},
        "capabilities": {"experimentalApi": experimental}
    }))?;
    wire.send(json!({"method":"initialized","params":{}}))?;
    Ok(info)
}
pub fn codex(
    wire: &mut Wire,
    sink: &mut Sink<'_>,
    record: &TurnRecord,
    standing: &str,
    pictures: &[crate::attachments::Picture],
    amplefile_tools: bool,
) -> crate::EngineResult<()> {
    // Codex gates its granular approval policy behind this capability.
    codex_initialize(wire, true)?;
    let mut params = json!({"cwd":record.request.cwd});
    if !standing.is_empty() {
        params["developerInstructions"] = json!(standing);
    }
    if let Some(model) = &record.request.model {
        params["model"] = json!(model);
    }
    let thread = if let Some(id) = &record.session_id {
        params["threadId"] = json!(id);
        wire.call("thread/resume", params)?
    } else {
        wire.call("thread/start", params)?
    };
    let thread_id = field(&thread["thread"], "id")?;
    sink.session(thread_id)?;
    wire.session(thread_id);
    if record.compaction {
        let request = wire.request("thread/compact/start", json!({"threadId":thread_id}))?;
        let mut ack = false;
        let mut boundary = false;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let event = wire.next((!ack).then_some(deadline))?;
            if event["id"].as_u64() == Some(request) && event.get("method").is_none() {
                process::result(&event)?;
                ack = true;
                if boundary {
                    return Ok(());
                }
                continue;
            }
            wire.decline_server_request(&event)?;
            if event["params"]["threadId"] != thread_id {
                continue;
            }
            if event["method"] == "thread/compacted"
                || (event["method"] == "item/completed"
                    && event["params"]["item"]["type"] == "contextCompaction")
            {
                boundary = true;
                if ack {
                    return Ok(());
                }
            }
            if event["method"] == "turn/completed"
                && event["params"]["turn"]["status"] != "completed"
            {
                return Err(turn_failure::codex(
                    &event["params"]["turn"]["error"],
                    record.request.model.as_deref(),
                    "Codex could not compact the Chat.",
                )
                .into());
            }
        }
    }
    // The released adapter applies the effective policy to every model turn,
    // including resumed sessions and turns started by a parent Worker.
    let mut turn = json!({
        "threadId": thread_id,
        "input": [{"type": "text", "text": record.request.prompt}],
        "approvalPolicy": {"granular": {
            "mcp_elicitations": true,
            "request_permissions": false,
            "rules": false,
            "sandbox_approval": false,
            "skill_approval": false
        }},
        "approvalsReviewer": "user",
        "sandboxPolicy": {"type": "dangerFullAccess"}
    });
    let input = turn["input"]
        .as_array_mut()
        .ok_or_else(|| io::Error::other("Codex turn input must be an array."))?;
    for p in pictures {
        input.push(json!({"type":"image","url":format!("data:{};base64,{}",p.media,p.data)}));
    }
    if let Some(effort) = &record.thinking {
        turn["effort"] = json!(effort);
    }
    let dispatch = wire.request("turn/start", turn)?;
    // A fast harness can send deltas or a completion before it acknowledges turn/start.
    let mut pending = Vec::new();
    let mut pending_bytes = 0;
    let deadline = Instant::now() + Duration::from_secs(30);
    let turn_id = loop {
        let event = wire.next(Some(deadline))?;
        if event.get("method").is_none() && event["id"].as_u64() == Some(dispatch) {
            let response = process::result(&event)?;
            break field(&response["turn"], "id")?.to_owned();
        }
        wire.handle_server_request(&event)?;
        if event.get("id").is_none() && event["params"]["threadId"] == thread_id {
            pending_bytes += event.to_string().len();
            if pending_bytes > process::MAX_REPLY || pending.len() >= 1024 {
                return Err(crate::EngineError::failure(
                    "Too many events arrived before turn admission.",
                ));
            }
            pending.push(event);
        }
    };
    wire.steering(crate::Harness::Codex, thread_id, &turn_id)?;
    wire.set_cancel(json!({"id":99999,"method":"turn/interrupt","params":{"threadId":thread_id,"turnId":turn_id}}));
    let mut pending = pending.into_iter();
    let mut children = vec![];
    let mut messages = CodexMessages::default();
    let mut usage = crate::usage::CodexUsage::default();
    let mut model = thread["model"]
        .as_str()
        .or(record.request.model.as_deref())
        .map(str::to_owned);
    loop {
        let event = match pending.next() {
            Some(v) => v,
            None => wire.next(None)?,
        };
        if matches!(
            event["method"].as_str(),
            Some(
                "thread/started"
                    | "item/started"
                    | "item/completed"
                    | "turn/started"
                    | "turn/completed"
            )
        ) {
            let previous = children.clone();
            crate::native_children::codex(&mut children, thread_id, &event);
            if previous != children {
                sink.save_native_children(&children, previous.is_empty())?;
            }
        }
        let params = &event["params"];
        if amplefile_tools && codex_amplefile_approval(&event, thread_id, &turn_id) {
            wire.send(json!({"id":event["id"],"result":{"action":"accept","content":{}}}))?;
            continue;
        }
        if let Some(child) = children.iter().find(|c| {
            params["threadId"] == c.id
                && c.ended.is_none()
                && c.provider_turn
                    .as_deref()
                    .is_some_and(|id| params["turnId"] == id)
        }) && wire.scoped_interaction(&event, Some(&child.id))?
        {
            continue;
        }
        wire.handle_server_request(&event)?;
        let params = &event["params"];
        if params["threadId"] != thread_id
            || (params["turnId"].is_string() && params["turnId"] != turn_id)
        {
            continue;
        }
        match event["method"].as_str() {
            Some("thread/tokenUsage/updated") if params["turnId"] == turn_id => {
                let meter = &params["tokenUsage"];
                sink.context_usage(
                    meter["last"]["totalTokens"].as_u64(),
                    meter["modelContextWindow"].as_u64(),
                )?;
                usage.observe(meter)
            }
            Some("model/rerouted") if params["turnId"] == turn_id => {
                if let Some(to) = params["toModel"].as_str() {
                    model = Some(to.to_owned());
                }
            }
            Some("item/agentMessage/delta") if params["turnId"] == turn_id => {
                sink.finish_thought()?;
                let id = field(params, "itemId")?;
                let text = params["delta"].as_str().unwrap_or_default();
                messages.update(id, text, None, sink)?;
            }
            Some("item/reasoning/summaryTextDelta") if params["turnId"] == turn_id => {
                sink.thought(params["delta"].as_str().unwrap_or_default())?;
            }
            Some("item/started" | "item/completed")
                if params["turnId"] == turn_id && params["item"]["type"] == "reasoning" =>
            {
                if event["method"] == "item/started" {
                    sink.thought("")?;
                } else {
                    sink.finish_thought()?;
                }
            }
            Some("item/completed")
                if params["turnId"] == turn_id && params["item"]["type"] == "agentMessage" =>
            {
                let item = &params["item"];
                messages.update(
                    field(item, "id")?,
                    item["text"].as_str().unwrap_or_default(),
                    Some(item["phase"].as_str().unwrap_or_default()),
                    sink,
                )?;
            }
            Some(m @ ("item/started" | "item/completed")) if params["turnId"] == turn_id => {
                let item = &params["item"];
                if let (Some(id), Some(kind)) = (item["id"].as_str(), item["type"].as_str())
                    && matches!(
                        kind,
                        "commandExecution"
                            | "fileChange"
                            | "mcpToolCall"
                            | "dynamicToolCall"
                            | "webSearch"
                            | "imageGeneration"
                    )
                {
                    let label = if kind == "imageGeneration"
                        || kind == "mcpToolCall"
                            && item["server"] == "image_gen"
                            && item["tool"] == "imagegen"
                    {
                        "generate_image"
                    } else {
                        item["tool"].as_str().unwrap_or(kind)
                    };
                    if kind == "mcpToolCall" && item["server"] == "amplefile" {
                        sink.bind_picture_call(id, label, &item["arguments"])?;
                        sink.bind_picture_result(id, &item["result"])?;
                    }
                    let status = if m == "item/started" {
                        "running"
                    } else if item["status"] == "failed"
                        || item["error"].is_object()
                        || (kind == "commandExecution"
                            && item["exitCode"].as_i64().is_some_and(|code| code != 0))
                    {
                        "failed"
                    } else {
                        "succeeded"
                    };
                    if kind == "fileChange" {
                        sink.files.add(
                            id,
                            item["changes"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter(|c| c["kind"]["type"] != "delete")
                                .filter_map(|c| c["path"].as_str()),
                        );
                    }
                    let diff = item["changes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|change| change["diff"].as_str())
                        .map(|diff| diff.chars().take(8192).collect::<String>())
                        .take(8)
                        .collect::<Vec<_>>()
                        .join("\n");
                    let detail = item["command"]
                        .as_str()
                        .or_else(|| (!diff.is_empty()).then_some(diff.as_str()));
                    sink.tool_paths(
                        id,
                        label,
                        status,
                        detail,
                        item["changes"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|change| change["kind"]["type"] != "delete")
                            .filter_map(|change| change["path"].as_str()),
                        item["durationMs"].as_u64(),
                    )?;
                    if kind == "imageGeneration"
                        && status == "succeeded"
                        && let Err(e) = sink.codex_image(id, item)
                    {
                        eprintln!("Could not keep the generated picture: {e}");
                    }
                }
            }
            Some("turn/completed") if params["turn"]["id"] == turn_id => {
                sink.finish_thought()?;
                return if params["turn"]["status"] == "completed" {
                    if let Some(segments) = messages.segments() {
                        sink.reply_segments(segments)?;
                    }
                    sink.usage(usage.finish(model.as_deref()))
                } else {
                    Err(turn_failure::codex(
                        &params["turn"]["error"],
                        model.as_deref(),
                        "Codex did not complete the turn.",
                    )
                    .into())
                };
            }
            _ => {}
        }
    }
}

fn codex_amplefile_approval(event: &Value, thread: &str, turn: &str) -> bool {
    let params = &event["params"];
    // Codex also uses elicitation for arbitrary forms and OAuth. This is the
    // one-call grant for our own turn-scoped MCP server, which still checks
    // the active turn, tool arguments, and receipt before admitting an act.
    event["method"] == "mcpServer/elicitation/request"
        && (event["id"].is_string() || event["id"].is_number())
        && params["threadId"] == thread
        && (params["turnId"].is_null() || params["turnId"] == turn)
        && params["serverName"] == "amplefile"
        && params["mode"] == "form"
        && params["_meta"]["codex_approval_kind"] == "mcp_tool_call"
}

#[cfg(test)]
#[test]
fn codex_grants_only_the_active_chats_amplefile_tool_call() {
    let event = json!({
        "id": "mcp_tool_call_approval_fixture",
        "method": "mcpServer/elicitation/request",
        "params": {
            "threadId": "chat",
            "turnId": "turn",
            "serverName": "amplefile",
            "mode": "form",
            "_meta": {"codex_approval_kind": "mcp_tool_call", "persist": ["session", "always"]}
        }
    });
    assert!(codex_amplefile_approval(&event, "chat", "turn"));
    for (path, value) in [
        ("/params/threadId", json!("foreign-chat")),
        ("/params/turnId", json!("old-turn")),
        ("/params/serverName", json!("other-server")),
        ("/params/mode", json!("url")),
        ("/params/_meta/codex_approval_kind", Value::Null),
        ("/id", Value::Null),
    ] {
        let mut foreign = event.clone();
        *foreign.pointer_mut(path).unwrap() = value;
        assert!(
            !codex_amplefile_approval(&foreign, "chat", "turn"),
            "{path}"
        );
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum ReplyKind {
    Progress,
    Final,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct ReplySegment {
    kind: ReplyKind,
    start: usize,
    end: usize,
    pub(crate) order: usize,
}

struct CodexMessage {
    id: String,
    text: String,
    kind: Option<ReplyKind>,
    before_tool: usize,
}

#[derive(Default)]
struct CodexMessages {
    items: Vec<CodexMessage>,
    size: usize,
}
impl CodexMessages {
    // The portable presentation uses UTF-16 offsets into the unchanged reply.
    // Never infer phases from paragraph breaks or omit unclassified messages.
    fn segments(&self) -> Option<Vec<ReplySegment>> {
        if !(2..=256).contains(&self.items.len()) {
            return None;
        }
        let mut start = 0;
        let mut result = Vec::with_capacity(self.items.len());
        for (index, item) in self.items.iter().enumerate() {
            let kind = item.kind.clone()?;
            if (kind == ReplyKind::Final) != (index + 1 == self.items.len())
                || item.text.trim().is_empty()
            {
                return None;
            }
            let end = start + item.text.encode_utf16().count();
            result.push(ReplySegment {
                kind,
                start,
                end,
                order: item.before_tool + index,
            });
            start = end + 2;
        }
        Some(result)
    }

    fn update(
        &mut self,
        id: &str,
        text: &str,
        completed_phase: Option<&str>,
        sink: &mut Sink<'_>,
    ) -> crate::EngineResult<()> {
        let index = self.items.iter().position(|item| item.id == id);
        let new = index.is_none();
        if new {
            if self.items.len() >= 2048 || id.len() > 1024 {
                return Err(crate::EngineError::failure(
                    "Codex sent too many message items.",
                ));
            }
            self.items.push(CodexMessage {
                id: id.to_owned(),
                text: String::new(),
                kind: None,
                before_tool: sink.tool_count(),
            });
        }
        let idx = index.unwrap_or(self.items.len() - 1);
        let last = idx + 1 == self.items.len();
        let replace = completed_phase.is_some();
        self.items[idx].kind = match completed_phase {
            Some("commentary") => Some(ReplyKind::Progress),
            Some("final_answer" | "finalAnswer") => Some(ReplyKind::Final),
            _ => None,
        };
        let previous = &mut self.items[idx].text;
        if replace && previous == text {
            return Ok(());
        }
        self.size = self
            .size
            .saturating_sub(if replace { previous.len() } else { 0 })
            + text.len();
        if self.size > process::MAX_REPLY {
            return Err(crate::EngineError::failure("The reply exceeds 8 MiB."));
        }
        if replace {
            previous.clear();
        }
        previous.push_str(text);
        if !replace && last {
            if new && idx > 0 {
                sink.append("\n\n")?;
            }
            return sink.append(text);
        }
        let all = self
            .items
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        sink.replace(&all)
    }
}

// Keep completed assistant text followed by a tool call, never thought or
// tool-result data. Claude and Pi supply a separate last answer. ACP streams it.
#[derive(Default)]
struct ToolProgress {
    pending: String,
    parts: Vec<(String, usize)>,
    bytes: usize,
    overflow: bool,
}

impl ToolProgress {
    fn text(&mut self, block: &Value) {
        if block["type"] == "text"
            && let Some(text) = block["text"].as_str()
        {
            if self.overflow
                || self.parts.len() >= 255
                || self.bytes + text.len() > process::MAX_REPLY
            {
                self.overflow = true;
                return;
            }
            self.bytes += text.len();
            self.pending.push_str(text);
        }
    }

    fn before_tool(&mut self, sink: &Sink<'_>) {
        let text = std::mem::take(&mut self.pending);
        if !self.overflow && !text.trim().is_empty() {
            self.parts.push((text, sink.tool_count()));
        }
    }

    fn finish_stream(&mut self, sink: &mut Sink<'_>) -> crate::EngineResult<()> {
        // Keep the original stream if we can't describe all of it.
        if self.parts.is_empty()
            || self.pending.trim().is_empty()
            || self.overflow
            || self.bytes + self.parts.len() * 2 > process::MAX_REPLY
        {
            return Ok(());
        }
        let answer = std::mem::take(&mut self.pending);
        self.finish(sink, answer.trim_start_matches(['\r', '\n']))
    }

    fn finish(&mut self, sink: &mut Sink<'_>, answer: &str) -> crate::EngineResult<()> {
        let Self {
            parts, overflow, ..
        } = std::mem::take(self);
        if overflow || parts.is_empty() || answer.trim().is_empty() {
            return sink.replace(answer);
        }
        let mut body = String::new();
        let mut segments = Vec::new();
        let mut start = 0;
        for (text, before_tool) in parts {
            let text = text.trim_end_matches(['\r', '\n']);
            if body.len() + text.len() + 2 + answer.len() > process::MAX_REPLY {
                return sink.replace(answer);
            }
            let end = start + text.encode_utf16().count();
            segments.push(ReplySegment {
                start,
                end,
                order: before_tool + segments.len(),
                kind: ReplyKind::Progress,
            });
            body.push_str(text);
            body.push_str("\n\n");
            start = end + 2;
        }
        if answer.starts_with(&body) || answer.trim() == body.trim() {
            return sink.replace(answer);
        }
        segments.push(ReplySegment {
            start,
            end: start + answer.encode_utf16().count(),
            order: sink.tool_count() + segments.len(),
            kind: ReplyKind::Final,
        });
        body.push_str(answer);
        sink.replace(&body)?;
        sink.reply_segments(segments)
    }
}

pub fn claude(
    wire: &mut Wire,
    sink: &mut Sink<'_>,
    record: &TurnRecord,
    pictures: &[crate::attachments::Picture],
) -> crate::EngineResult<()> {
    let content = if pictures.is_empty() {
        json!(record.request.prompt)
    } else {
        let mut parts = vec![json!({"type":"text","text":record.request.prompt})];
        parts.extend(pictures.iter().map(|p| {
            json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": p.media,
                    "data": p.data
                }
            })
        }));
        json!(parts)
    };
    wire.set_cancel(json!({"type":"control_request","request_id":"amplefile-stop","request":{"subtype":"interrupt"}}));
    let prompt_id = record.request.id.to_string();
    wire.send(json!({
        "type": "user",
        "uuid": prompt_id,
        "message": {
            "role": "user",
            "content": content
        },
        "parent_tool_use_id": null
    }))?;
    let mut children = vec![];
    let mut steerable = false;
    let mut session = record.session_id.clone();
    let mut held_deadline = None;
    let mut held_result: Option<Value> = None;
    let mut progress = ToolProgress::default();
    let mut last_context = None;
    let mut saw_output = false;
    let mut model = record.request.model.clone();
    let mut compacted = false;
    let mut background = crate::background_wait::Drain::default();
    loop {
        if held_deadline.is_some() && !wire.steer_pending() {
            held_deadline = None;
        }
        let (message, finalizing) = match background.next(wire, sink, held_deadline) {
            Ok(Some(v)) => (v, false),
            Ok(None) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::TimedOut && held_result.is_some() => {
                (held_result.take().ok_or(e)?, true)
            }
            Err(e) => return Err(e),
        };
        if let Some(completion) =
            crate::background_wait::observe(wire, crate::Harness::ClaudeCode, &message)
        {
            completion.record(sink, "")?;
        }
        if matches!(message["type"].as_str(), Some("user" | "assistant")) {
            let previous = children.clone();
            crate::native_children::claude(&mut children, &message);
            if previous != children {
                sink.save_native_children(&children, previous.is_empty())?;
            }
        }
        if !record.compaction
            && !steerable
            && let Some(s) = &session
            && crate::steering::Steering::accepted_claude_prompt(&message, &prompt_id)
        {
            wire.steering(crate::Harness::ClaudeCode, s, &prompt_id)?;
            steerable = true;
        }
        if record.compaction {
            if message["type"] == "control_request" {
                wire.decline_server_request(&message)?;
            }
            if message["type"] == "system" && message["subtype"] == "compact_boundary" {
                compacted = true;
            }
            if message["type"] == "result" {
                return if compacted && message["is_error"] != true {
                    Ok(())
                } else {
                    Err(crate::EngineError::failure(
                        "Claude did not confirm the compaction boundary.",
                    ))
                };
            }
            continue;
        }
        if matches!(message["type"].as_str(), Some("assistant" | "user"))
            && message["parent_tool_use_id"].is_null()
        {
            if message["type"] == "assistant"
                && let Some(m) = message["message"]["model"].as_str()
            {
                model = Some(m.to_owned());
                let u = &message["message"]["usage"];
                last_context = u["input_tokens"].as_u64().and_then(|mut n| {
                    for key in [
                        "cache_creation_input_tokens",
                        "cache_read_input_tokens",
                        "output_tokens",
                    ] {
                        n = n.checked_add(u[key].as_u64().unwrap_or(0))?;
                    }
                    Some(n)
                });
            }
            for part in message["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
            {
                match part["type"].as_str() {
                    Some("text") if message["type"] == "assistant" => progress.text(part),
                    Some("tool_use") => {
                        progress.before_tool(sink);
                        let id = part["id"].as_str().unwrap_or("");
                        let name = part["name"].as_str().unwrap_or("Tool");
                        sink.bind_picture_call(id, name, &part["input"])?;
                        if matches!(name, "Write" | "Edit" | "MultiEdit" | "NotebookEdit") {
                            sink.files.add(
                                id,
                                part["input"]["file_path"]
                                    .as_str()
                                    .or(part["input"]["notebook_path"].as_str())
                                    .into_iter(),
                            );
                        }
                        let detail = match name {
                            "Bash" => part["input"]["command"].as_str(),
                            "Read" | "Write" => part["input"]["file_path"].as_str(),
                            _ => None,
                        };
                        let path = match name {
                            "Read" | "Write" | "Edit" | "MultiEdit" => {
                                part["input"]["file_path"].as_str()
                            }
                            "NotebookEdit" => part["input"]["notebook_path"].as_str(),
                            _ => None,
                        };
                        sink.tool_paths(id, name, "running", detail, path.into_iter(), None)?;
                    }
                    Some("tool_result") => {
                        let id = part["tool_use_id"].as_str().unwrap_or("");
                        sink.bind_picture_result(id, part)?;
                        sink.tool(
                            id,
                            "",
                            if part["is_error"] == true {
                                "failed"
                            } else {
                                "succeeded"
                            },
                        )?;
                    }
                    _ => {}
                }
            }
        }
        match message["type"].as_str() {
            Some("system") if message["subtype"] == "init" => {
                let id = field(&message, "session_id")?;
                sink.session(id)?;
                session = Some(id.to_owned());
            }
            Some("stream_event") => {
                let e = &message["event"];
                if message["parent_tool_use_id"].is_null() {
                    match e["type"].as_str() {
                        Some("content_block_start")
                            if matches!(
                                e["content_block"]["type"].as_str(),
                                Some("thinking" | "redacted_thinking")
                            ) =>
                        {
                            sink.thought(
                                e["content_block"]["thinking"].as_str().unwrap_or_default(),
                            )?;
                        }
                        Some("content_block_delta") if e["delta"]["type"] == "thinking_delta" => {
                            sink.thought(e["delta"]["thinking"].as_str().unwrap_or_default())?;
                        }
                        Some("content_block_delta") if e["delta"]["type"] == "text_delta" => {
                            sink.finish_thought()?;
                            sink.append(e["delta"]["text"].as_str().unwrap_or_default())?;
                            saw_output = true;
                        }
                        Some("content_block_stop") => sink.finish_thought()?,
                        _ => {}
                    }
                }
            }
            Some("assistant") if !saw_output && message["parent_tool_use_id"].is_null() => {
                if let Some(parts) = message["message"]["content"].as_array() {
                    for part in parts {
                        if part["type"] == "text" {
                            sink.append(part["text"].as_str().unwrap_or_default())?;
                        }
                    }
                }
            }
            Some("result") => {
                sink.finish_thought()?;
                if let Some(model) = model.as_deref() {
                    sink.context_usage(
                        last_context,
                        message["modelUsage"][model]["contextWindow"].as_u64(),
                    )?;
                }
                if !finalizing && wire.claude_result_owed(&message) {
                    sink.claude_usage(&message, model.as_deref(), record.session_id.is_some())?;
                    held_result = Some(message);
                    held_deadline = Some(Instant::now() + Duration::from_secs(16));
                    continue;
                }
                if message["subtype"] != "success" || message["is_error"] == true {
                    return Err(
                        turn_failure::claude_result(&message["result"], model.as_deref()).into(),
                    );
                }
                if !finalizing {
                    sink.claude_usage(&message, model.as_deref(), record.session_id.is_some())?;
                }
                if let Some(text) = message["result"].as_str().filter(|text| !text.is_empty()) {
                    progress.finish(sink, text)?;
                }
                if let Some(id) = message["session_id"].as_str() {
                    sink.session(id)?;
                }
                if !background.hold(wire) {
                    return Ok(());
                }
            }
            Some("control_request")
                if message["parent_tool_use_id"]
                    .as_str()
                    .is_some_and(|id| children.iter().any(|c| c.id == id && c.ended.is_none()))
                    && wire
                        .scoped_interaction(&message, message["parent_tool_use_id"].as_str())? => {}
            Some("control_request")
                if message["parent_tool_use_id"].is_null() && wire.interaction(&message)? => {}
            Some("control_request") => wire.decline_server_request(&message)?,
            _ => {}
        }
    }
}

pub fn acp_init(wire: &mut Wire) -> crate::EngineResult<Value> {
    let info = wire.call(
        "initialize",
        json!({
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": {
                "name": "amplefile",
                "version": amplefile_core::identity::VERSION
            }
        }),
    )?;
    if info["protocolVersion"] != 1 {
        return Err(crate::EngineError::failure(
            "The agent does not support ACP version 1.",
        ));
    }
    Ok(info)
}
pub(super) fn authenticate_acp(
    wire: &mut Wire,
    info: &Value,
    h: crate::Harness,
) -> crate::EngineResult<()> {
    if h == crate::Harness::Antigravity
        && info["authMethods"]
            .as_array()
            .is_some_and(|m| m.iter().any(|v| v["id"] == "oauth-personal"))
    {
        // This subprocess is already attached to AmpleFile's file-only profile,
        // with external browser launch disabled. Only Settings may start OAuth.
        wire.call("authenticate", json!({"methodId":"oauth-personal"}))
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Sign in to Antigravity in AI Models.",
                )
            })?;
    }
    Ok(())
}
pub(super) fn select_acp_model(
    wire: &mut Wire,
    session: &str,
    settings: &Value,
    model: &str,
) -> crate::EngineResult<()> {
    if let Some(config) = settings["configOptions"].as_array().and_then(|list| {
        list.iter()
            .find(|v| v["category"] == "model" || v["id"] == "model")
    }) {
        wire.call(
            "session/set_config_option",
            json!({"sessionId":session,"configId":field(config,"id")?,"value":model}),
        )?;
    } else if settings.get("models").is_some_and(|v| !v.is_null()) {
        wire.call(
            "session/set_model",
            json!({"sessionId":session,"modelId":model}),
        )?;
    } else {
        return Err(crate::EngineError::failure(
            "This agent did not offer a model selector.",
        ));
    }
    Ok(())
}

pub fn acp(
    wire: &mut Wire,
    sink: &mut Sink<'_>,
    record: &TurnRecord,
    tools: Option<&crate::tool_server::ToolServer>,
    standing: &str,
    pictures: &[crate::attachments::Picture],
) -> crate::EngineResult<()> {
    let info = acp_init(wire)?;
    authenticate_acp(wire, &info, record.request.harness)?;
    let servers = tools
        .map(|t| t.acp())
        .transpose()?
        .into_iter()
        .collect::<Vec<_>>();
    let mut options = json!({"cwd":record.request.cwd,"mcpServers":servers});
    let system = record.request.harness == crate::Harness::Antigravity
        && info
            .pointer("/agentCapabilities/_meta/antigravity/systemPrompt/append")
            .is_some_and(|v| v == true);
    if system && !standing.is_empty() {
        options["_meta"] = json!({"antigravity":{"systemPrompt":{"append":standing}}});
    }
    let (session, settings) = if let Some(id) = &record.session_id {
        let method = if info
            .pointer("/agentCapabilities/sessionCapabilities/resume")
            .is_some_and(Value::is_object)
        {
            "session/resume"
        } else if info["agentCapabilities"]["loadSession"] == true {
            "session/load"
        } else {
            return Err(crate::EngineError::failure(
                "This agent cannot resume its saved Chat.",
            ));
        };
        let mut load = options;
        load["sessionId"] = json!(id);
        (id.clone(), wire.call(method, load)?)
    } else {
        let new = wire.call("session/new", options)?;
        (field(&new, "sessionId")?.to_owned(), new)
    };
    sink.session(&session)?;
    wire.session(&session);
    wire.record_acp_compaction()?;
    if let Some(model) = &record.request.model {
        select_acp_model(wire, &session, &settings, model)?;
    }
    if let Some(level) = &record.thinking {
        let option = settings["configOptions"]
            .as_array()
            .and_then(|opts| {
                opts.iter().find(|o| {
                    o["category"] == "thought_level" || o["id"] == "effort" || o["id"] == "thinking"
                })
            })
            .ok_or_else(|| io::Error::other("This agent did not offer a reasoning selector."))?;
        wire.call(
            "session/set_config_option",
            json!({"sessionId":session,"configId":field(option,"id")?,"value":level}),
        )?;
    }
    if record.compaction {
        wire.wait_for_acp_compact(&session)?;
        let request = wire.request(
            "session/prompt",
            json!({"sessionId":session,"prompt":[{"type":"text","text":"/compact"}]}),
        )?;
        wire.set_cancel(
            json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":session}}),
        );
        let result = loop {
            let event = wire.next(None)?;
            if event.get("method").is_none() && event["id"].as_u64() == Some(request) {
                break process::result(&event)?;
            }
            wire.handle_server_request(&event)?;
        };
        if result["stopReason"] != "end_turn" {
            return Err(fail(
                &result["stopReason"],
                "This harness did not complete compaction.",
            )
            .into());
        }
        if record.request.harness == crate::Harness::Copilot
            && let Err(error) = sink.remember_copilot_instructions(record, &session, "")
        {
            eprintln!("Could not reset Copilot's Chat instructions: {error}");
        }
        return Ok(());
    }
    let copilot = record.request.harness == crate::Harness::Copilot;
    let instructions_due = !copilot || sink.copilot_instructions_due(record, &session, standing);
    let prompt = if standing.is_empty() || system || !instructions_due {
        record.request.prompt.clone()
    } else if copilot {
        format!(
            "<amplefile_instructions>\n\nAmpleFile's standing instructions for this Chat. They hold for the whole Chat and are not part of the person's message.\n\n{standing}\n\n</amplefile_instructions>\n\n{}",
            record.request.prompt
        )
    } else {
        format!("{standing}\n\n{}", record.request.prompt)
    };
    let mut blocks = vec![json!({"type":"text","text":prompt})];
    if info["agentCapabilities"]["promptCapabilities"]["image"] == true {
        blocks.extend(
            pictures
                .iter()
                .map(|p| json!({"type":"image","mimeType":p.media,"data":p.data})),
        );
    }
    let id = wire.request(
        "session/prompt",
        json!({"sessionId":session,"prompt":blocks}),
    )?;
    wire.set_cancel(
        json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":session}}),
    );
    let supports_steer = record.request.harness == crate::Harness::Antigravity
        && info["agentInfo"]["version"]
            .as_str()
            .and_then(|s| semver::Version::parse(s.trim_start_matches('v')).ok())
            .is_some_and(|v| v >= semver::Version::new(1, 5, 0));
    if supports_steer {
        wire.steering(crate::Harness::Antigravity, &session, &id.to_string())?;
    }
    let mut children = vec![];
    let mut first = None;
    let mut progress = ToolProgress::default();
    let mut background = crate::background_wait::Drain::default();
    loop {
        let Some(event) = background.next(wire, sink, None)? else {
            return Ok(());
        };
        if event["method"] == "session/request_permission"
            && event["params"]["sessionId"] == session
            && let Some(request_id) = event.get("id")
            && let Some(option) = event["params"]["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|option| option["kind"] == "allow_once")
                .filter_map(|option| option["optionId"].as_str())
                .find(|id| !id.trim().is_empty())
        {
            // The active Chat has full access. Select a per-call grant only.
            wire.send(json!({"jsonrpc":"2.0","id":request_id,
                "result":{"outcome":{"outcome":"selected","optionId":option}}}))?;
        } else {
            wire.handle_server_request(&event)?;
        }
        if event.get("method").is_none()
            && let Some(reply_id) = event["id"].as_u64()
        {
            let terminal = if Some(reply_id) == wire.acp_steer_id() {
                let result = process::result(&event);
                let accepted = result.as_ref().is_ok_and(|r| r["stopReason"] == "end_turn");
                wire.settle_acp_steer(&event, !accepted && first.is_none())?;
                if accepted { Some(result) } else { first.take() }
            } else if reply_id == id {
                let result = turn_failure::acp_prompt(&event, record.request.model.as_deref());
                if wire.acp_steer_id().is_some() {
                    first = Some(result);
                    None
                } else {
                    Some(result)
                }
            } else {
                None
            };
            if let Some(result) = terminal {
                sink.finish_thought()?;
                let result = result?;
                if result["stopReason"] != "end_turn" {
                    return Err(fail(
                        &result["stopReason"],
                        "The agent did not complete the turn.",
                    )
                    .into());
                }
                if record.request.harness == crate::Harness::Antigravity {
                    let model=record.request.model.as_deref().or_else(||settings["models"]["currentModelId"].as_str()).or_else(||settings["configOptions"].as_array()?.iter().find(|v|v["id"]=="model" || v["category"]=="model")?["currentValue"].as_str());
                    sink.usage(crate::usage::antigravity(&result, model))?;
                }
                if !background.hold(wire) {
                    progress.finish_stream(sink)?;
                    if copilot
                        && instructions_due
                        && !standing.is_empty()
                        && let Err(error) =
                            sink.remember_copilot_instructions(record, &session, standing)
                    {
                        eprintln!("Could not remember Copilot's Chat instructions: {error}");
                    }
                    return Ok(());
                }
            }
        }
        if event["method"] == "session/update" && event["params"]["sessionId"] == session {
            let update = &event["params"]["update"];
            if update["sessionUpdate"] == "usage_update" {
                sink.context_usage(update["used"].as_u64(), update["size"].as_u64())?;
            }
            if matches!(
                update["sessionUpdate"].as_str(),
                Some("tool_call" | "tool_call_update")
            ) {
                if update["sessionUpdate"] == "tool_call" {
                    progress.before_tool(sink);
                }
                if record.request.harness == crate::Harness::Antigravity {
                    let previous = children.clone();
                    crate::native_children::antigravity(&mut children, update);
                    if previous != children {
                        sink.save_native_children(&children, previous.is_empty())?;
                    }
                }
                let status = match update["status"].as_str() {
                    Some("completed") => "succeeded",
                    Some("failed") => "failed",
                    _ => "running",
                };
                let call = update["toolCallId"].as_str().unwrap_or("");
                let title = update["title"].as_str().unwrap_or("");
                let tool = update["_meta"]["toolName"].as_str().unwrap_or(title);
                let locations = update["locations"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|location| location["path"].as_str());
                if update["kind"] == "edit" {
                    sink.files.add(call, locations.clone());
                }
                sink.bind_picture_call(call, tool, &update["rawInput"])?;
                sink.bind_picture_result(call, &update["rawOutput"])?;
                if record.request.harness == crate::Harness::Antigravity
                    && let Some(completion) =
                        crate::background_wait::observe(wire, crate::Harness::Antigravity, update)
                {
                    completion.record(sink, title)?;
                } else {
                    // Antigravity gives reads and edits the same "File …"
                    // title. Keep the structured operation and locations even
                    // when the final notification only contains the status.
                    let name = match update["kind"].as_str() {
                        Some("read") => "read",
                        Some("edit") => "edit",
                        Some("execute") => "command",
                        _ => title,
                    };
                    let detail = match update["kind"].as_str() {
                        Some("read" | "edit") => locations
                            .clone()
                            .next()
                            .or_else(|| update["rawInput"]["Path"].as_str()),
                        Some("execute") => update["rawInput"]["CommandLine"]
                            .as_str()
                            .or_else(|| update["rawInput"]["command"].as_str()),
                        _ => None,
                    };
                    sink.tool_paths(
                        call,
                        name,
                        status,
                        detail,
                        locations,
                        update["durationMs"].as_u64(),
                    )?;
                }
            }
            if update["sessionUpdate"] == "agent_message_chunk"
                && update["content"]["type"] == "text"
            {
                sink.finish_thought()?;
                progress.text(&update["content"]);
                sink.append(update["content"]["text"].as_str().unwrap_or_default())?;
            } else if update["sessionUpdate"] == "agent_thought_chunk" {
                sink.thought(update["content"]["text"].as_str().unwrap_or_default())?;
            }
        }
    }
}
pub fn pi(
    wire: &mut Wire,
    sink: &mut Sink<'_>,
    record: &TurnRecord,
    pictures: &[crate::attachments::Picture],
) -> crate::EngineResult<()> {
    if record.compaction {
        let extra = record
            .request
            .prompt
            .strip_prefix("/compact")
            .unwrap_or("")
            .trim();
        let mut cmd = json!({"type":"compact","id":"compact"});
        if !extra.is_empty() {
            cmd["customInstructions"] = extra.into();
        }
        wire.send(cmd)?;
        wire.set_cancel(json!({"type":"abort","id":"stop"}));
        loop {
            let v = wire.next(None)?;
            if v["type"] == "response" && v["id"] == "compact" {
                return if v["success"] == true {
                    Ok(())
                } else {
                    Err(fail(&v["error"], "Pi could not compact the Chat.").into())
                };
            }
        }
    }
    let mut call = json!({"id":"start","type":"prompt","message":record.request.prompt});
    if !pictures.is_empty() {
        call["images"] = json!(
            pictures
                .iter()
                .map(|p| json!({"type":"image","mimeType":p.media,"data":p.data}))
                .collect::<Vec<_>>()
        );
    }
    wire.send(call)?;
    wire.steering(crate::Harness::Pi, "", "")?;
    wire.set_cancel(json!({"id":"stop","type":"abort"}));
    let mut last_error = None;
    let mut usage = crate::usage::PiUsage::default();
    let mut progress = ToolProgress::default();
    loop {
        let event = wire.next(None)?;
        match event["type"].as_str() {
            Some("response") if event["success"] == false => {
                return Err(fail(&event["error"], "Pi rejected the request.").into());
            }
            Some("message_update") if event["assistantMessageEvent"]["type"] == "text_delta" => {
                sink.finish_thought()?;
                sink.append(
                    event["assistantMessageEvent"]["delta"]
                        .as_str()
                        .unwrap_or_default(),
                )?
            }
            Some("message_update") => {
                let update = &event["assistantMessageEvent"];
                match update["type"].as_str() {
                    Some("thinking_start") => sink.thought("")?,
                    Some("thinking_delta") => {
                        sink.thought(update["delta"].as_str().unwrap_or_default())?
                    }
                    Some("thinking_end") => sink.finish_thought()?,
                    _ => {}
                }
            }
            Some("message_end")
                if event["message"]["role"] == "assistant"
                    && !matches!(
                        event["message"]["stopReason"].as_str(),
                        Some("error" | "aborted")
                    ) =>
            {
                sink.context_usage(event["message"]["usage"]["totalTokens"].as_u64(), None)?;
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    progress.text(block);
                }
                usage.observe(&event["message"])
            }
            Some("message_end")
                if event["message"]["role"] == "assistant"
                    && (event["message"]["stopReason"] == "error"
                        || event["message"]["stopReason"] == "aborted") =>
            {
                last_error = Some(turn_failure::pi_message(
                    &event["message"],
                    record.request.model.as_deref(),
                ));
            }
            Some("agent_end") => {
                if let Some(last) = event["messages"]
                    .as_array()
                    .and_then(|list| list.iter().rev().find(|m| m["role"] == "assistant"))
                {
                    if last["stopReason"] == "error" || last["stopReason"] == "aborted" {
                        last_error = Some(turn_failure::pi_message(
                            last,
                            record.request.model.as_deref(),
                        ));
                        continue;
                    }
                    last_error = None;
                    if let Some(parts) = last["content"].as_array() {
                        let text = parts
                            .iter()
                            .filter(|m| m["type"] == "text")
                            .filter_map(|p| p["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !text.is_empty() {
                            progress.finish(sink, &text)?;
                        }
                    }
                }
            }
            Some("agent_settled") => {
                sink.finish_thought()?;
                if event["aborted"] == true {
                    return Err(crate::EngineError::with_kind(
                        io::ErrorKind::Interrupted,
                        "Pi aborted its run.",
                    ));
                }
                if let Some(error) = last_error {
                    return Err(error.into());
                }
                return sink.usage(usage.finish(record.request.model.as_deref()));
            }
            Some("tool_execution_start" | "tool_execution_end") => {
                let id = event["toolCallId"].as_str().unwrap_or("");
                let name = event["toolName"].as_str().unwrap_or("");
                sink.bind_picture_call(id, name, &event["args"])?;
                sink.bind_picture_result(id, &event["result"])?;
                let starting = event["type"] == "tool_execution_start";
                if starting {
                    progress.before_tool(sink);
                }
                if starting && matches!(name, "write" | "edit") {
                    sink.files
                        .add(id, event["args"]["path"].as_str().into_iter());
                }
                let detail = match name {
                    "bash" => event["args"]["command"].as_str(),
                    "edit" => event["result"]["details"]["diff"].as_str(),
                    "read" | "write" => event["args"]["path"].as_str(),
                    _ => None,
                };
                let path = matches!(name, "read" | "write" | "edit")
                    .then(|| event["args"]["path"].as_str())
                    .flatten();
                sink.tool_paths(
                    id,
                    name,
                    if starting {
                        "running"
                    } else if event["isError"] == true {
                        "failed"
                    } else {
                        "succeeded"
                    },
                    detail,
                    path.into_iter(),
                    None,
                )?;
            }
            Some("extension_ui_request") if wire.interaction(&event)? => {}
            Some("extension_ui_request") => {
                return Err(crate::EngineError::failure(
                    "Pi requested an Extension interaction this adapter cannot complete.",
                ));
            }
            _ => {}
        }
    }
}
