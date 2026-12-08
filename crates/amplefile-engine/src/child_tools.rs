use crate::{
    Engine, Harness, TurnRecord, TurnRequest, TurnStatus, Uuid, invalid, lock, requests::missing,
};
use serde_json::{Value, json};
use std::{
    io,
    time::{Duration, Instant},
};

pub(super) fn field<'a>(args: &'a Value, name: &str) -> io::Result<&'a str> {
    args[name]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid(format!("Provide {name}.")))
}
pub(super) fn strings(a: &Value, key: &str) -> io::Result<Vec<String>> {
    a.get(key)
        .map(|v| serde_json::from_value(v.clone()).map_err(io::Error::from))
        .unwrap_or_else(|| Ok(vec![]))
}
impl Engine {
    pub(super) fn children_for(&self, r: &TurnRecord) -> io::Result<Vec<Value>> {
        serde_json::from_value(
            self.direct_children(r.request.id, r.connected_folder_id.as_deref())?["children"]
                .clone(),
        )
        .map_err(Into::into)
    }
    pub(super) fn child_for(&self, r: &TurnRecord, key: &str, value: &str) -> io::Result<Value> {
        if key == "taskId" {
            let child = self.request_for(r.request.id, value)?;
            let node = &child["record"];
            if node["parentRequestId"].as_str() == r.request_id.as_deref() {
                return Ok(
                    json!({
                        "taskId": node["taskId"],
                        "requestId": node["requestId"],
                        "connectedFolderId": node["owner"]["connectedFolderId"],
                        "conversationId": node["owner"]["conversationId"],
                        "state": node["state"]
                    }),
                );
            }
            return Err(missing());
        }
        self.children_for(r)?
            .into_iter()
            .rev()
            .find(|c| c[key] == value)
            .ok_or_else(|| invalid("Choose a direct child of this task."))
    }
    fn require_same_context(&self, r: &TurnRecord, c: &Value) -> io::Result<()> {
        if c["connectedFolderId"].as_str() != r.connected_folder_id.as_deref() {
            return Err(invalid(
                "Use chat_wait for a handoff to another Connected Folder.",
            ));
        }
        Ok(())
    }
    pub(super) fn capabilities(&self, parent: &TurnRecord, args: &Value) -> Value {
        let query = args["search"].as_str().unwrap_or("").to_lowercase();
        let runtime = lock(&self.inner.state)
            .active
            .get(&parent.request.id)
            .map_or("default", |turn| turn.runtime_mode);
        let providers=self.model_catalog(false).into_iter().map(|h|{
            let can=h.ready();let matching=h.models.iter().filter(|m|format!("{} {}",m.id,m.name).to_lowercase().contains(&query)).collect::<Vec<_>>();
            let cap=if query.is_empty(){6}else{30};
            let runtime_modes = if h.status.harness == Harness::ClaudeCode {
                if parent.request.harness == Harness::ClaudeCode { vec![runtime] } else { vec!["full-access", "auto", "default"] }
            } else { vec!["full-access"] };
            json!({
                "providerInstanceId": h.status.harness,
                "driverKind": h.status.harness,
                "displayName": h.status.harness.label(),
                "models": matching.iter().take(cap).map(|m|json!({"id":m.id,"label":m.name})).collect::<Vec<_>>(),
                "omittedModels": matching.len().saturating_sub(cap),
                "canRunChildTask": can,
                "canRunCrossProviderChildTask": can,
                "runtimeModes": runtime_modes,
                "constraints": if can{vec![]}else{vec![h.status.detail.unwrap_or_else(||"This AI agent app is unavailable.".into())]}
            })
        }).collect::<Vec<_>>();
        json!({
            "parentThreadId": parent.request.chat_id,
            "inheritedProviderInstanceId": parent.request.harness,
            "inheritedModel": parent.request.model,
            "runtimeMode": runtime,
            "interactionMode": "default",
            "providers": providers,
            "features": {
                "appOwnedSubagents": true,
                "asyncPolling": true,
                "cancellation": true,
                "batchThreadCreation": false,
                "threadManagement": true,
                "incrementalThreadRead": true,
                "scheduledTasks": false,
                "maxBatchThreads": 1
            }
        })
    }
    pub(super) fn start_child(
        &self,
        parent: &TurnRecord,
        id: Uuid,
        chat: String,
        harness: Harness,
        model: Option<String>,
        prompt: &str,
    ) -> io::Result<TurnRecord> {
        self.start_with_identity(
            TurnRequest {
                id,
                chat_id: chat,
                cwd: parent.request.cwd.clone(),
                harness,
                prompt: prompt.into(),
                model,
            },
            parent.connected_folder_id.as_deref(),
            parent.is_agent,
            crate::requests::Admission::Root {
                picture: false,
                automation_title: None,
                surface: "system",
                parent: Some(parent.request.id),
            },
        )
    }
    pub(super) fn delegate(
        &self,
        parent: &TurnRecord,
        id: Uuid,
        args: &Value,
    ) -> io::Result<Value> {
        let prompt = field(args, "task")?;
        if prompt.chars().count() > 120000 {
            return Err(invalid(
                "The delegated assignment exceeds 120,000 characters.",
            ));
        }
        let target = &args["target"];
        if let (Some(a), Some(b)) = (
            target["providerInstanceId"].as_str(),
            target["driverKind"].as_str(),
        ) && a != b
        {
            return Err(invalid("Choose one agent app for the child."));
        }
        let harness = target["providerInstanceId"]
            .as_str()
            .or_else(|| target["driverKind"].as_str())
            .map(str::parse)
            .transpose()?
            .unwrap_or(parent.request.harness);
        let model = if harness == parent.request.harness && !target["model"].is_string() {
            parent.request.model.clone()
        } else {
            let vendors = self.model_catalog(false);
            let vendor = vendors
                .iter()
                .find(|h| h.status.harness == harness && h.ready())
                .ok_or_else(|| invalid("The requested AI agent app is not ready."))?;
            Some(if let Some(m) = target["model"].as_str() {
                vendor
                    .models
                    .iter()
                    .find(|row| row.id == m || row.aliases.iter().any(|a| a == m))
                    .ok_or_else(|| invalid("The requested model is unavailable."))?
                    .id
                    .clone()
            } else {
                vendor.models.first().ok_or_else(missing)?.id.clone()
            })
        };
        let role = args["role"].as_str().filter(|r| *r != "general");
        let assignment =
            role.map(|role| format!("Your role for this assignment is {role}.\n\n{prompt}"));
        let child = self.start_child(
            parent,
            id,
            format!("chat-{id}"),
            harness,
            model,
            assignment.as_deref().unwrap_or(prompt),
        )?;
        if let Some(title) = args["title"].as_str() {
            let mut msg = amplefile_core::ChatMessage::turn(
                format!("{id}-title"),
                "system",
                title.chars().take(200).collect(),
                crate::now(),
            );
            msg.kind = Some("conversation_title".into());
            msg.details.insert("titleSource".into(), "manual".into());
            if let Some(folder) = child.connected_folder_id.as_deref() {
                amplefile_core::append_chat_message_pinned(
                    &child.request.cwd,
                    folder,
                    &child.request.chat_id,
                    &msg,
                )?
            } else {
                amplefile_core::append_agent_chat_message(
                    &self.inner.store.base,
                    &child.request.chat_id,
                    &msg,
                )?
            }
        }
        let wait = if args["mode"] == "wait" {
            args["timeoutMs"].as_u64().unwrap_or(30000).min(45000)
        } else {
            0
        };
        self.child_status(
            parent,
            &child.request.id.to_string(),
            Duration::from_millis(wait),
            true,
        )
    }
    pub(super) fn child_status(
        &self,
        parent: &TurnRecord,
        task: &str,
        wait: Duration,
        orchestrated: bool,
    ) -> io::Result<Value> {
        let initial = self.child_for(parent, "taskId", task)?;
        if orchestrated {
            self.require_same_context(parent, &initial)?;
        }
        let deadline = Instant::now() + wait;
        loop {
            self.tool_owner(parent.request.id)?;
            let shown = self.request_for(parent.request.id, task)?;
            let graph = &shown["record"];
            let current = graph["taskId"].as_str().ok_or_else(missing)?;
            let r = self.get(current.parse().map_err(|_| missing())?)?;
            let is_waiting = graph["state"] == "waiting" || r.interaction.is_some();
            let pending = matches!(graph["state"].as_str(), Some("working" | "handed_off"));
            let ready = !pending && !is_waiting && r.status.is_terminal();
            if ready || is_waiting || Instant::now() >= deadline {
                self.note_child_read(&parent.request.id.to_string(), current, ready)?;
                if !orchestrated {
                    return Ok(
                        json!({
                            "taskId": task,
                            "conversationId": r.request.chat_id,
                            "connectedFolderId": r.connected_folder_id,
                            "state": graph["state"],
                            "waitState": if is_waiting{"waiting"}else if ready{"settled"}else{"running"},
                            "results": shown["results"],
                            "questions": shown["questions"]
                        }),
                    );
                }
                let status = if is_waiting {
                    "waiting"
                } else if pending {
                    "running"
                } else {
                    match graph["state"].as_str() {
                        Some("failed") => "failed",
                        Some("stopped" | "expired") => "cancelled",
                        _ => match r.status {
                            TurnStatus::Succeeded => "completed",
                            TurnStatus::Failed => "failed",
                            TurnStatus::Stopped => "cancelled",
                            TurnStatus::Interrupted => "interrupted",
                            TurnStatus::Running => "running",
                        },
                    }
                };
                let summary = if ready {
                    shown["results"]
                        .as_array()
                        .and_then(|a| a.last())
                        .and_then(|x| x["envelope"]["summary"].as_str())
                        .or({
                            if r.reply.is_empty() {
                                r.error.as_deref()
                            } else {
                                Some(r.reply.as_str())
                            }
                        })
                        .map(|s| s.chars().take(32000).collect::<String>())
                } else {
                    None
                };
                return Ok(
                    json!({
                        "taskId": task,
                        "childThreadId": r.request.chat_id,
                        "childRunId": current,
                        "childNodeId": task,
                        "status": status,
                        "workState": if ready {
                            "result_available"
                        } else if pending && r.status.is_terminal() {
                            "waiting_for_children"
                        } else {
                            "working"
                        },
                        "hasPendingChildRuns": pending&&r.status.is_terminal(),
                        "latestTerminalRunId": r.status.is_terminal().then_some(task),
                        "latestTerminalStatus": ready.then_some(status),
                        "latestTerminalSummary": summary,
                        "latestTerminalResultContextTransferId": null,
                        "providerInstanceId": r.request.harness,
                        "model": r.request.model,
                        "executedModel": r.usage.as_ref().map(|u|&u.model_id),
                        "summary": summary,
                        "resultContextTransferId": null,
                        "hasPendingQuestion": is_waiting,
                        "pendingApproval": r.interaction.as_ref().map(|i| json!({
                            "requestId": i.id,
                            "kind": i.kind,
                            "runId": task
                        })),
                        "waitTimedOut": !wait.is_zero()&&!ready&&!is_waiting
                    }),
                );
            }
            std::thread::sleep(
                Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now())),
            );
        }
    }
    pub(super) fn cancel_child(&self, parent: &TurnRecord, task: &str) -> io::Result<Value> {
        let child = self.child_for(parent, "taskId", task)?;
        self.require_same_context(parent, &child)?;
        let status = match child["state"].as_str() {
            Some("done" | "partial") => "completed",
            Some("failed") => "failed",
            Some("stopped") => "cancelled",
            _ => {
                self.stop(task.parse().map_err(|_| missing())?)?;
                "cancel_requested"
            }
        };
        Ok(json!({"taskId":task,"status":status}))
    }
}
