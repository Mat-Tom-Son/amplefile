//! A steering receipt means the vendor acknowledged the message for the live
//! turn. A fresh prompt in a second process cannot substitute for that reply.
use crate::{Engine, Harness, Uuid, invalid, lock, now, process::Wire, requests::missing};
use serde_json::{Value, json};
use std::{
    io,
    sync::{
        atomic::Ordering,
        mpsc::{self, SyncSender},
    },
    time::Duration,
};
pub(crate) struct Steer {
    pub receipt: Uuid,
    pub text: String,
    pub done: SyncSender<io::Result<()>>,
}
pub(crate) struct Steering {
    harness: Harness,
    session: String,
    turn: String,
    waiting: Option<(Value, SyncSender<io::Result<()>>)>,
}
impl Engine {
    pub fn steer(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        text: &str,
    ) -> io::Result<Value> {
        if text.trim().is_empty() || text.len() > 1024 * 1024 {
            return Err(invalid("Provide a steering message of up to 1 MiB."));
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let record = {
            let mut state = lock(&self.inner.state);
            let active = state.active.get_mut(&task).ok_or_else(missing)?;
            if active.record.connected_folder_id.as_deref() != owner
                || (owner.is_none() && !active.record.is_agent)
            {
                return Err(invalid("The running task belongs to another Chat."));
            }
            if active.cancelled.load(Ordering::Acquire)
                || !active.record.can_steer
                || active.steer.is_some()
            {
                return Err(invalid(
                    "This harness is not accepting steering for the current turn.",
                ));
            }
            active.steer = Some(Steer {
                receipt,
                text: text.into(),
                done: tx,
            });
            active.record.clone()
        };
        rx.recv_timeout(Duration::from_secs(15)).map_err(|_| {
            io::Error::other(
                "The harness did not acknowledge steering before the turn or wait ended.",
            )
        })??;
        let mut message = amplefile_core::ChatMessage::turn(
            format!("{receipt}-steer"),
            "user",
            text.into(),
            now(),
        );
        message.details.insert("turnId".into(), json!(task));
        message
            .details
            .insert("requestId".into(), json!(record.request_id));
        if let Some(id) = owner {
            amplefile_core::append_chat_message_pinned(
                &record.request.cwd,
                id,
                &record.request.chat_id,
                &message,
            )?;
        } else {
            amplefile_core::append_agent_chat_message(
                &self.inner.store.base,
                &record.request.chat_id,
                &message,
            )?;
        }
        Ok(
            json!({"taskId":task,"conversationId":record.request.chat_id,"messageId":message.id,"accepted":true}),
        )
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
    pub fn launch(&mut self, wire: &mut Wire, request: Steer) -> io::Result<()> {
        let status=match self.harness{
            Harness::Codex=>wire.request("turn/steer",json!({"threadId":self.session,"expectedTurnId":self.turn,"input":[{"type":"text","text":request.text}]})).map(|id|json!(id)),
            Harness::Pi=>{let id=request.receipt.to_string();wire.send(json!({"id":id,"type":"steer","message":request.text})).map(|_|json!(id))},
            _=>Err(invalid("This harness does not expose acknowledged live steering.")),
        };
        match status {
            Ok(id) => self.waiting = Some((id, request.done)),
            Err(err) => {
                let msg = err.to_string();
                let _ = request.done.send(Err(err));
                return Err(io::Error::other(msg));
            }
        }
        Ok(())
    }
    pub fn idle(&self) -> bool {
        self.waiting.is_none()
    }
    pub fn resolve(&mut self, v: &Value) -> bool {
        if self.waiting.as_ref().is_none_or(|(id, _)| &v["id"] != id) || v.get("method").is_some() {
            return false;
        }
        let (_, done) = self.waiting.take().unwrap();
        let result = match self.harness {
            Harness::Codex => super::process::result(v).and_then(|r| {
                if r["turnId"] == self.turn {
                    Ok(())
                } else {
                    Err(invalid("The external turn changed during steering."))
                }
            }),
            Harness::Pi if v["success"] == true => Ok(()),
            _ => Err(io::Error::other(
                v["error"]
                    .as_str()
                    .unwrap_or("The harness refused the steering message.")
                    .to_owned(),
            )),
        };
        let _ = done.send(result);
        true
    }
}
