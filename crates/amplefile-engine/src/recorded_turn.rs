use crate::{Engine, TurnStatus, Uuid, requests::missing};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
};

impl Engine {
    pub fn recorded_turn(&self, task_id: &str, owner: Option<&str>) -> crate::EngineResult<Value> {
        let scope = owner.unwrap_or("amplefile-agent");
        let mut row = if let Ok(id) = task_id.parse::<Uuid>() {
            let turn = self.get(id)?;
            if turn.connected_folder_id.as_deref() != owner || (owner.is_none() && !turn.is_agent) {
                return Err(missing().into());
            }
            let state = match turn.status {
                TurnStatus::Running => "running",
                TurnStatus::Succeeded => "succeeded",
                TurnStatus::Failed | TurnStatus::Interrupted => "failed",
                TurnStatus::Stopped => "aborted",
            };
            let mut value = json!({
                "taskId": task_id,
                "state": state,
                "conversationId": turn.request.chat_id,
                "messageId": (!turn.reply.is_empty()).then(||turn.assistant_message_id()),
                "error": turn.error,
                "endedAt": turn.ended_at_ms.and_then(|n|DateTime::<Utc>::from_timestamp_millis(n as i64)).map(|v|v.to_rfc3339_opts(SecondsFormat::Millis,true)),
                "assistantText": turn.reply,
                "requestId": turn.request_id
            });
            if let Some(ref usage) = turn.usage {
                value["usage"] = serde_json::to_value(usage)?;
            }
            value
        } else {
            if !task_id
                .strip_prefix("turn-")
                .is_some_and(|s| Uuid::parse_str(s).is_ok())
            {
                return Err(missing().into());
            }
            let file = File::open(self.inner.store.base.join("turns/turns.jsonl"))?;
            let mut latest = None;
            for line in BufReader::new(file).lines() {
                let line = line?;
                if let Ok(v) = serde_json::from_str::<Value>(&line)
                    && v["schema"] == "amplefile.turn.v1"
                    && v["turnId"] == task_id
                {
                    latest = Some(v);
                }
            }
            let r = latest
                .filter(|r| r["connectedFolderId"] == scope)
                .ok_or_else(missing)?;
            let (state, error) = match r["status"].as_str() {
                Some("accepted" | "running") => (
                    "failed",
                    json!("The previous host exited before this turn settled."),
                ),
                Some("interrupted") => ("failed", r["error"].clone()),
                Some(s @ ("succeeded" | "failed" | "aborted")) => (s, r["error"].clone()),
                _ => {
                    return Err(crate::EngineError::with_kind(
                        io::ErrorKind::InvalidData,
                        "Unknown recorded turn outcome.",
                    ));
                }
            };
            let mut value = json!({
                "taskId": task_id,
                "state": state,
                "conversationId": r["conversationId"],
                "messageId": r["messageId"],
                "error": error,
                "endedAt": r["updatedAt"],
                "assistantText": r["assistantText"],
                "requestId": r["requestId"]
            });
            if r["usage"].is_object() {
                value["usage"] = r["usage"].clone();
            }
            value
        };
        if let (Some(id), Some(chat)) = (row["messageId"].as_str(), row["conversationId"].as_str())
            && amplefile_core::valid_chat_id(chat)
        {
            let root = match owner {
                Some(id) => amplefile_core::Registry::load(&self.inner.store.base)?
                    .select(id)
                    .ok()
                    .filter(|f| {
                        amplefile_core::read_identity(&f.root)
                            .ok()
                            .flatten()
                            .is_some_and(|m| m.id == id)
                    })
                    .map(|f| f.root.clone()),
                None => Some(self.inner.store.base.join("management")),
            };
            if let Some(root) = root
                && let Ok(messages) = amplefile_core::read_chat(&root, chat)
                && let Some(message) = messages
                    .into_iter()
                    .find(|m| m.id == id && m.role == "assistant")
            {
                row["assistantText"] = json!(message.content);
                row["message"] = serde_json::to_value(message)?;
            }
        }
        Ok(row)
    }
}
