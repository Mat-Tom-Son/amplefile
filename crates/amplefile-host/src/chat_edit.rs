use crate::Server;
use amplefile_core::{ChatMessage, ConnectedFolder, append_chat_message_pinned, chat_summary};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub enum ChatEdit {
    Create,
    Rename { chat: String, title: String },
    Delete(String),
    Archive(String),
    Resume(String),
    Snooze { chat: String, until: String },
}
impl ChatEdit {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Delete(_) => "chats.delete",
            Self::Create => "chat.create",
            Self::Rename { .. } => "chat.rename",
            Self::Archive(_) => "chat.archive",
            Self::Resume(_) => "chat.resume",
            Self::Snooze { .. } => "chat.snooze",
        }
    }
}
pub fn desktop_chat_draft_path(state: &Path, folder: &str, chat: &str) -> PathBuf {
    let mut digest = Sha256::new();
    digest.update(folder);
    digest.update([0]);
    digest.update(chat);
    state
        .join("native-window/chat-drafts")
        .join(format!("{:x}.json", digest.finalize()))
}

impl Server {
    pub(crate) fn edit_chat(
        &self,
        id: Uuid,
        folder: &ConnectedFolder,
        edit: ChatEdit,
    ) -> io::Result<Value> {
        let _reservation = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other("Chat reservation unavailable"))?;
        let chat = match &edit {
            ChatEdit::Create => Uuid::new_v4().to_string(),
            ChatEdit::Rename { chat, .. }
            | ChatEdit::Snooze { chat, .. }
            | ChatEdit::Delete(chat)
            | ChatEdit::Archive(chat)
            | ChatEdit::Resume(chat) => chat.clone(),
        };
        let invalid = |msg: &'static str| io::Error::new(io::ErrorKind::InvalidInput, msg);
        let mut result = json!({});
        let mut event = ChatMessage::turn(
            id.to_string(),
            "system",
            String::new(),
            Utc::now().timestamp_millis() as u64,
        );
        if matches!(edit, ChatEdit::Create) {
            event.kind = Some("conversation_title".into());
            event.content = "New Chat".into();
            event
                .details
                .insert("titleSource".into(), json!("placeholder"));
        } else {
            let prior = chat_summary(&folder.root, &chat)?;
            if self.engine.list(Some(&chat))?.iter().any(|r| {
                r.connected_folder_id.as_ref() == Some(&folder.id) && !r.status.is_terminal()
            }) {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "Wait for the current turn to finish.",
                ));
            }
            if matches!(edit, ChatEdit::Delete(_)) {
                return self.engine.while_chat_settled(Some(&folder.id), &chat, || {
                    let result =
                        amplefile_core::delete_chat(&self.root, folder, &chat, &id.to_string())?;
                    if result["recentlyDeleted"]["sourceRemoval"].is_null()
                        && let Err(error) =
                            fs::remove_file(desktop_chat_draft_path(&self.root, &folder.id, &chat))
                        && error.kind() != io::ErrorKind::NotFound
                    {
                        eprintln!("Could not remove the deleted Chat's draft: {error}");
                    }
                    Ok(result)
                });
            }
            match edit {
                ChatEdit::Rename { title, .. } => {
                    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
                    let mut length = 0;
                    event.content = title
                        .chars()
                        .take_while(|c| {
                            length += c.len_utf16();
                            length <= 80
                        })
                        .collect();
                    if event.content.is_empty() {
                        return Err(invalid("Chat title is required."));
                    }
                    event.kind = Some("conversation_title".into());
                    event.details.insert("titleSource".into(), json!("manual"));
                    result["priorTitle"] = json!(prior.title);
                }
                edit => {
                    let (lifecycle, content) = match edit {
                        ChatEdit::Archive(_) if prior.archived_at.is_none() => (
                            json!({"archived":true,"snoozedUntil":null}),
                            "Chat archived.".into(),
                        ),
                        ChatEdit::Archive(_) => {
                            return Err(io::Error::new(
                                io::ErrorKind::WouldBlock,
                                "This Chat is already archived.",
                            ));
                        }
                        ChatEdit::Resume(_) if prior.archived_at.is_some() => {
                            (json!({"archived":false}), "Chat restored.".into())
                        }
                        ChatEdit::Resume(_) if prior.snoozed_until.is_some() => {
                            (json!({"snoozedUntil":null}), "Chat snooze cleared.".into())
                        }
                        ChatEdit::Resume(_) => {
                            return Err(io::Error::new(
                                io::ErrorKind::WouldBlock,
                                "This Chat is already active.",
                            ));
                        }
                        ChatEdit::Snooze { until, .. } => {
                            let time = DateTime::parse_from_rfc3339(&until)
                                .map_err(|_| invalid("Snooze time is invalid."))?;
                            if time <= Utc::now() {
                                return Err(invalid("Choose a future snooze time."));
                            }
                            if prior.archived_at.is_some() {
                                return Err(io::Error::new(
                                    io::ErrorKind::WouldBlock,
                                    "Unarchive this Chat before snoozing it.",
                                ));
                            }
                            let until = time
                                .with_timezone(&Utc)
                                .to_rfc3339_opts(SecondsFormat::Millis, true);
                            (
                                json!({"snoozedUntil":until}),
                                format!("Chat snoozed until {until}."),
                            )
                        }
                        _ => unreachable!(),
                    };
                    event.content = content;
                    event.kind = Some("conversation_lifecycle".into());
                    event.details.insert("lifecycle".into(), lifecycle);
                    result["priorLifecycle"] =
                        json!({"archivedAt":prior.archived_at,"snoozedUntil":prior.snoozed_until});
                }
            }
        }
        append_chat_message_pinned(&folder.root, &folder.id, &chat, &event)?;
        result["conversation"] = json!(chat_summary(&folder.root, &chat)?);
        Ok(result)
    }
}
