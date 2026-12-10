//! A steering receipt means the vendor acknowledged the message for the live
//! turn. A fresh prompt in a second process cannot substitute for that reply.
use crate::{Engine, Harness, Uuid, invalid, lock, now, process::Wire, requests::missing};
use serde_json::{Value, json};
use std::{
    io,
    path::PathBuf,
    sync::{
        atomic::Ordering,
        mpsc::{self, SyncSender},
    },
    time::{Duration, Instant},
};
pub(crate) struct Steer {
    pub receipt: Uuid,
    pub text: String,
    pub done: SyncSender<io::Result<()>>,
    deadline: Instant,
    base: PathBuf,
    cwd: PathBuf,
    owner: Option<String>,
    chat: String,
    message: amplefile_core::ChatMessage,
}
pub(crate) struct Steering {
    harness: Harness,
    session: String,
    turn: String,
    waiting: Option<(Value, Steer)>,
}
impl Engine {
    pub fn steer(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        text: &str,
    ) -> crate::EngineResult<Value> {
        if text.trim().is_empty() || text.len() > 1024 * 1024 {
            return Err(invalid("Provide a steering message of up to 1 MiB.").into());
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let (chat, wait) = {
            let mut state = lock(&self.inner.state);
            let active = state.active.get_mut(&task).ok_or_else(missing)?;
            if active.record.connected_folder_id.as_deref() != owner
                || (owner.is_none() && !active.record.is_agent)
            {
                return Err(invalid("The running task belongs to another Chat.").into());
            }
            if active.cancelled.load(Ordering::Acquire)
                || !active.record.can_steer
                || active.steer.is_some()
            {
                return Err(invalid(
                    "This harness is not accepting steering for the current turn.",
                )
                .into());
            }
            let r = &active.record;
            let harness = r.request.harness;
            let mut message = amplefile_core::ChatMessage::turn(
                format!("{receipt}-steer"),
                "user",
                text.into(),
                now(),
            );
            message.details.insert("turnId".into(), json!(task));
            message.details.insert("delivery".into(), "steer".into());
            message
                .details
                .insert("requestId".into(), json!(r.request_id));
            let chat = r.request.chat_id.clone();
            active.steer = Some(Steer {
                deadline: Instant::now() + Duration::from_secs(15),
                base: self.inner.store.base.clone(),
                cwd: r.request.cwd.clone(),
                owner: r.connected_folder_id.clone(),
                chat: chat.clone(),
                message,
                receipt,
                text: text.into(),
                done: tx,
            });
            active.record.can_steer = false;
            (
                chat,
                if harness == Harness::Antigravity {
                    Duration::from_secs(100)
                } else {
                    Duration::from_secs(15)
                },
            )
        };
        rx.recv_timeout(wait).map_err(|_| {
            io::Error::other(
                "The harness did not acknowledge steering before the turn or wait ended.",
            )
        })??;
        Ok(
            json!({"taskId":task,"conversationId":chat,"messageId":format!("{receipt}-steer"),"accepted":true}),
        )
    }
    pub(crate) fn steering_available(&self, id: Uuid) -> crate::EngineResult<()> {
        self.update(id, false, |r| r.can_steer = true)
    }
    pub(crate) fn take_steer(&self, id: Uuid) -> Option<Steer> {
        lock(&self.inner.state).active.get_mut(&id)?.steer.take()
    }
}
impl Steering {
    pub fn new(harness: Harness, session: &str, turn: &str) -> Self {
        Self {
            harness,
            session: session.into(),
            turn: turn.into(),
            waiting: None,
        }
    }
    pub(super) fn acp_prompt(&self) -> Option<u64> {
        if self.harness != Harness::Antigravity {
            return None;
        }
        self.waiting.as_ref()?.0.as_u64()
    }
    pub(super) fn claude(&self) -> bool {
        self.harness == Harness::ClaudeCode
    }
    pub(super) fn accepted_claude_prompt(v: &Value, id: &str) -> bool {
        (v["type"] == "command_lifecycle" && v["command_uuid"] == id && v["state"] == "started")
            || v["user_message_uuid"] == id
            || v["user_message_uuids"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == id))
    }
    pub(super) fn owns_claude_result(&self, v: &Value) -> bool {
        let ids = &v["user_message_uuids"];
        self.waiting.is_none()
            && (Self::accepted_claude_prompt(v, &self.turn)
                || (v["user_message_uuid"].is_null() && ids.as_array().is_none_or(Vec::is_empty)))
    }
    pub fn launch(&mut self, wire: &mut Wire, request: Steer) -> crate::EngineResult<()> {
        if Instant::now() >= request.deadline {
            let _ = request.done.send(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "The steer expired before dispatch.",
            )));
            if let Some((engine, id)) = &wire.turn {
                engine.steering_available(*id)?;
            }
            return Ok(());
        }
        let status = match self.harness {
            Harness::Antigravity => wire
                .request(
                    "session/prompt",
                    json!({
                        "sessionId": self.session,
                        "prompt": [
                            {
                                "type": "text",
                                "text": request.text
                            }
                        ]
                    }),
                )
                .map(|id| json!(id)),
            Harness::ClaudeCode => {
                let id = request.receipt.to_string();
                wire.send(json!({
                    "type": "user",
                    "uuid": id,
                    "session_id": self.session,
                    "parent_tool_use_id": null,
                    "message": {
                        "role": "user",
                        "content": request.text
                    }
                }))
                .map(|_| json!(id))
            }
            Harness::Codex => wire
                .request(
                    "turn/steer",
                    json!({
                        "threadId": self.session,
                        "expectedTurnId": self.turn,
                        "input": [
                            {
                                "type": "text",
                                "text": request.text
                            }
                        ]
                    }),
                )
                .map(|id| json!(id)),
            Harness::Pi => {
                let id = request.receipt.to_string();
                wire.send(json!({
                    "id": id,
                    "type": "steer",
                    "message": request.text
                }))
                .map(|_| json!(id))
            }
            _ => Err(crate::EngineError::from(invalid(
                "This harness does not expose acknowledged live steering.",
            ))),
        };
        match status {
            Ok(id) => self.waiting = Some((id, request)),
            Err(err) => {
                let msg = err.to_string();
                let _ = request.done.send(Err(err.into()));
                return Err(crate::EngineError::failure(msg));
            }
        }
        Ok(())
    }
    pub fn idle(&self) -> bool {
        self.waiting.is_none()
    }
    pub fn resolve(&mut self, v: &Value) -> bool {
        let Some((id, _)) = &self.waiting else {
            return false;
        };
        if self.claude() {
            if !id
                .as_str()
                .is_some_and(|s| Self::accepted_claude_prompt(v, s))
            {
                return false;
            }
        } else if &v["id"] != id || v.get("method").is_some() {
            return false;
        }
        let Some((_, steer)) = self.waiting.take() else {
            return false;
        };
        let result = match self.harness {
            Harness::Codex => super::process::result(v).and_then(|r| {
                if r["turnId"] == self.turn {
                    Ok(())
                } else {
                    Err(invalid("The external turn changed during steering.").into())
                }
            }),
            Harness::Antigravity => crate::process::result(v).and_then(|r| {
                if r["stopReason"] == "end_turn" {
                    Ok(())
                } else {
                    Err(invalid("Antigravity did not complete the steering prompt.").into())
                }
            }),
            Harness::ClaudeCode => {
                self.turn = steer.receipt.to_string();
                Ok(())
            }
            Harness::Pi if v["success"] == true => Ok(()),
            _ => Err(crate::EngineError::from(io::Error::other(
                v["error"]
                    .as_str()
                    .unwrap_or("The harness refused the steering message.")
                    .to_owned(),
            ))),
        };
        let result = result.and_then(|()| {
            if let Some(id) = &steer.owner {
                amplefile_core::append_chat_message_pinned(
                    &steer.cwd,
                    id,
                    &steer.chat,
                    &steer.message,
                )
            } else {
                amplefile_core::append_agent_chat_message(&steer.base, &steer.chat, &steer.message)
            }
            .map_err(crate::EngineError::from)
        });
        let _ = steer.done.send(result.map_err(io::Error::from));
        true
    }
}
