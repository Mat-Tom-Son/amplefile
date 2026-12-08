//! Provider child identities are local to one admitted turn. Only observed
//! spawn edges may associate later tool use or text with a child.
use crate::{ChildChat, TurnRecord, TurnStatus, Uuid, now};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildStep {
    pub id: String,
    pub title: String,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeChild {
    pub id: String,
    pub parent: Option<String>,
    pub title: String,
    pub prompt: String,
    pub model: Option<String>,
    #[serde(default)]
    pub provider_turn: Option<String>,
    pub status: String,
    pub started: u64,
    pub ended: Option<u64>,
    pub steps: Vec<ChildStep>,
}

pub fn local_id(turn: Uuid, id: &str) -> String {
    format!("native/{turn}/{id}")
}

impl NativeChild {
    pub fn summary(&self, r: &TurnRecord, folder: &str) -> ChildChat {
        let status = if r.interaction.is_some() && r.native_question.as_deref() == Some(&self.id) {
            "Question"
        } else if self.ended.is_none() && r.status.is_terminal() {
            match r.status {
                TurnStatus::Stopped => "Stopped",
                _ => "Interrupted",
            }
        } else {
            &self.status
        };
        ChildChat {
            folder: folder.into(),
            parent: self
                .parent
                .as_ref()
                .map_or_else(|| r.request.chat_id.clone(), |p| local_id(r.request.id, p)),
            chat: local_id(r.request.id, &self.id),
            title: self.title.clone(),
            harness: r.request.harness,
            model: self.model.clone().or_else(|| r.request.model.clone()),
            status: status.into(),
            started: self.started,
            ended: self.ended.or(r.ended_at_ms),
            native: Some((r.request.id, self.id.clone())),
            parent_task: Some(r.request.id),
        }
    }
    fn step(&mut self, id: &str, title: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        let step = ChildStep {
            id: id.chars().take(256).collect(),
            title: title.chars().take(90).collect(),
            text: text.chars().take(2048).collect(),
        };
        if let Some(old) = self.steps.iter_mut().find(|v| v.id == step.id) {
            *old = step
        } else if self.steps.len() < 48 {
            self.steps.push(step)
        } else if title == "Reply" || title == "Result" {
            self.steps.pop();
            self.steps.push(step)
        }
    }
    fn state(&mut self, status: &str) {
        if !status.is_empty() {
            self.status = status.into();
            if !matches!(status, "Working" | "Starting" | "Waiting" | "Question") {
                self.ended.get_or_insert_with(now);
            } else {
                self.ended = None;
            }
        }
    }
}
fn add(
    nodes: &mut Vec<NativeChild>,
    id: &str,
    parent: Option<&str>,
    title: &str,
    prompt: &str,
    model: Option<&str>,
) {
    if id.is_empty()
        || id.len() > 512
        || nodes.len() >= 32
        || parent == Some(id)
        || nodes.iter().any(|n| n.id == id)
    {
        return;
    }
    if parent.is_some_and(|p| !nodes.iter().any(|n| n.id == p)) {
        return;
    }
    nodes.push(NativeChild {
        id: id.into(),
        parent: parent.map(str::to_owned),
        title: if title.trim().is_empty() {
            "Subagent".into()
        } else {
            title.chars().take(100).collect()
        },
        prompt: prompt.chars().take(4096).collect(),
        model: model.map(|s| s.chars().take(200).collect()),
        provider_turn: None,
        status: "Working".into(),
        started: now(),
        ended: None,
        steps: vec![],
    })
}
pub(crate) fn codex(nodes: &mut Vec<NativeChild>, root: &str, event: &Value) {
    let p = &event["params"];
    let m = event["method"].as_str().unwrap_or("");
    let thread = p["threadId"].as_str().unwrap_or("");
    if m == "thread/started" {
        let t = &p["thread"];
        let source = &t["source"]["subAgent"]["thread_spawn"];
        if let (Some(id), Some(parent)) = (t["id"].as_str(), source["parent_thread_id"].as_str()) {
            add(
                nodes,
                id,
                (parent != root).then_some(parent),
                source["agent_nickname"].as_str().unwrap_or("Subagent"),
                "",
                None,
            );
        }
        return;
    }
    if thread != root && !nodes.iter().any(|n| n.id == thread) {
        return;
    }
    let item = &p["item"];
    if matches!(m, "item/started" | "item/completed") && item["type"] == "collabAgentToolCall" {
        let sender = item["senderThreadId"].as_str().unwrap_or(thread);
        if sender != thread {
            return;
        }
        if item["tool"] == "spawnAgent" {
            for id in item["receiverThreadIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let prompt = item["prompt"].as_str().unwrap_or("");
                add(
                    nodes,
                    id,
                    (thread != root).then_some(thread),
                    prompt,
                    prompt,
                    item["model"].as_str(),
                );
                if let Some(n) = nodes.iter_mut().find(|n| n.id == id && n.prompt.is_empty()) {
                    n.prompt = prompt.chars().take(4096).collect();
                    n.model = item["model"].as_str().map(str::to_owned);
                }
            }
        }
        if let Some(states) = item["agentsStates"].as_object() {
            for (id, state) in states {
                if let Some(n) = nodes.iter_mut().find(|n| &n.id == id) {
                    n.state(match state["status"].as_str() {
                        Some("pendingInit") => "Starting",
                        Some("running") => "Working",
                        Some("completed") => "Done",
                        Some("errored") => "Failed",
                        Some("interrupted") => "Interrupted",
                        Some("shutdown" | "notFound") if n.ended.is_none() => "Stopped",
                        _ => "",
                    });
                    if let Some(msg) = state["message"].as_str() {
                        n.step("result", "Result", msg)
                    }
                }
            }
        }
    } else if let Some(n) = nodes.iter_mut().find(|n| n.id == thread) {
        if m == "turn/started" {
            n.provider_turn = p["turn"]["id"].as_str().map(str::to_owned);
            n.state("Working");
        } else if m == "item/completed" {
            if item["type"] == "fileChange" {
                let changes = item["changes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|change| {
                        change["diff"].as_str().or_else(|| change["path"].as_str())
                    })
                    .take(8)
                    .collect::<Vec<_>>()
                    .join("\n");
                n.step(
                    item["id"].as_str().unwrap_or("last"),
                    "File Change",
                    &changes,
                );
                return;
            }
            let (title, text) = match item["type"].as_str() {
                Some("agentMessage") => ("Reply", item["text"].as_str()),
                Some("commandExecution") => ("Command", item["command"].as_str()),
                Some("mcpToolCall" | "dynamicToolCall") => ("Tool", item["tool"].as_str()),
                _ => return,
            };
            n.step(
                item["id"].as_str().unwrap_or("last"),
                title,
                text.unwrap_or(""),
            );
        } else if m == "turn/completed" {
            n.state(match p["turn"]["status"].as_str() {
                Some("completed") => "Done",
                Some("interrupted") => "Stopped",
                Some("failed") => "Failed",
                _ => "",
            });
        }
    }
}
pub(crate) fn claude(nodes: &mut Vec<NativeChild>, message: &Value) {
    let parent = message["parent_tool_use_id"].as_str();
    if parent.is_some_and(|p| !nodes.iter().any(|n| n.id == p)) {
        return;
    }
    for (i, part) in message["message"]["content"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let name = part["name"].as_str().unwrap_or("");
        if part["type"] == "tool_use" && matches!(name, "Agent" | "Task") {
            let input = &part["input"];
            add(
                nodes,
                part["id"].as_str().unwrap_or(""),
                parent,
                input["description"].as_str().unwrap_or("Subagent"),
                input["prompt"].as_str().unwrap_or(""),
                input["model"].as_str(),
            );
        } else if part["type"] == "tool_result"
            && let Some(n) = nodes
                .iter_mut()
                .find(|n| n.parent.as_deref() == parent && part["tool_use_id"] == n.id)
        {
            n.state(if part["is_error"] == true {
                "Failed"
            } else {
                "Done"
            });
            if let Some(s) = part["content"].as_str() {
                n.step("result", "Result", s)
            } else {
                for (i, p) in part["content"].as_array().into_iter().flatten().enumerate() {
                    if let Some(s) = p["text"].as_str() {
                        n.step(&format!("result-{i}"), "Result", s)
                    }
                }
            }
        } else if let Some(n) = nodes.iter_mut().find(|n| Some(n.id.as_str()) == parent) {
            let id = message["uuid"]
                .as_str()
                .or(message["message"]["id"].as_str())
                .unwrap_or("last");
            match part["type"].as_str() {
                Some("text") if message["type"] == "assistant" => n.step(
                    &format!("{id}/{i}"),
                    "Reply",
                    part["text"].as_str().unwrap_or(""),
                ),
                Some("tool_use") => {
                    let (title, text) = match name {
                        "Bash" => ("Command", part["input"]["command"].as_str()),
                        "Edit" | "MultiEdit" | "Write" => {
                            ("File Change", part["input"]["file_path"].as_str())
                        }
                        "Read" => ("Read", part["input"]["file_path"].as_str()),
                        _ => ("Tool", Some(name)),
                    };
                    n.step(
                        part["id"].as_str().unwrap_or("tool"),
                        title,
                        text.unwrap_or(name),
                    );
                }
                _ => {}
            }
        }
    }
}

