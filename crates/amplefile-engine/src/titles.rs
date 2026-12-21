use super::{Engine, ModelChoice, TurnRecord, TurnStatus, now};
use amplefile_core::{ChatMessage, append_automatic_title};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

enum TitleTarget {
    Worker(String),
    Agent(std::path::PathBuf),
}

struct TitleRequest {
    target: TitleTarget,
    turn: TurnRecord,
}
impl TitleRequest {
    fn write(&self, source: &str, title: &str) -> crate::EngineResult<bool> {
        let turn = &self.turn;
        let mut msg = ChatMessage::turn(
            format!("{}-title-{source}", turn.request.id),
            "system",
            title.into(),
            now(),
        );
        msg.kind = Some("conversation_title".into());
        msg.details.insert("titleSource".into(), json!(source));
        match &self.target {
            TitleTarget::Agent(state) => amplefile_core::append_automatic_agent_title(
                state,
                &turn.request.chat_id,
                &turn.user_message_id(),
                &msg,
            ),
            TitleTarget::Worker(scope) => append_automatic_title(
                &turn.request.cwd,
                scope,
                &turn.request.chat_id,
                &turn.user_message_id(),
                &msg,
            ),
        }
        .map_err(Into::into)
    }
}
fn title_from_reply(reply: &str) -> Option<String> {
    let result: Value = serde_json::from_str(reply.trim()).ok()?;
    let first = result
        .get("title")?
        .as_str()?
        .lines()
        .map(str::trim)
        .find(|s| !s.is_empty())?;
    let line = first.trim_start_matches('#').trim();
    let line = if line
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("title:"))
    {
        &line[6..]
    } else {
        line
    };
    let words = line
        .trim()
        .trim_matches(['"', '\'', '`', '*', '_'])
        .split_whitespace()
        .take(7)
        .collect::<Vec<_>>()
        .join(" ");
    let mut len = 0;
    let title: String = words
        .trim_end_matches(['.', '!', '?', ',', ':', ';', '…'])
        .chars()
        .take_while(|c| {
            len += c.len_utf16();
            len <= 80
        })
        .collect();
    (!title.trim().is_empty()).then(|| title.trim().to_owned())
}
impl Engine {
    pub(super) fn generate_chat_title(&self, turn: TurnRecord) -> crate::EngineResult<()> {
        if turn.compaction
            || turn.picture_child
            || turn.status != TurnStatus::Succeeded
            || turn.reply.is_empty()
        {
            return Ok(());
        }
        let target = match (&turn.connected_folder_id, turn.is_agent) {
            (None, true) => TitleTarget::Agent(self.inner.store.base.clone()),
            (Some(scope), false)
                if self.inner.store.folder_id(&turn.request.cwd)?.as_ref() == Some(scope) =>
            {
                TitleTarget::Worker(scope.clone())
            }
            _ => return Ok(()),
        };
        let req = TitleRequest { target, turn };
        if !req.write("attempted", "New Chat")? {
            return Ok(());
        }
        let record = &req.turn.request;
        let choice = ModelChoice {
            id: record.harness,
            model: record.model.clone().unwrap_or_default(),
            thinking: None,
        };
        let content: String = record.prompt.chars().take(4096).collect();
        let prompt = format!(
            "Give this conversation a short descriptive title based on the user's first request. Use at most seven words in the user's language. Respond with a JSON object containing a single string field named title.\n\nUser request as JSON:\n{}",
            json!(content)
        );
        let cancel = Arc::new(AtomicBool::new(false));
        let reply = self.generate_auxiliary(&choice, &prompt, cancel.clone())?;
        if !cancel.load(Ordering::Acquire)
            && let Some(title) = title_from_reply(&reply)
        {
            if let TitleTarget::Worker(scope) = &req.target
                && self.inner.store.folder_id(&record.cwd)?.as_ref() != Some(scope)
            {
                return Ok(());
            }
            req.write("generated", &title)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generated_title_requires_a_json_title_and_preserves_unicode() {
        assert_eq!(
            title_from_reply(r##"{"title":"# Title: **Cedar Delivery Timing**"}"##).as_deref(),
            Some("Cedar Delivery Timing")
        );
        for bad in [
            "raw text",
            "{}",
            r#"{"title":"..."}"#,
            r#"{"title":["bad"]}"#,
        ] {
            assert!(title_from_reply(bad).is_none());
        }
        assert_eq!(
            title_from_reply(r#"{"title":"one two three four five six seven eight"}"#).as_deref(),
            Some("one two three four five six seven")
        );
    }
}
