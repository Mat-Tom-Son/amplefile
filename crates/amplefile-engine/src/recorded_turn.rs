//! Scoped task lookups across native turns and the released turn journal.
use crate::{Engine, TurnStatus, Uuid, error::RequestError, requests::missing};
use amplefile_core::ChatMessage;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::File,
    io::{BufRead, BufReader},
};

/// A task lookup can project either generation of the turn journal. Keep
/// release-owned values intact, including the nulls in older recorded rows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedTurn {
    pub task_id: String,
    pub state: String,
    pub conversation_id: Value,
    pub message_id: Value,
    pub error: Value,
    pub ended_at: Value,
    pub assistant_text: Value,
    pub request_id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<ChatMessage>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ReleasedTurn {
    schema: Value,
    turn_id: Value,
    connected_folder_id: Value,
    status: Value,
    conversation_id: Value,
    message_id: Value,
    error: Value,
    updated_at: Value,
    assistant_text: Value,
    request_id: Value,
    usage: Value,
}

impl TurnStatus {
    pub fn task_state(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed | Self::Interrupted => "failed",
            Self::Stopped => "aborted",
        }
    }
}

impl Engine {
    pub fn recorded_turn(&self, task_id: &str, owner: Option<&str>) -> crate::EngineResult<Value> {
        Ok(serde_json::to_value(
            self.recorded_turn_view(task_id, owner)?,
        )?)
    }

    pub fn recorded_turn_view(
        &self,
        task_id: &str,
        owner: Option<&str>,
    ) -> crate::EngineResult<RecordedTurn> {
        let scope = owner.unwrap_or("amplefile-agent");
        let mut row = if let Ok(id) = task_id.parse::<Uuid>() {
            let turn = self.get(id)?;
            if turn.connected_folder_id.as_deref() != owner || (owner.is_none() && !turn.is_agent) {
                return Err(missing().into());
            }
            let message_id = (!turn.reply.is_empty()).then(|| turn.assistant_message_id());
            RecordedTurn {
                task_id: task_id.into(),
                state: turn.status.task_state().into(),
                conversation_id: turn.request.chat_id.into(),
                message_id: message_id.into(),
                error: turn.error.into(),
                ended_at: turn
                    .ended_at_ms
                    .and_then(|n| DateTime::<Utc>::from_timestamp_millis(n as i64))
                    .map(|v| v.to_rfc3339_opts(SecondsFormat::Millis, true))
                    .into(),
                assistant_text: turn.reply.into(),
                request_id: turn.request_id.into(),
                usage: turn.usage.map(serde_json::to_value).transpose()?,
                message: None,
            }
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
                if line.trim_start().starts_with('{')
                    && let Ok(v) = serde_json::from_str::<ReleasedTurn>(&line)
                    && v.schema == "amplefile.turn.v1"
                    && v.turn_id == task_id
                {
                    latest = Some(v);
                }
            }
            let r = latest
                .filter(|r| r.connected_folder_id == scope)
                .ok_or_else(missing)?;
            let (state, error) = match r.status.as_str() {
                Some("accepted" | "running") => (
                    "failed",
                    "The previous host exited before this turn settled.".into(),
                ),
                Some("interrupted") => ("failed", r.error),
                Some(s @ ("succeeded" | "failed" | "aborted")) => (s, r.error),
                _ => return Err(RequestError::RecordedOutcome.into()),
            };
            RecordedTurn {
                task_id: task_id.into(),
                state: state.into(),
                conversation_id: r.conversation_id,
                message_id: r.message_id,
                error,
                ended_at: r.updated_at,
                assistant_text: r.assistant_text,
                request_id: r.request_id,
                usage: r.usage.is_object().then_some(r.usage),
                message: None,
            }
        };
        if let (Some(id), Some(chat)) = (row.message_id.as_str(), row.conversation_id.as_str())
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
                row.assistant_text = message.content.clone().into();
                row.message = Some(message);
            }
        }
        Ok(row)
    }
}
