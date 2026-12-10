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

fn outstanding(record: &RequestRecord) -> bool {
    matches!(
        record.state.as_deref(),
        Some("working" | "waiting" | "handed_off")
    )
}

impl Graph {
    fn worker_chat_activity(&self) -> BTreeMap<(String, String), WorkerChatActivity> {
        let mut activity = BTreeMap::new();
        for record in self.records.values() {
            let owner = record.owner();
            let (Some(folder), Some(chat)) = (
                owner.connected_folder_id.as_deref().or_else(|| {
                    (record.kind.as_deref() == Some("agent")).then_some("amplefile-agent")
                }),
                owner.conversation_id.as_deref(),
            ) else {
                continue;
            };
            let waiting = outstanding(record);
            let reply = record
                .turns
                .iter()
                .filter(|turn| turn.state.as_deref() == Some("succeeded"))
                .filter_map(|turn| turn.settled_at.as_deref())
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
                    .any(|question| question.respondent.as_deref() == Some("person"));
            current.question |= needs_person;
            current.running |= matches!(record.state.as_deref(), Some("working" | "handed_off"));
            current.live_question |= needs_person && record.state.as_deref() == Some("working");
            if reply > current.replied_at.as_deref() {
                current.replied_at = reply.map(str::to_owned);
            }
        }
        activity
    }

    fn chat_request(&self, folder: &str, chat: &str) -> Option<&RequestRecord> {
        self.records
            .values()
            .filter(|r| {
                (r.owner().connected_folder_id.as_deref() == Some(folder)
                    || (folder == "amplefile-agent" && r.kind.as_deref() == Some("agent")))
                    && r.owner().conversation_id.as_deref() == Some(chat)
            })
            .max_by_key(|r| {
                (
                    r.turns.iter().last().and_then(|t| t.accepted_at.as_deref()),
                    r.request_id.as_deref(),
                )
            })
    }

    fn label(&self, record: &RequestRecord) -> &'static str {
        match record.state.as_deref() {
            Some("handed_off") => "Working with Other Workers",
            Some("waiting")
                if self.waiting_questions(record).any(|q| {
                    q.respondent.as_deref() == Some("person") && q.state.as_deref() == Some("open")
                }) =>
            {
                "Needs Your Answer"
            }
            Some("waiting")
                if self.waiting_questions(record).any(|q| {
                    q.respondent.as_deref() == Some("person")
                        && q.state.as_deref() == Some("answered")
                }) =>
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

    fn chat_work(
        &self,
        folder: &str,
        chat: &str,
        live: bool,
    ) -> crate::EngineResult<Option<ChatWork>> {
        let Some(record) = self.chat_request(folder, chat) else {
            return Ok(None);
        };
        let request_id = required(&record.request_id, "requestId")?;
        let task_id = record
            .turns
            .iter()
            .last()
            .and_then(|t| t.task_id.as_deref())
            .and_then(|id| id.parse().ok())
            .ok_or_else(missing)?;
        let can_stop = outstanding(record) && record.stop_requested_at.as_ref().is_none();
        let can_continue = !live && !can_stop && self.delivery(request_id, true)?.is_some();
        let can_reply = !live
            && self
                .person_reply_request((folder != "amplefile-agent").then_some(folder), chat)
                .is_some();
        let background =
            !live && request_jobs(record).any(|job| job.state.as_deref() == Some("running"));
        let mut files = Vec::new();
        let mut registry = None;
        let summary = if can_stop {
            None
        } else {
            self.result_files(record, &mut files, &mut registry)?
        };
        let mut children = Vec::new();
        for child in record
            .child_request_ids
            .iter()
            .filter_map(|id| self.records.get(id))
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
                    .filter(|j| j.state.as_deref() == Some("running"))
                    .filter_map(|j| j.name.as_deref())
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(", "),
            )
        } else if record.state.as_deref() == Some("expired") {
            Some("This request’s time window ended. Its saved work remains; start a new message to pick it up.".into())
        } else {
            None
        };
        Ok(Some(ChatWork {
            request_id: request_id.to_owned(),
            task_id,
            state: serde_json::from_value(serde_json::to_value(&record.state)?).unwrap_or_default(),
            label: label.into(),
            detail,
            can_stop,
            can_continue,
            can_reply,
            had_questions: self.family_had_questions(record),
            question_count: self
                .waiting_questions(record)
                .filter(|question| question.respondent.as_deref() == Some("person"))
                .count(),
            children,
            files,
            placements: Vec::new(),
            summary,
            checklist: record
                .checklist
                .as_ref()
                .into_iter()
                .flat_map(|c| c.items.iter())
                .filter_map(|item| {
                    Some(WorkCheck {
                        text: item.text.as_deref()?.into(),
                        status: item.status.as_deref()?.into(),
                    })
                })
                .collect(),
        }))
    }

    fn family_had_questions(&self, root: &RequestRecord) -> bool {
        let mut work = vec![root];
        let mut visited = HashSet::new();
        while let Some(record) = work.pop() {
            if !visited.insert(record.request_id.as_deref()) {
                continue;
            }
            if record.question_ids.iter().next().is_some() {
                return true;
            }
            work.extend(
                record
                    .child_request_ids
                    .iter()
                    .filter_map(|id| self.records.get(id)),
            );
        }
        false
    }

    fn folder_name<'a>(
        &self,
        record: &'a RequestRecord,
        registry: &'a mut Option<Option<amplefile_core::Registry>>,
    ) -> Option<&'a str> {
        let owner = record.owner();
        owner.connected_folder_name.as_deref().or_else(|| {
            let id = owner.connected_folder_id.as_deref()?;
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
        record: &RequestRecord,
        out: &mut Vec<WorkFile>,
        registry: &mut Option<Option<amplefile_core::Registry>>,
    ) -> crate::EngineResult<Option<String>> {
        let Some(report) = record.results.iter().last() else {
            return Ok(None);
        };
        let id = required(&record.request_id, "requestId")?;
        let result_id = required(&report.result_id, "resultId")?;
        if !safe_id(id, "req") || !safe_id(result_id, "res") {
            return Err(invalid("Invalid recorded result id.").into());
        }
        let result: ResultRecord = serde_json::from_reader(File::open(
            self.base
                .join("results")
                .join(id)
                .join(format!("{result_id}.json")),
        )?)?;
        let Some(envelope) = result.envelope.as_ref() else {
            return Ok(None);
        };
        if let Some(folder) = record.owner().connected_folder_id.as_deref() {
            let name = self
                .folder_name(record, registry)
                .unwrap_or("Connected Folder");
            out.extend(envelope.files.iter().filter_map(|file| {
                Some(WorkFile {
                    connected_folder_id: folder.into(),
                    connected_folder_name: name.into(),
                    path: file.path.as_deref()?.into(),
                })
            }));
        }
        Ok(envelope.summary.as_deref().map(str::to_owned))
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

    pub fn chat_work(&self, folder: &str, chat: &str) -> crate::EngineResult<Option<ChatWork>> {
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
    ) -> crate::EngineResult<TurnRecord> {
        let batch = {
            let graph = lock(&self.inner.graph);
            let record = graph
                .chat_request(folder, chat)
                .filter(|r| r.request_id.as_deref() == Some(request))
                .ok_or_else(missing)?;
            if outstanding(record) {
                return Err(invalid(
                    "This work cannot continue here. Open the Chat for its current state.",
                )
                .into());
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
            return Err(missing().into());
        }
        self.launch_delivery(id, template, &batch)
    }
}