/// Antigravity reports native launches through ACP tool calls. MCP tools can
/// share a display name, so check the provider marker before indexing one.
pub(crate) fn antigravity(nodes: &mut Vec<NativeChild>, u: &Value) {
    let Some(id) = u["toolCallId"].as_str() else {
        return;
    };
    if u["_meta"]["is_mcp_tool_call"] == true || u["kind"].as_str().is_some_and(|v| v != "other") {
        return;
    }
    let input = &u["rawInput"];
    let tool = u["title"].as_str().unwrap_or("").trim_end_matches('?');
    let name = tool
        .strip_prefix("Running ")
        .or_else(|| tool.strip_prefix("Run "))
        .unwrap_or(tool);
    let swarm = u["_meta"]["antigravity"]["swarm"]["tool"] == "swarm" || name == "swarm";
    let launch = matches!(name, "invoke_subagent" | "start_subagent")
        || (swarm
            && input["action"]
                .as_str()
                .is_some_and(|a| a.eq_ignore_ascii_case("add")));
    if launch {
        let mut assignments = Vec::new();
        if swarm {
            let roles = input["role"]
                .as_str()
                .or(input["name"].as_str())
                .unwrap_or("Swarm worker");
            let brief = input["brief"].as_str().unwrap_or("");
            if let Some(tasks) = input["tasks"].as_array() {
                for task in tasks.iter().take(16).filter_map(Value::as_str) {
                    assignments.push((roles, format!("{brief}\n{task}").trim().to_owned()));
                }
            }
            if assignments.is_empty() {
                assignments.push((roles, brief.to_owned()));
            }
        } else {
            let task = |v: &Value| {
                (
                    v["Role"].as_str().unwrap_or("Subagent").to_owned(),
                    v["Prompt"].as_str().unwrap_or("").to_owned(),
                )
            };
            let entries = input["Subagents"]
                .as_array()
                .map(|vs| vs.iter().take(16).map(task).collect::<Vec<_>>())
                .unwrap_or_else(|| vec![task(input)]);
            for (i, (role, prompt)) in entries.iter().enumerate() {
                if entries.len() == 1 {
                    add(nodes, id, None, role, prompt, input["model"].as_str());
                } else {
                    add(nodes, id, None, "Subagents", "", None);
                    add(nodes, &format!("{id}/{i}"), Some(id), role, prompt, None);
                }
            }
        }
        for (i, (role, prompt)) in assignments.iter().enumerate() {
            if assignments.len() == 1 {
                add(nodes, id, None, role, prompt, None);
            } else {
                add(nodes, id, None, "Swarm workers", "", None);
                add(nodes, &format!("{id}/{i}"), Some(id), role, prompt, None);
            }
        }
    }
    if let Some(child) = nodes.iter_mut().find(|n| n.id == id) {
        if let Some(s) = u["rawOutput"].as_str() {
            child.step("result", "Result", s);
        }
        for (i, block) in u["content"].as_array().into_iter().flatten().enumerate() {
            if let Some(text) = block["content"]["text"].as_str() {
                child.step(&format!("content-{i}"), "Work", text);
            }
        }
        if u["status"] == "failed" {
            child.state("Failed");
        } else if u["status"] == "completed"
            && (!child.steps.is_empty() || name == "invoke_subagent")
        {
            child.state("Done");
        }
    }
}
