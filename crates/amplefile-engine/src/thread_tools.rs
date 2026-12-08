//! Each thread operation resolves the local caller or its direct child before
//! reading a transcript. Cross-folder handoffs expose selected results via Chat.
use crate::{Engine, TurnRecord, TurnStatus, Uuid, child_tools::field, invalid, requests::missing};
use serde_json::{Value, json};
use std::{io, time::Duration};
fn millis(ms: u64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms as i64)
        .unwrap_or(chrono::DateTime::UNIX_EPOCH)
        .to_rfc3339()
}
fn label(status: TurnStatus) -> &'static str {
    match status {
        TurnStatus::Succeeded => "completed",
        TurnStatus::Running => "running",
        TurnStatus::Failed => "failed",
        TurnStatus::Stopped => "cancelled",
        TurnStatus::Interrupted => "interrupted",
    }
}
impl Engine {
    fn thread_turn(&self, parent: &TurnRecord, chat: &str) -> io::Result<TurnRecord> {
        if parent.request.chat_id == chat {
            return Ok(parent.clone());
        }
        let child = self.child_for(parent, "conversationId", chat)?;
        if child["connectedFolderId"].as_str() != parent.connected_folder_id.as_deref() {
            return Err(missing());
        }
        self.get(
            child["taskId"]
                .as_str()
                .ok_or_else(missing)?
                .parse()
                .map_err(|_| missing())?,
        )
    }
    pub(super) fn thread_tool(
        &self,
        parent: &TurnRecord,
        id: Uuid,
        name: &str,
        a: &Value,
    ) -> io::Result<Value> {
        let chat = a["threadId"].as_str().unwrap_or(&parent.request.chat_id);
        let target = self.thread_turn(parent, chat)?;
        let own = parent.request.chat_id == chat;
        match name {
            "amplefile_engine_thread_read" => self.read_thread(parent, &target, a),
            "amplefile_engine_thread_wait" => {
                if own {
                    return Err(invalid("Choose a child to wait on."));
                }
                if a["runId"]
                    .as_str()
                    .is_some_and(|run| run != target.request.id.to_string())
                {
                    return Err(missing());
                }
                let state = self.child_status(
                    parent,
                    &target.request.id.to_string(),
                    Duration::from_millis(a["timeoutMs"].as_u64().unwrap_or(30000).min(45000)),
                    true,
                )?;
                Ok(
                    json!({
                        "threadId": chat,
                        "runId": target.request.id,
                        "status": state["status"],
                        "timedOut": state["waitTimedOut"],
                        "resultRun": {
                            "runId": target.request.id,
                            "status": state["status"],
                            "summary": state["summary"]
                        }
                    }),
                )
            }
            "amplefile_engine_thread_send" => {
                if own {
                    return Err(invalid("Choose a child to message."));
                }
                let msg = field(a, "message")?;
                let output = if target.status.is_terminal() {
                    if a["mode"] == "steer" {
                        return Err(invalid("This child has no live turn to steer."));
                    }
                    let t = self.start_child(
                        parent,
                        id,
                        chat.into(),
                        target.request.harness,
                        target.request.model,
                        msg,
                    )?;
                    json!({
                        "threadId": chat,
                        "messageId": t.user_message_id(),
                        "taskId": id,
                        "runId": id,
                        "status": "running",
                        "delivery": "started"
                    })
                } else {
                    self.steer(
                        id,
                        target.connected_folder_id.as_deref(),
                        target.request.id,
                        msg,
                    )?;
                    json!({
                        "threadId": chat,
                        "messageId": format!("{id}-steer"),
                        "taskId": target.request.id,
                        "runId": target.request.id,
                        "status": "running",
                        "delivery": "steered"
                    })
                };
                Ok(output)
            }
            "amplefile_engine_pending_request" => {
                // Pi extension callbacks can also represent permission or secret entry.
                // Those stay with the person. Parent agents cannot accept approvals.
                let input = target.interaction.as_ref().filter(|i| {
                    i.kind == "question"
                        && matches!(
                            target.request.harness,
                            crate::Harness::Codex | crate::Harness::ClaudeCode
                        )
                });
                if a["action"] == "list" {
                    return Ok(
                        json!({"requestIds":input.map(|i|vec![i.id.as_str()]).unwrap_or_default()}),
                    );
                }
                let interaction = input
                    .filter(|q| a["requestId"] == q.id)
                    .ok_or_else(missing)?;
                match field(a, "action")? {
                    "read" => {
                        Ok(json!({"requestId":interaction.id,"questions":interaction.questions}))
                    }
                    "respond" if !own => {
                        self.answer_interaction(
                            target.request.id,
                            &interaction.id,
                            a["answers"].clone(),
                        )?;
                        Ok(json!({"requestId":interaction.id,"accepted":true}))
                    }
                    _ => Err(invalid("Choose a direct child's pending question.")),
                }
            }
            _ => Err(missing()),
        }
    }
    fn read_thread(
        &self,
        parent: &TurnRecord,
        target: &TurnRecord,
        a: &Value,
    ) -> io::Result<Value> {
        let chat = &target.request.chat_id;
        let root = &target.request.cwd;
        let mut turns = self
            .list(Some(chat))?
            .into_iter()
            .filter(|t| {
                t.connected_folder_id == target.connected_folder_id && t.is_agent == target.is_agent
            })
            .collect::<Vec<_>>();
        turns.sort_by_key(|t| t.started_at_ms);
        let messages = amplefile_core::read_chat(root, chat)?;
        let summary = amplefile_core::chat_summary(root, chat)?;
        let mut all = vec![];
        if a["view"] == "activity" {
            for t in &turns {
                for tool in &t.tools {
                    all.push(json!({
                        "itemId": tool.id,
                        "runId": t.request.id,
                        "messageId": null,
                        "type": "tool",
                        "status": tool.status,
                        "title": tool.name,
                        "text": tool.name,
                        "updatedAt": millis(t.ended_at_ms.unwrap_or(t.started_at_ms))
                    }))
                }
            }
        } else {
            for m in &messages {
                if m.role != "system" {
                    all.push(json!({
                        "itemId": m.id,
                        "messageId": m.id,
                        "runId": m.details.get("turnId"),
                        "type": m.role,
                        "status": "completed",
                        "title": null,
                        "text": m.content,
                        "updatedAt": m.created_at
                    }));
                }
            }
            if !target.status.is_terminal() && !target.reply.is_empty() {
                all.push(json!({
                    "itemId": target.assistant_message_id(),
                    "messageId": target.assistant_message_id(),
                    "runId": target.request.id,
                    "type": "assistant",
                    "status": "running",
                    "title": null,
                    "text": target.reply,
                    "updatedAt": millis(crate::now())
                }));
            }
        }
        let count = all.len();
        let limit = a["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
        let end = a["beforePosition"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(count)
            .min(count);
        let start = a["afterPosition"]
            .as_i64()
            .map(|n| n.saturating_add(1).max(0) as usize)
            .unwrap_or_else(|| end.saturating_sub(limit))
            .min(end);
        let bound = (a["maxCharsPerItem"].as_u64().unwrap_or(4000) as usize).clamp(1, 20000);
        let offset = a["textOffset"].as_u64().unwrap_or(0) as usize;
        let mut items = vec![];
        for (pos, mut item) in all.into_iter().enumerate() {
            if let Some(id) = a["itemId"].as_str() {
                if item["itemId"] != id {
                    continue;
                }
            } else if pos < start || pos >= end || items.len() >= limit {
                continue;
            }
            let text = item["text"].as_str().unwrap_or("");
            let slice = text.chars().skip(offset).take(bound).collect::<String>();
            let size = slice.chars().count();
            let truncated = text.chars().nth(offset.saturating_add(size)).is_some();
            item["text"] = json!(slice);
            item["textTruncated"] = json!(truncated);
            item["nextTextOffset"] = json!(truncated.then_some(offset + size));
            item["position"] = json!(pos);
            item["visibility"] = "local".into();
            item["sourceThreadId"] = json!(chat);
            items.push(item);
        }
        let last = items.last().and_then(|i| i["position"].as_u64());
        let own = parent.request.chat_id == *chat;
        if !own
            && target.status.is_terminal()
            && items
                .iter()
                .any(|i| i["itemId"] == target.assistant_message_id())
        {
            self.note_child_read(
                &parent.request.id.to_string(),
                &target.request.id.to_string(),
                true,
            )?
        }
        Ok(
            json!({
                "thread": {
                    "threadId": chat,
                    "projectId": target.connected_folder_id.as_deref().unwrap_or("amplefile-agent"),
                    "title": summary.title,
                    "status": label(target.status),
                    "latestRunId": target.request.id,
                    "activeRunId": (!target.status.is_terminal()).then_some(target.request.id),
                    "providerInstanceId": target.request.harness,
                    "model": target.request.model,
                    "runtimeMode": "full-access",
                    "interactionMode": "default",
                    "parentThreadId": (!own).then_some(&parent.request.chat_id),
                    "relationshipToParent": (!own).then_some("subagent"),
                    "runCount": turns.len(),
                    "itemCount": count,
                    "pendingRequestCount": usize::from(target.interaction.is_some()),
                    "archived": summary.archived_at.is_some(),
                    "settled": target.status.is_terminal(),
                    "settledAt": target.ended_at_ms.map(millis),
                    "createdAt": summary.created_at,
                    "updatedAt": summary.updated_at
                },
                "recentRuns": turns.iter()
                    .enumerate()
                    .rev()
                    .take(a["runLimit"].as_u64().unwrap_or(10).min(50) as usize)
                    .map(|(i, t)| json!({
                        "runId": t.request.id,
                        "ordinal": i + 1,
                        "status": label(t.status),
                        "providerInstanceId": t.request.harness,
                        "model": t.request.model,
                        "executedModel": t.usage.as_ref().map(|u| &u.model_id),
                        "startedAt": millis(t.started_at_ms),
                        "requestedAt": millis(t.started_at_ms),
                        "completedAt": t.ended_at_ms.map(millis)
                    }))
                    .collect::<Vec<_>>(),
                "items": items,
                "nextPosition": last,
                "hasMore": last.is_some_and(|n|n+1<count as u64),
                "earlierPosition": start.checked_sub(1)
            }),
        )
    }
}
