use crate::Server;
use amplefile_core::{ChatMessage, ConnectedFolder, append_chat_message_pinned, chat_summary};
use chrono::Utc;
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
}
impl ChatEdit {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Delete(_) => "chats.delete",
            Self::Create => "chat.create",
            Self::Rename { .. } => "chat.rename",
            Self::Archive(_) => "chat.archive",
            Self::Resume(_) => "chat.resume",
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
    ) -> crate::HostResult<Value> {
        let reservation = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other("Chat reservation unavailable"))?;
        let chat = match &edit {
            ChatEdit::Create => Uuid::new_v4().to_string(),
            ChatEdit::Rename { chat, .. }
            | ChatEdit::Delete(chat)
            | ChatEdit::Archive(chat)
            | ChatEdit::Resume(chat) => chat.clone(),
        };
        let archiving = matches!(edit, ChatEdit::Archive(_));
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
                return Err(crate::HostError::with_kind(
                    io::ErrorKind::WouldBlock,
                    "Wait for the current turn to finish.",
                ));
            }
            if matches!(edit, ChatEdit::Delete(_)) {
                let change = self.engine.while_chat_settled(&folder.id, &chat, || {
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
                drop(reservation);
                return change?.finish().map_err(Into::into);
            }
            match edit {
                ChatEdit::Rename { title, .. } => {
                    event.content = normalized_title(&title)?;
                    event.kind = Some("conversation_title".into());
                    event.details.insert("titleSource".into(), json!("manual"));
                    result["priorTitle"] = json!(prior.title);
                }
                edit => {
                    let (lifecycle, content) = match edit {
                        ChatEdit::Archive(_) if prior.archived_at.is_none() => {
                            (json!({"archived":true}), "Chat archived.".into())
                        }
                        ChatEdit::Archive(_) => {
                            return Err(crate::HostError::with_kind(
                                io::ErrorKind::WouldBlock,
                                "This Chat is already archived.",
                            ));
                        }
                        ChatEdit::Resume(_) if prior.archived_at.is_some() => {
                            (json!({"archived":false}), "Chat restored.".into())
                        }
                        ChatEdit::Resume(_) => {
                            return Err(crate::HostError::with_kind(
                                io::ErrorKind::WouldBlock,
                                "This Chat is already active.",
                            ));
                        }
                        _ => unreachable!(),
                    };
                    event.content = content;
                    event.kind = Some("conversation_lifecycle".into());
                    event.details.insert("lifecycle".into(), lifecycle);
                    result["priorLifecycle"] = json!({"archivedAt":prior.archived_at});
                }
            }
        }
        let stop = archiving.then(|| {
            self.engine
                .revoke_computer_sharing(Some(&folder.id), Some(&chat))
        });
        let edited = append_chat_message_pinned(&folder.root, &folder.id, &chat, &event)
            .and_then(|()| chat_summary(&folder.root, &chat));
        drop(reservation);
        if let Some(stop) = stop {
            stop();
        }
        result["conversation"] = json!(edited?);
        Ok(result)
    }
}

fn normalized_title(title: &str) -> crate::HostResult<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut length = 0;
    let title: String = title
        .chars()
        .take_while(|c| {
            length += c.len_utf16();
            length <= 80
        })
        .collect();
    if title.is_empty() {
        return Err(crate::HostError::with_kind(
            io::ErrorKind::InvalidInput,
            "Chat title is required.",
        ));
    }
    Ok(title)
}

impl Server {
    pub(crate) fn rename_agent_chat(
        &self,
        id: Uuid,
        chat: &str,
        title: &str,
    ) -> crate::HostResult<Value> {
        let title = normalized_title(title)?;
        let _reservation = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other("Chat reservation unavailable"))?;
        let root = self.root.join("management");
        let prior = chat_summary(&root, chat)?;
        if self
            .engine
            .list(Some(chat))?
            .iter()
            .any(|turn| turn.is_agent && turn.request.chat_id == chat && !turn.status.is_terminal())
        {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::WouldBlock,
                "Wait for the current turn to finish.",
            ));
        }
        let mut event = ChatMessage::turn(
            id.to_string(),
            "system",
            title,
            Utc::now().timestamp_millis() as u64,
        );
        event.kind = Some("conversation_title".into());
        event.details.insert("titleSource".into(), json!("manual"));
        amplefile_core::append_agent_chat_message(&self.root, chat, &event)?;
        Ok(json!({"conversation": chat_summary(&root, chat)?, "priorTitle": prior.title}))
    }

    pub(crate) fn delete_agent_chat(&self, id: Uuid, chat: &str) -> crate::HostResult<Value> {
        let reservation = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other("Chat reservation unavailable"))?;
        let change = self.engine.while_agent_chat_settled(chat, || {
            let result = amplefile_core::delete_agent_chat(&self.root, chat, &id.to_string())?;
            if result["recentlyDeleted"]["sourceRemoval"].is_null()
                && let Err(error) =
                    fs::remove_file(desktop_chat_draft_path(&self.root, "amplefile-agent", chat))
                && error.kind() != io::ErrorKind::NotFound
            {
                eprintln!("Could not remove the deleted Chat's draft: {error}");
            }
            Ok(result)
        });
        drop(reservation);
        change?.finish().map_err(Into::into)
    }
}
