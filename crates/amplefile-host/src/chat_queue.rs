//! One revisioned, session-local follow-up for a running Worker Chat.
use crate::{
    HostClient, Server, Surface,
    wire::{Command, Response},
};
use amplefile_engine::{TurnRequest, TurnStatus};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use uuid::Uuid;

pub const QUEUE_EVENT: &str = "native-host/chat-queue-changed";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub content: String,
    pub attachments: Vec<String>,
    pub addressed_connected_folder_ids: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatQueue {
    pub revision: u64,
    pub draft: Option<QueuedMessage>,
    pub held: bool,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct QueueEdit {
    pub current: ChatQueue,
    pub taken: Option<QueuedMessage>,
    pub conflict: bool,
}

#[derive(Default)]
pub(super) struct Queues {
    rows: HashMap<(String, String), ChatQueue>,
    waiters: HashMap<(String, String), Uuid>,
}

impl HostClient {
    pub fn chat_queue(&self, folder: &str, chat: &str) -> io::Result<ChatQueue> {
        self.call(Command::ReadChatQueue {
            folder: folder.into(),
            chat: chat.into(),
        })
    }

    pub fn edit_chat_queue(
        &self,
        folder: &str,
        chat: &str,
        expected_revision: u64,
        draft: Option<(Uuid, QueuedMessage)>,
    ) -> io::Result<QueueEdit> {
        self.call(Command::EditChatQueue {
            folder: folder.into(),
            chat: chat.into(),
            expected_revision,
            draft,
        })
    }
}

fn unavailable() -> io::Error {
    io::Error::other("The Chat's queued message is unavailable.")
}

pub fn queue_event(state: &Path) -> PathBuf {
    state.join(QUEUE_EVENT)
}

impl Server {
    pub(super) fn read_queue(&self, folder: String, chat: String) -> Response {
        Response::from_result(
            self.chat_queues
                .lock()
                .map_err(|_| unavailable())
                .map(|queues| {
                    queues
                        .rows
                        .get(&(folder, chat))
                        .cloned()
                        .unwrap_or_default()
                }),
        )
    }

    pub(super) fn edit_queue(
        self: &Arc<Self>,
        folder: String,
        chat: String,
        expected: u64,
        draft: Option<(Uuid, QueuedMessage)>,
    ) -> io::Result<QueueEdit> {
        let mut queues = self.chat_queues.lock().map_err(|_| unavailable())?;
        let key = (folder, chat);
        let current = queues.rows.entry(key.clone()).or_default();
        if current.revision != expected {
            return Ok(QueueEdit {
                current: current.clone(),
                taken: None,
                conflict: true,
            });
        }
        let mut taken = None;
        let mut waiter = None;
        if let Some((after, draft)) = draft {
            if draft.content.trim().is_empty()
                || draft.content.len() > 1024 * 1024
                || draft.attachments.len() > 32
                || draft.addressed_connected_folder_ids.len() > 8
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Provide a queued message of up to 1 MiB with up to 32 attachments and 8 Workers.",
                ));
            }
            let active = self.engine.get(after)?;
            if active.status.is_terminal()
                || active.compaction
                || active.connected_folder_id.as_deref() != Some(key.0.as_str())
                || active.request.chat_id != key.1
            {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "No turn is running in this Chat. Send the message now.",
                ));
            }
            current.draft = Some(draft);
            waiter = Some(after);
        } else if current.draft.is_some() {
            taken = current.draft.take();
        } else {
            return Ok(QueueEdit {
                current: current.clone(),
                taken,
                conflict: false,
            });
        }
        current.revision += 1;
        current.held = false;
        current.error = None;
        let mut current = current.clone();
        if let Some(task) = waiter
            && queues.waiters.get(&key) != Some(&task)
        {
            let owner = Arc::clone(self);
            let target = key.clone();
            // Keep the host available while the queued turn is being admitted.
            let spawn = self.engine.begin_work().and_then(|work| {
                std::thread::Builder::new()
                    .name("amplefile-chat-queue".into())
                    .spawn(move || {
                        let _work = work;
                        owner.send_after(target, task);
                    })
            });
            if let Err(error) = spawn {
                current.draft = None;
                queues.rows.insert(key, current);
                self.queue_changed();
                return Err(error);
            }
            queues.waiters.insert(key, task);
        }
        self.queue_changed();
        Ok(QueueEdit {
            current,
            taken,
            conflict: false,
        })
    }

    fn send_after(&self, key: (String, String), mut task: Uuid) {
        loop {
            if self.quitting.load(Ordering::Acquire) {
                return;
            }
            let settled = match self.engine.wait_for_turn(task, Duration::from_secs(1)) {
                Ok(None) => continue,
                result => result,
            };
            let Ok(mut queues) = self.chat_queues.lock() else {
                return;
            };
            if self.quitting.load(Ordering::Acquire) || queues.waiters.get(&key) != Some(&task) {
                return;
            }
            let Some(current) = queues.rows.get_mut(&key) else {
                return;
            };
            if current.draft.is_none() {
                queues.waiters.remove(&key);
                return;
            }
            if let Ok(Some(record)) = &settled
                && record.status != TurnStatus::Stopped
                && let Some(active) = self.engine.running_worker_chat(&key.0, &key.1)
            {
                task = active;
                queues.waiters.insert(key.clone(), task);
                continue;
            }

            current.revision += 1;
            let revision = current.revision;
            let send = match settled {
                Ok(Some(record)) if record.status == TurnStatus::Stopped => {
                    current.held = true;
                    None
                }
                Ok(Some(_)) => current.draft.take(),
                Err(error) => {
                    current.error = Some(error.to_string());
                    None
                }
                Ok(None) => None,
            };
            queues.waiters.remove(&key);
            drop(queues);
            self.queue_changed();
            if let Some(draft) = send {
                let result = self.send_follow_up(&key.0, key.1.clone(), draft.clone());
                if let Response::Error { message, .. } = result
                    && let Ok(mut queues) = self.chat_queues.lock()
                    && let Some(current) = queues.rows.get_mut(&key)
                    && current.revision == revision
                {
                    current.draft = Some(draft);
                    current.error = Some(message);
                    current.revision += 1;
                    self.queue_changed();
                }
            }
            return;
        }
    }

    fn send_follow_up(&self, folder: &str, chat: String, draft: QueuedMessage) -> Response {
        let id = Uuid::new_v4();
        self.perform(id, "chat.send", Surface::MainWindow, || {
            let registry = amplefile_core::Registry::load(&self.root)?;
            let root = registry.select(folder)?.root.clone();
            let choice = self.engine.resolve_model(Some(folder), Some(&chat))?;
            let request = TurnRequest {
                id,
                chat_id: chat,
                cwd: root,
                harness: choice.id,
                model: Some(choice.model),
                prompt: draft.content,
            };
            self.start(
                request,
                Some(folder),
                Surface::MainWindow,
                None,
                &draft.attachments,
                &draft.addressed_connected_folder_ids,
            )
        })
    }

    fn queue_changed(&self) {
        // The file is only a wake-up. The current revision and draft are read through IPC.
        if let Err(e) = fs::write(queue_event(&self.root), b"") {
            eprintln!("Could not announce a Chat queue change: {e}");
        }
    }
}
