//! One revisioned, session-local follow-up for a running Worker Chat.
use crate::{
    ChatAdmission, ChatStart, HostClient, Server, Surface,
    wire::{Command, Response},
};
use amplefile_engine::{ChatBusy, TurnRequest, TurnStatus};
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueVersion {
    pub session: Uuid,
    pub revision: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatQueue {
    pub version: QueueVersion,
    pub draft: Option<QueuedMessage>,
    pub held: bool,
    pub sending: bool,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct QueueEdit {
    pub current: ChatQueue,
    pub taken: Option<QueuedMessage>,
    pub conflict: bool,
}

pub(super) struct Queues {
    session: Uuid,
    rows: HashMap<(String, String), ChatQueue>,
    waiters: HashMap<(String, String), Uuid>,
}

impl Default for Queues {
    fn default() -> Self {
        Self {
            session: Uuid::new_v4(),
            rows: HashMap::new(),
            waiters: HashMap::new(),
        }
    }
}

impl Queues {
    fn empty(&self) -> ChatQueue {
        ChatQueue {
            version: QueueVersion {
                session: self.session,
                revision: 0,
            },
            ..ChatQueue::default()
        }
    }
}

impl HostClient {
    pub fn chat_queue(&self, folder: &str, chat: &str) -> crate::HostResult<ChatQueue> {
        self.call(Command::ReadChatQueue {
            folder: folder.into(),
            chat: chat.into(),
        })
    }

    pub fn edit_chat_queue(
        &self,
        folder: &str,
        chat: &str,
        expected: QueueVersion,
        draft: Option<(Uuid, QueuedMessage)>,
    ) -> crate::HostResult<QueueEdit> {
        self.call(Command::EditChatQueue {
            folder: folder.into(),
            chat: chat.into(),
            expected,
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

enum FollowUp {
    Sent,
    WaitFor(Uuid),
    Failed(String),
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
                        .unwrap_or_else(|| queues.empty())
                })
                .map_err(crate::HostError::from),
        )
    }

    pub(super) fn edit_queue(
        self: &Arc<Self>,
        folder: String,
        chat: String,
        expected: QueueVersion,
        draft: Option<(Uuid, QueuedMessage)>,
    ) -> crate::HostResult<QueueEdit> {
        let mut queues = self.chat_queues.lock().map_err(|_| unavailable())?;
        let key = (folder, chat);
        let empty = queues.empty();
        let current = queues.rows.entry(key.clone()).or_insert(empty);
        if current.version != expected {
            return Ok(QueueEdit {
                current: current.clone(),
                taken: None,
                conflict: true,
            });
        }
        if current.sending {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::WouldBlock,
                "The queued message is being sent.",
            ));
        }
        let mut taken = None;
        let mut waiter = None;
        if let Some((after, draft)) = draft {
            if draft.content.trim().is_empty()
                || draft.content.len() > 1024 * 1024
                || draft.attachments.len() > 32
                || draft.addressed_connected_folder_ids.len() > 8
            {
                return Err(crate::HostError::with_kind(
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
                return Err(crate::HostError::with_kind(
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
        current.version.revision += 1;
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
                    .map_err(Into::into)
            });
            if let Err(error) = spawn {
                current.draft = None;
                queues.rows.insert(key, current);
                self.queue_changed();
                return Err(error.into());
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
                Ok(Some(record)) => Ok(record),
                Err(error) => Err(error),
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
            let Some(draft) = current.draft.as_ref() else {
                queues.waiters.remove(&key);
                return;
            };
            if let Ok(record) = &settled
                && record.status != TurnStatus::Stopped
                && let Some(active) = self.engine.running_worker_chat(&key.0, &key.1)
            {
                task = active;
                queues.waiters.insert(key.clone(), task);
                continue;
            }

            let draft = draft.clone();
            current.version.revision += 1;
            match settled {
                Ok(record) => current.held = record.status == TurnStatus::Stopped,
                Err(error) => current.error = Some(error.to_string()),
            }
            if current.held || current.error.is_some() {
                queues.waiters.remove(&key);
                self.queue_changed();
                return;
            }
            current.sending = true;
            drop(queues);
            self.queue_changed();

            let result = self.send_follow_up(&key.0, &key.1, &draft);
            let Ok(mut queues) = self.chat_queues.lock() else {
                return;
            };
            let Some(current) = queues.rows.get_mut(&key) else {
                return;
            };
            current.sending = false;
            current.version.revision += 1;
            match result {
                FollowUp::WaitFor(active) => {
                    task = active;
                    queues.waiters.insert(key.clone(), task);
                    self.queue_changed();
                }
                FollowUp::Failed(message) => {
                    current.error = Some(message);
                    queues.waiters.remove(&key);
                    self.queue_changed();
                    return;
                }
                FollowUp::Sent => {
                    current.draft = None;
                    queues.waiters.remove(&key);
                    self.queue_changed();
                    return;
                }
            }
        }
    }

    fn send_follow_up(&self, folder: &str, chat: &str, draft: &QueuedMessage) -> FollowUp {
        let id = Uuid::new_v4();
        let mut busy = None;
        let mut accepted = false;
        let result = self.perform(id, "chat.send", Surface::MainWindow, || {
            let registry = amplefile_core::Registry::load(&self.root)?;
            let root = registry.select(folder)?.root.clone();
            let choice = self.engine.resolve_model(Some(folder), Some(chat))?;
            let request = TurnRequest {
                id,
                chat_id: chat.into(),
                cwd: root,
                harness: choice.id,
                model: Some(choice.model),
                prompt: draft.content.clone(),
            };
            let admission = self.start(
                request,
                ChatStart {
                    expected_folder: Some(folder),
                    surface: Surface::MainWindow,
                    parent: None,
                    attachments: &draft.attachments,
                    addressed_connected_folder_ids: &draft.addressed_connected_folder_ids,
                    admission: ChatAdmission::FollowUp,
                },
            );
            match &admission {
                Ok(_) => accepted = true,
                Err(error) => {
                    busy = error
                        .get_ref()
                        .and_then(|cause| cause.downcast_ref::<ChatBusy>())
                        .map(|cause| cause.0);
                }
            }
            admission.map_err(Into::into)
        });
        // A journal error after admission must never put a submitted message back in the queue.
        if accepted || self.engine.get(id).is_ok() {
            return FollowUp::Sent;
        }
        if let Some(active) = busy {
            // Admission reports the exact winning turn while holding the Engine lock.
            // It may already have settled by the time the receipt is written.
            return FollowUp::WaitFor(active);
        }
        if let Response::Error { message, .. } = result {
            FollowUp::Failed(message)
        } else {
            FollowUp::Sent
        }
    }

    pub(super) fn queue_changed(&self) {
        // The file is only a wake-up. The current revision and draft are read through IPC.
        if let Err(e) = fs::write(queue_event(&self.root), b"") {
            eprintln!("Could not announce a Chat queue change: {e}");
        }
    }
}
