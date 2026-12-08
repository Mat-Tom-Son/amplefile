use super::*;
use crate::{Engine, lock};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatWork {
    pub request_id: String,
    pub task_id: Uuid,
    #[serde(default)]
    pub state: ChatWorkState,
    pub label: String,
    pub detail: Option<String>,
    pub can_stop: bool,
    pub can_continue: bool,
    #[serde(default)]
    pub can_reply: bool,
    #[serde(default)]
    pub had_questions: bool,
    #[serde(default)]
    pub question_count: usize,
    pub checklist: Vec<WorkCheck>,
    pub children: Vec<WorkChild>,
    pub files: Vec<WorkFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<WorkPlacement>,
    pub summary: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatWorkState {
    #[default]
    Unknown,
    Working,
    Waiting,
    HandedOff,
    Done,
    Partial,
    Failed,
    Stopped,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkPlacement {
    Copied {
        name: String,
        destination: String,
    },
    Connected {
        name: Option<String>,
        destination: String,
    },
    Created(String),
    Unrecorded(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkCheck {
    pub text: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkChild {
    pub title: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkFile {
    pub connected_folder_id: String,
    pub connected_folder_name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerChatActivity {
    pub folder: String,
    pub chat: String,
    pub working: bool,
    pub question: bool,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub live_question: bool,
    pub replied_at: Option<String>,
}

impl WorkerChatActivity {
    fn new(folder: &str, chat: &str) -> Self {
        Self {
            folder: folder.into(),
            chat: chat.into(),
            working: false,
            question: false,
            running: false,
            live_question: false,
            replied_at: None,
        }
    }
}

fn outstanding(record: &Value) -> bool {
    matches!(
        record["state"].as_str(),
        Some("working" | "waiting" | "handed_off")
    )
}

impl Graph {
    fn worker_chat_activity(&self) -> BTreeMap<(String, String), WorkerChatActivity> {
        let mut activity = BTreeMap::new();
        for record in self.records.values() {
            let owner = &record["owner"];
            let (Some(folder), Some(chat)) = (
                owner["connectedFolderId"]
                    .as_str()
                    .or_else(|| (record["kind"] == "agent").then_some("amplefile-agent")),
                owner["conversationId"].as_str(),
            ) else {
                continue;
            };
            let waiting = outstanding(record);
            let reply = rows(record, "turns")
                .filter(|turn| turn["state"] == "succeeded")
                .filter_map(|turn| turn["settledAt"].as_str())
                .max();
            if !waiting && reply.is_none() {
                continue;
            }
            let current = activity
                .entry((folder.into(), chat.into()))
                .or_insert_with(|| WorkerChatActivity::new(folder, chat));
            current.working |= waiting;
            let needs_person = waiting
                && self
                    .waiting_questions(record)
                    .any(|question| question["respondent"] == "person");
            current.question |= needs_person;
            current.running |= matches!(record["state"].as_str(), Some("working" | "handed_off"));
            current.live_question |= needs_person && record["state"] == "working";
            if reply > current.replied_at.as_deref() {
                current.replied_at = reply.map(str::to_owned);
            }
        }
        activity
    }

    fn chat_request(&self, folder: &str, chat: &str) -> Option<&Value> {
        self.records
            .values()
            .filter(|r| {
                (r["owner"]["connectedFolderId"] == folder
                    || (folder == "amplefile-agent" && r["kind"] == "agent"))
                    && r["owner"]["conversationId"] == chat
            })
            .max_by_key(|r| {
                (
                    rows(r, "turns")
                        .last()
                        .and_then(|t| t["acceptedAt"].as_str()),
                    r["requestId"].as_str(),
                )
            })
    }

    fn label(&self, record: &Value) -> &'static str {
        match record["state"].as_str() {
            Some("handed_off") => "Working with Other Workers",
            Some("waiting")
                if self
                    .waiting_questions(record)
                    .any(|q| q["respondent"] == "person" && q["state"] == "open") =>
            {
                "Needs Your Answer"
            }
            Some("waiting")
                if self
                    .waiting_questions(record)
                    .any(|q| q["respondent"] == "person" && q["state"] == "answered") =>
            {
                "Ready to Continue"
            }
            Some("waiting") => "Waiting for a Worker",
            Some("done") => "Finished",
            Some("partial") => "Partly Finished",
            Some("failed") => "Couldn’t Finish",
            Some("stopped") => "Stopped",
            Some("expired") => "Time Window Ended",
            _ => "Working",
        }
    }

    fn chat_work(&self, folder: &str, chat: &str, live: bool) -> io::Result<Option<ChatWork>> {
        let Some(record) = self.chat_request(folder, chat) else {
            return Ok(None);
        };
        let request_id = string(record, "requestId")?;
        let task_id = rows(record, "turns")
            .last()
            .and_then(|t| t["taskId"].as_str())
            .and_then(|id| id.parse().ok())
            .ok_or_else(missing)?;
        let can_stop = outstanding(record) && record["stopRequestedAt"].is_null();
        let can_continue = !live && !can_stop && self.delivery(&request_id, true)?.is_some();
        let can_reply = !live
            && self
                .person_reply_request((folder != "amplefile-agent").then_some(folder), chat)
                .is_some();
        let background = !live && request_jobs(record).any(|job| job["state"] == "running");
        let mut files = Vec::new();
        let mut registry = None;
        let summary = if can_stop {
            None
        } else {
            self.result_files(record, &mut files, &mut registry)?
        };
        let mut children = Vec::new();
        for child in rows(record, "childRequestIds").filter_map(|id| self.records.get(id.as_str()?))
        {
            children.push(WorkChild {
                title: self
                    .folder_name(child, &mut registry)
                    .unwrap_or("AmpleFile")
                    .into(),
                label: self.label(child).into(),
            });
            if !can_stop && !outstanding(child) {
                self.result_files(child, &mut files, &mut registry)?;
            }
        }
        let mut seen = HashSet::new();
        files.retain(|file| seen.insert((file.connected_folder_id.clone(), file.path.clone())));
        let label = if background {
            "Running in the background"
        } else {
            self.label(record)
        };
        let detail = if can_continue {
            Some("The delegated work is ready. Continue to bring its results together.".into())
        } else if background {
            Some(
                request_jobs(record)
                    .filter(|j| j["state"] == "running")
                    .filter_map(|j| j["name"].as_str())
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        } else if record["state"] == "expired" {
            Some("This request’s time window ended. Its saved work remains; start a new message to pick it up.".into())
        } else {
            None
        };
        Ok(Some(ChatWork {
            request_id,
            task_id,
            state: serde_json::from_value(record["state"].clone()).unwrap_or_default(),
            label: label.into(),
            detail,
            can_stop,
            can_continue,
            can_reply,
            had_questions: self.family_had_questions(record),
            question_count: self
                .waiting_questions(record)
                .filter(|question| question["respondent"] == "person")
                .count(),
            children,
            files,
            placements: Vec::new(),
            summary,
            checklist: rows(&record["checklist"], "items")
                .filter_map(|item| {
                    Some(WorkCheck {
                        text: item["text"].as_str()?.into(),
                        status: item["status"].as_str()?.into(),
                    })
                })
                .collect(),
        }))
    }

    fn family_had_questions(&self, root: &Value) -> bool {
        let mut work = vec![root];
        let mut visited = HashSet::new();
        while let Some(record) = work.pop() {
            if !visited.insert(record["requestId"].as_str()) {
                continue;
            }
            if rows(record, "questionIds").next().is_some() {
                return true;
            }
            work.extend(
                rows(record, "childRequestIds").filter_map(|id| self.records.get(id.as_str()?)),
            );
        }
        false
    }

    fn folder_name<'a>(
        &self,
        record: &'a Value,
        registry: &'a mut Option<Option<amplefile_core::Registry>>,
    ) -> Option<&'a str> {
        let owner = &record["owner"];
        owner["connectedFolderName"].as_str().or_else(|| {
            let id = owner["connectedFolderId"].as_str()?;
            let registry = registry.get_or_insert_with(|| {
                self.base
                    .parent()
                    .and_then(|state| amplefile_core::Registry::load(state).ok())
            });
            Some(registry.as_ref()?.select(id).ok()?.name.as_str())
        })
    }

    fn result_files(
        &self,
        record: &Value,
        out: &mut Vec<WorkFile>,
        registry: &mut Option<Option<amplefile_core::Registry>>,
    ) -> io::Result<Option<String>> {
        let Some(report) = rows(record, "results").last() else {
            return Ok(None);
        };
        let id = string(record, "requestId")?;
        let result_id = string(report, "resultId")?;
        if !safe_id(&id, "req") || !safe_id(&result_id, "res") {
            return Err(invalid("Invalid recorded result id."));
        }
        let result: Value = serde_json::from_reader(File::open(
            self.base
                .join("results")
                .join(id)
                .join(format!("{result_id}.json")),
        )?)?;
        let envelope = &result["envelope"];
        if let Some(folder) = record["owner"]["connectedFolderId"].as_str() {
            let name = self
                .folder_name(record, registry)
                .unwrap_or("Connected Folder");
            out.extend(rows(envelope, "files").filter_map(|file| {
                Some(WorkFile {
                    connected_folder_id: folder.into(),
                    connected_folder_name: name.into(),
                    path: file["path"].as_str()?.into(),
                })
            }));
        }
        Ok(envelope["summary"].as_str().map(str::to_owned))
    }
}

impl Engine {
    pub fn worker_chat_activity(&self) -> Vec<WorkerChatActivity> {
        let state = lock(&self.inner.state);
        let mut activity = lock(&self.inner.graph).worker_chat_activity();
        for active in state.active.values() {
            if let Some(folder) = active
                .record
                .connected_folder_id
                .as_deref()
                .or_else(|| active.record.is_agent.then_some("amplefile-agent"))
            {
                let chat = &active.record.request.chat_id;
                let status = activity
                    .entry((folder.to_owned(), chat.clone()))
                    .or_insert_with(|| WorkerChatActivity::new(folder, chat));
                status.working = true;
                status.running = true;
                let live_question =
                    active.record.interaction.is_some() || active.record.native_question.is_some();
                status.question |=
                    active.record.interaction.is_some() || active.record.is_agent && live_question;
                status.live_question |= live_question;
            }
        }
        activity.into_values().collect()
    }

    pub fn chat_work(&self, folder: &str, chat: &str) -> io::Result<Option<ChatWork>> {
        let live = if folder == "amplefile-agent" {
            lock(&self.inner.state)
                .active
                .values()
                .any(|active| active.record.is_agent && active.record.request.chat_id == chat)
        } else {
            self.running_worker_chat(folder, chat).is_some()
        };
        lock(&self.inner.graph).chat_work(folder, chat, live)
    }

    pub fn continue_chat_work(
        &self,
        id: Uuid,
        folder: &str,
        chat: &str,
        request: &str,
    ) -> io::Result<TurnRecord> {
        let batch = {
            let graph = lock(&self.inner.graph);
            let record = graph
                .chat_request(folder, chat)
                .filter(|r| r["requestId"] == request)
                .ok_or_else(missing)?;
            if outstanding(record) {
                return Err(invalid(
                    "This work cannot continue here. Open the Chat for its current state.",
                ));
            }
            graph.delivery(request, true)?.ok_or_else(missing)?
        };
        let template = self.get(batch.template)?;
        let owns_chat = if template.is_agent {
            folder == "amplefile-agent"
        } else {
            template.connected_folder_id.as_deref() == Some(folder)
        };
        if !owns_chat || template.request.chat_id != chat {
            return Err(missing());
        }
        self.launch_delivery(id, template, &batch)
    }
}
