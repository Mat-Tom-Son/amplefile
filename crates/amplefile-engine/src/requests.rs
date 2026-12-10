//! Keep release request, question and result files readable in both directions.
//! A short-lived transaction file makes changes spanning two append logs atomic
//! to the Engine and recoverable across process death. Recovery never dispatches.
use crate::{
    TurnRecord, TurnStatus, Uuid,
    error::RequestError,
    invalid, now, stamp,
    store::{self, Store},
};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io,
    path::PathBuf,
};

mod delivery;
mod journal;
mod projection;
pub use projection::{ChildRequests, ChildSummary, PersonQuestion};
use projection::{DelegatedRequest, RequestAccessSnapshot};
mod records;
use journal::Changes;
use records::*;
pub(crate) use records::{Field, JobDelivery, JobHistory, JobOutput, JobRecord};
pub use records::{Question, RequestDetail, RequestRecord};
mod work_view;
pub use work_view::{ChatWork, ChatWorkState, WorkFile, WorkPlacement, WorkerChatActivity};

pub(crate) fn missing() -> io::Error {
    RequestError::Missing.into()
}
fn same_task(v: &RequestTurn, task: Uuid) -> bool {
    v.task_id
        .as_deref()
        .is_some_and(|s| Uuid::parse_str(s) == Ok(task))
}
fn id(prefix: &str, key: Uuid) -> String {
    // Numbered tool receipts from the same turn share the first UUID group.
    let digest = format!("{:x}", Sha256::digest(key.as_bytes()));
    format!(
        "{prefix}-{}-{}",
        DateTime::<Utc>::from_timestamp_millis(now() as i64)
            .unwrap_or(DateTime::UNIX_EPOCH)
            .format("%Y%m%d%H%M%S"),
        &digest[..8]
    )
}
fn attachment_references(turn: &TurnRecord) -> Vec<AttachmentReference> {
    turn.attachments
        .iter()
        .map(|file| AttachmentReference {
            kind: file.kind.clone().into(),
            name: file.name.clone().into(),
            target: file.target.clone().into(),
            ..Default::default()
        })
        .collect()
}

fn safe_id(s: &str, kind: &str) -> bool {
    let Some(rest) = s.strip_prefix(kind).and_then(|s| s.strip_prefix('-')) else {
        return false;
    };
    let Some((date, rand)) = rest.split_once('-') else {
        return false;
    };
    date.len() == 14
        && date.bytes().all(|b| b.is_ascii_digit())
        && rand.len() == 8
        && rand.bytes().all(|b| b.is_ascii_hexdigit())
}
fn required<'a>(value: &'a Field<String>, key: &'static str) -> Result<&'a str, RequestError> {
    value.as_deref().ok_or(RequestError::DamagedField(key))
}

fn request_jobs(record: &RequestRecord) -> impl Iterator<Item = &Job> {
    record
        .jobs
        .iter()
        .filter(|job| job.service.as_ref() != Some(&true))
}

fn append<T>(field: &mut Field<Vec<T>>, key: &'static str, item: T) -> Result<(), RequestError> {
    field
        .as_mut()
        .ok_or(RequestError::DamagedField(key))?
        .push(item);
    Ok(())
}

fn append_continuation(
    request: &mut RequestRecord,
    mut turn: RequestTurn,
    at: &str,
) -> crate::EngineResult<()> {
    turn.role = "continuation".into();
    append(&mut request.turns, "turns", turn)?;
    request.state = "working".into();
    request.settled_at = Field::Null;
    request.updated_at = at.into();
    request.continuation_count =
        (request.continuation_count.as_ref().copied().unwrap_or(0) + 1).into();
    Ok(())
}

fn record_answer(question: &mut Question, answer: &str, task: Uuid, at: &str, owner: Option<&str>) {
    question.state = "answered".into();
    question.answer = answer.into();
    if question.answered_at.as_ref().is_none() {
        question.answered_at = at.into();
    }
    question.updated_at = at.into();
    question.continuation_task_id = task.to_string().into();
    question.answered_by_connected_folder_id = owner.map(str::to_owned).into();
}

pub(crate) struct Delivery {
    manual: bool,
    pub request: String,
    pub tasks: Vec<String>,
    pub jobs: Vec<String>,
    pub text: String,
    pub template: Uuid,
}
pub(crate) enum Admission<'a> {
    Compact,
    Delivery(&'a Delivery),
    Root {
        picture: bool,
        surface: &'a str,
        parent: Option<Uuid>,
        automation_title: Option<&'a str>,
    },
    Answer {
        question: &'a str,
        text: &'a str,
        owner: Option<&'a str>,
    },
}
pub(crate) struct Graph {
    provider_budget_usd: Option<f64>,
    base: PathBuf,
    pending: PathBuf,
    owners: PathBuf,
    records: BTreeMap<String, RequestRecord>,
    questions: BTreeMap<String, Question>,
    tasks: HashMap<String, String>,
    compact_after: [u64; 2],
}

pub(crate) struct RequestSnapshot {
    results_root: PathBuf,
    record: RequestRecord,
    questions: Vec<Question>,
}

impl RequestSnapshot {
    pub(crate) fn load(self) -> crate::EngineResult<RequestDetail> {
        let mut results = Vec::new();
        for reference in self.record.results.iter() {
            let result = required(&reference.result_id, "resultId")?;
            let request = required(&self.record.request_id, "requestId")?;
            if !safe_id(result, "res") || !safe_id(request, "req") {
                return Err(invalid("Invalid recorded result id.").into());
            }
            results.push(serde_json::from_reader(File::open(
                self.results_root
                    .join(request)
                    .join(format!("{result}.json")),
            )?)?);
        }
        Ok(RequestDetail {
            record: self.record,
            questions: self.questions,
            results,
        })
    }
}
impl Graph {
    pub(super) fn record_action(
        &mut self,
        task: Uuid,
        mut action: Action,
    ) -> crate::EngineResult<()> {
        let key = self.tasks.get(&task.to_string()).ok_or_else(missing)?;
        let mut record = self.records.get(key).ok_or_else(missing)?.clone();
        let at = stamp(now());
        action.at = at.clone().into();
        append(&mut record.actions, "actions", action)?;
        record.updated_at = at.to_owned().into();
        self.commit(Changes {
            records: vec![record],
            ..Default::default()
        })
    }
    pub(crate) fn mark_native_children(&mut self, task: Uuid) -> crate::EngineResult<()> {
        let id = self.tasks.get(&task.to_string()).ok_or_else(missing)?;
        let mut record = self.records.get(id).ok_or_else(missing)?.clone();
        let ids = record.native_child_turns.get_or_insert_default();
        let task = task.to_string();
        if ids.contains(&task) {
            return Ok(());
        }
        ids.push(task);
        self.commit(Changes {
            records: vec![record],
            ..Default::default()
        })
    }

    pub(crate) fn chat_edges(
        &self,
        scopes: &[String],
    ) -> (Vec<crate::child_chats::Edge>, Vec<Uuid>) {
        let mut edges = vec![];
        let mut native = vec![];
        for record in self.records.values() {
            let folder = record
                .owner()
                .connected_folder_id
                .as_deref()
                .unwrap_or("amplefile-agent");
            if !scopes.iter().any(|s| s == folder) {
                continue;
            }
            native.extend(
                record
                    .native_child_turns
                    .iter()
                    .filter_map(|v| v.parse::<Uuid>().ok()),
            );
            let Some(chat) = record.owner().conversation_id.as_deref() else {
                continue;
            };
            let Some(origin) = chat
                .strip_prefix("chat-")
                .and_then(|v| self.tasks.get(v))
                .and_then(|id| self.records.get(id))
            else {
                continue;
            };
            // delegate creates an independent Chat; thread.send later continues the same branch.
            if origin.surface.as_deref() != Some("system") || origin.owner != record.owner {
                continue;
            }
            let Some(parent) = origin
                .parent_request_id
                .as_deref()
                .and_then(|id| self.records.get(id))
            else {
                continue;
            };
            if parent.owner().connected_folder_id.as_deref()
                != record.owner().connected_folder_id.as_deref()
            {
                continue;
            }
            let Some(parent_chat) = parent
                .owner()
                .conversation_id
                .as_deref()
                .filter(|id| *id != chat)
            else {
                continue;
            };
            let Some(task) = record
                .turns
                .iter()
                .last()
                .and_then(|t| t.task_id.as_deref())
                .and_then(|id| id.parse().ok())
            else {
                continue;
            };
            let question = record
                .question_ids
                .iter()
                .filter_map(|q| self.questions.get(q))
                .any(|q| {
                    q.state.as_deref() == Some("open") && q.respondent.as_deref() == Some("person")
                });
            let parent_task = origin
                .parent_task_id
                .as_deref()
                .and_then(|id| id.parse().ok());
            edges.push(crate::child_chats::Edge {
                folder: folder.into(),
                parent: parent_chat.into(),
                parent_task,
                chat: chat.into(),
                task,
                state: record.state.as_deref().unwrap_or("").into(),
                question,
            });
        }
        (edges, native)
    }

    pub fn list(&self, folder: Option<&str>) -> Vec<RequestRecord> {
        let mut out = self
            .records
            .values()
            .filter(|v| folder.is_none_or(|f| v.owner().connected_folder_id.as_deref() == Some(f)))
            .cloned()
            .collect::<Vec<_>>();
        out.sort_by(|a, b| b.updated_at.as_deref().cmp(&a.updated_at.as_deref()));
        out
    }
    pub fn open_person_questions(&self, folder: Option<&str>, chat: &str) -> Vec<PersonQuestion> {
        let mut visible: Vec<_> = self
            .records
            .values()
            .filter(|r| {
                r.owner().conversation_id.as_deref() == Some(chat)
                    && r.owner().connected_folder_id.as_deref() == folder
            })
            .flat_map(|r| self.waiting_questions(r))
            .filter(|q| q.respondent.as_deref() == Some("person"))
            .map(|q| PersonQuestion {
                question_id: q.question_id.as_ref().cloned(),
                request_id: q.request_id.as_ref().cloned(),
                text: q.text.as_ref().cloned(),
                options: q.options.as_ref().cloned().unwrap_or_default(),
                asked_at: q.asked_at.as_ref().cloned(),
                saved_answer: if q.state.as_deref() == Some("answered") {
                    q.answer.as_ref().cloned()
                } else {
                    None
                },
            })
            .collect();
        visible.sort_by(|a, b| {
            (a.asked_at.as_deref(), a.question_id.as_deref())
                .cmp(&(b.asked_at.as_deref(), b.question_id.as_deref()))
        });
        visible.truncate(4);
        visible
    }

    pub fn open_question_count(&self, id: &str) -> usize {
        self.records
            .get(id)
            .into_iter()
            .flat_map(|r| r.question_ids.iter())
            .filter_map(|k| self.questions.get(k))
            .filter(|q| q.state.as_deref() == Some("open"))
            .count()
    }
    pub(crate) fn turn_lineage(
        &self,
        request: &str,
        task: Uuid,
    ) -> crate::EngineResult<crate::turn_context::Lineage> {
        let record = self.records.get(request).ok_or_else(missing)?;
        let task = task.to_string();
        let first = record
            .turns
            .iter()
            .next()
            .and_then(|turn| turn.task_id.as_deref());
        let answered_question = record.question_ids.iter().map(String::as_str).find(|id| {
            self.questions
                .get(*id)
                .is_some_and(|q| q.continuation_task_id.as_deref() == Some(task.as_str()))
        });
        Ok(crate::turn_context::Lineage {
            parent_task: record.parent_task_id.as_deref().map(str::to_owned),
            first_task: first.and_then(|id| id.parse().ok()),
            assignment: (first != Some(task.as_str()))
                .then(|| record.assignment.as_deref().map(str::to_owned))
                .flatten(),
            answered_question: answered_question.map(str::to_owned),
            checklist: record
                .checklist
                .as_ref()
                .and_then(|c| c.items.as_ref())
                .map(serde_json::to_value)
                .transpose()?,
        })
    }
    pub(crate) fn is_delegated(&self, task: Uuid) -> bool {
        self.tasks
            .get(&task.to_string())
            .and_then(|id| self.records.get(id))
            .is_some_and(|request| request.parent_task_id.as_ref().is_some())
    }
    pub(crate) fn snapshot(&self, id: &str) -> crate::EngineResult<RequestSnapshot> {
        let record = self
            .records
            .get(id)
            .or_else(|| self.tasks.get(id).and_then(|key| self.records.get(key)))
            .ok_or_else(missing)?;
        Ok(RequestSnapshot {
            results_root: self.base.join("results"),
            record: record.clone(),
            questions: record
                .question_ids
                .iter()
                .filter_map(|id| self.questions.get(id).cloned())
                .collect(),
        })
    }

    pub fn direct_children(
        &self,
        task: Uuid,
        scope: Option<&str>,
    ) -> crate::EngineResult<ChildRequests> {
        let id = self.tasks.get(&task.to_string()).ok_or_else(missing)?;
        let parent = self
            .records
            .get(id)
            .filter(|r| r.owner().connected_folder_id.as_deref() == scope)
            .ok_or_else(missing)?;
        let mut children = vec![];
        for child in parent.child_request_ids.iter() {
            let node = self
                .records
                .get(child)
                .filter(|n| n.parent_request_id.as_deref() == Some(id.as_str()))
                .ok_or_else(missing)?;
            children.push(ChildSummary {
                task_id: node
                    .turns
                    .iter()
                    .last()
                    .and_then(|turn| turn.task_id.as_ref())
                    .cloned(),
                request_id: node.request_id.as_ref().cloned(),
                conversation_id: node.owner().conversation_id.as_ref().cloned(),
                connected_folder_id: node.owner().connected_folder_id.as_ref().cloned(),
                state: node.state.as_ref().cloned(),
                result_available: node.results.iter().next().is_some(),
            });
        }
        Ok(ChildRequests { children })
    }
    pub fn snapshot_for(
        &self,
        caller: Uuid,
        requested: &str,
    ) -> crate::EngineResult<RequestAccessSnapshot> {
        let caller = self.tasks.get(&caller.to_string()).ok_or_else(missing)?;
        let id = self
            .records
            .get(requested)
            .and_then(|record| record.request_id.as_deref())
            .or_else(|| self.tasks.get(requested).map(String::as_str))
            .ok_or_else(missing)?;
        let delegated = if caller == id {
            None
        } else {
            let child = &self.records[id];
            if child.parent_request_id.as_deref() != Some(caller) {
                return Err(crate::EngineError::Denied(
                    "This request was not handed off by the calling task's request.".into(),
                ));
            }
            Some(DelegatedRequest {
                request_id: id.to_owned(),
                parent_request_id: caller.clone(),
                state: child.state.as_ref().cloned(),
                owner: child.owner.as_ref().cloned(),
                updated_at: child.updated_at.as_ref().cloned(),
                task_id: child
                    .turns
                    .iter()
                    .last()
                    .and_then(|turn| turn.task_id.as_ref())
                    .cloned(),
            })
        };
        Ok(RequestAccessSnapshot {
            snapshot: self.snapshot(id)?,
            delegated,
        })
    }
    pub fn authorize_chat(
        &self,
        caller: &RequestRecord,
        folder: &str,
        chat: &str,
    ) -> crate::EngineResult<()> {
        if !caller.stop_requested_at.as_ref().is_none()
            || !matches!(
                caller.state.as_deref(),
                Some("working" | "handed_off" | "waiting")
            )
        {
            return Err(invalid("The calling request has stopped.").into());
        }
        if caller.owner().connected_folder_id.as_deref() == Some(folder)
            && caller.owner().conversation_id.as_deref() == Some(chat)
        {
            return Ok(());
        }
        self.handed_to(caller, folder, chat)
    }
    pub fn handed_to(
        &self,
        caller: &RequestRecord,
        folder: &str,
        chat: &str,
    ) -> crate::EngineResult<()> {
        if self.records.values().any(|r| {
            r.owner().connected_folder_id.as_deref() == Some(folder)
                && r.owner().conversation_id.as_deref() == Some(chat)
                && r.parent_request_id
                    .as_deref()
                    .and_then(|id| self.records.get(id))
                    .is_some_and(|p| p.owner == caller.owner)
        }) {
            return Ok(());
        }
        Err(invalid("This Chat has not handed work to the selected Chat.").into())
    }
    pub fn in_lineage(&self, origin: Uuid, folder: Option<&str>, task: Option<Uuid>) -> bool {
        let Some(r) = self
            .tasks
            .get(&origin.to_string())
            .and_then(|r| self.records.get(r))
        else {
            return false;
        };
        let root = &r.root_id;
        if let Some(t) = task
            && self
                .tasks
                .get(&t.to_string())
                .and_then(|id| self.records.get(id))
                .is_some_and(|r| &r.root_id == root)
        {
            return true;
        }
        folder.is_some_and(|f| {
            self.records
                .values()
                .any(|r| &r.root_id == root && r.owner().connected_folder_id.as_deref() == Some(f))
        })
    }
    pub fn own(&self, task: Uuid, owner: Option<&str>) -> crate::EngineResult<RequestRecord> {
        let r = self
            .tasks
            .get(&task.to_string())
            .and_then(|id| self.records.get(id))
            .ok_or_else(missing)?;
        self.check_budget(r)?;
        if r.owner().connected_folder_id.as_deref() != owner {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::PermissionDenied,
                "This task belongs to another Chat owner.",
            ));
        }
        if !r.turns.iter().any(|t| {
            same_task(t, task) && matches!(t.state.as_deref(), Some("running" | "accepted"))
        }) {
            return Err(invalid("This task has already finished.").into());
        }
        Ok(r.clone())
    }
    pub fn begin(
        &mut self,
        record: &TurnRecord,
        admission: &Admission,
    ) -> crate::EngineResult<String> {
        let task = record.request.id;
        let at = stamp(record.started_at_ms);
        if self.tasks.contains_key(&task.to_string()) {
            return Err(invalid("An existing request already owns this task.").into());
        }
        let turn = RequestTurn {
            task_id: task.to_string().into(),
            accepted_at: at.clone().into(),
            role: "origin".into(),
            state: "running".into(),
            settled_at: Field::Null,
            message_id: Field::Null,
            error: Field::Null,
            ..Default::default()
        };
        let mut c = Changes::default();
        if matches!(
            admission,
            Admission::Root {
                parent: None,
                picture: false,
                surface: "cli" | "main-window" | "renderer" | "popover",
                automation_title: None,
            }
        ) && let Some(pending) = self.person_reply_request(
            record.connected_folder_id.as_deref(),
            &record.request.chat_id,
        ) {
            let mut request = pending.clone();
            let owner = record.connected_folder_id.as_deref();
            let answer = crate::limits::answer_projection(&record.request.prompt);
            for mut question in self
                .waiting_questions(&request)
                .filter(|q| {
                    q.state.as_deref() == Some("open") && q.respondent.as_deref() == Some("person")
                })
                .cloned()
            {
                record_answer(&mut question, &answer, task, &at, owner);
                c.questions.push(question);
            }
            if !c.questions.is_empty() {
                self.check_budget(&request)?;
                let rid = required(&request.request_id, "requestId")?.to_owned();
                append_continuation(&mut request, turn, &at)?;
                request.content = crate::limits::request_projection(&record.request.prompt).into();
                request.attachments = attachment_references(record).into();
                c.records.push(request);
                c.native_owner = Some(rid.clone());
                self.commit(c)?;
                return Ok(rid);
            }
        }
        let rid = match admission {
            Admission::Compact => {
                return Err(invalid("Compaction has a separate kernel task.").into());
            }
            Admission::Root {
                parent,
                surface,
                automation_title,
                ..
            } => {
                if !matches!(
                    *surface,
                    "cli" | "popover" | "main-window" | "renderer" | "system"
                ) {
                    return Err(invalid("Unknown request surface.").into());
                }
                let rid = id("req", task);
                if self.records.contains_key(&rid) {
                    return Err(crate::EngineError::with_kind(
                        io::ErrorKind::AlreadyExists,
                        "Request identity collision.",
                    ));
                }
                let mut root = rid.clone();
                let mut parent_id = Field::Null;
                let mut depth = 0;
                if let Some(parent) = parent {
                    let mut r = self
                        .tasks
                        .get(&parent.to_string())
                        .and_then(|id| self.records.get(id))
                        .cloned()
                        .ok_or_else(missing)?;
                    self.check_budget(&r)?;
                    if !r
                        .turns
                        .iter()
                        .any(|t| same_task(t, *parent) && t.state.as_deref() == Some("running"))
                        || !r.stop_requested_at.as_ref().is_none()
                    {
                        return Err(invalid("The parent task is no longer running.").into());
                    }
                    if record.is_agent && !r.owner().connected_folder_id.as_ref().is_none() {
                        return Err(invalid(
                            "A Worker cannot transfer its private Chat to the AmpleFile Agent.",
                        )
                        .into());
                    }
                    root = required(&r.root_id, "rootId")?.to_owned();
                    parent_id = r.request_id.clone();
                    depth = r.depth.as_ref().copied().unwrap_or(0) + 1;
                    append(&mut r.child_request_ids, "childRequestIds", rid.clone())?;
                    r.updated_at = at.to_owned().into();
                    c.records.push(r);
                }
                let owner = Owner {
                    conversation_id: record.request.chat_id.clone().into(),
                    connected_folder_id: record
                        .connected_folder_id
                        .clone()
                        .map_or(Field::Missing, Field::Present),
                    ..Default::default()
                };
                let projection = crate::limits::request_projection(&record.request.prompt);
                let kind = match (automation_title, record.is_agent, *surface) {
                    (Some(_), _, _) => "automation",
                    (_, true, _) => "agent",
                    (_, false, "cli") => "cli",
                    _ => "connected-folder",
                };
                c.records.push(RequestRecord {
                    schema: "amplefile.request.v1".into(),
                    request_id: rid.clone().into(),
                    kind: kind.into(),
                    root_id: root.into(),
                    parent_request_id: parent_id,
                    parent_task_id: parent.map(|id| id.to_string()).into(),
                    depth: depth.into(),
                    owner: owner.into(),
                    surface: (*surface).into(),
                    created_at: at.clone().into(),
                    updated_at: at.into(),
                    settled_at: Field::Null,
                    deadline: Field::Null,
                    state: "working".into(),
                    turns: vec![turn].into(),
                    child_request_ids: vec![].into(),
                    question_ids: vec![].into(),
                    results: vec![].into(),
                    usage: RequestUsage {
                        turns: 0.into(),
                        input_tokens: 0.into(),
                        output_tokens: 0.into(),
                        amount_usd_complete: true.into(),
                        ..Default::default()
                    }
                    .into(),
                    continuation_count: 0.into(),
                    delivered_child_task_ids: vec![].into(),
                    continuation_state: Field::Null,
                    stop_requested_at: Field::Null,
                    limit_hit: Field::Null,
                    reconciled_at: Field::Null,
                    remote: Field::Null,
                    assignment: projection.clone().into(),
                    content: projection.into(),
                    attachments: attachment_references(record).into(),
                    actions: vec![].into(),
                    continued_from_task_id: Field::Null,
                    ..Default::default()
                });
                rid
            }
            Admission::Delivery(batch) => {
                let mut r = self
                    .records
                    .get(&batch.request)
                    .cloned()
                    .ok_or_else(missing)?;
                let eligible = self
                    .delivery(&batch.request, batch.manual)?
                    .ok_or_else(|| invalid("This child result was already delivered."))?;
                if eligible.tasks != batch.tasks || eligible.jobs != batch.jobs {
                    return Err(invalid("The child results changed.").into());
                }
                for task in &batch.tasks {
                    append(
                        &mut r.delivered_child_task_ids,
                        "deliveredChildTaskIds",
                        task.clone(),
                    )?;
                }
                if !batch.jobs.is_empty() {
                    r.delivered_job_ids
                        .get_or_insert_default()
                        .extend(batch.jobs.iter().cloned());
                }
                append_continuation(&mut r, turn, &at)?;
                r.continuation_state = Field::Null;
                c.records.push(r);
                batch.request.clone()
            }
            Admission::Answer {
                question,
                text,
                owner,
            } => {
                let mut q = self.questions.get(*question).cloned().ok_or_else(missing)?;
                let rid = required(&q.request_id, "requestId")?.to_owned();
                let mut r = self.records.get(&rid).cloned().ok_or_else(missing)?;
                self.check_budget(&r)?;
                self.answer_owner(&q, &r, *owner)?;
                if !(q.state.as_deref() == Some("open")
                    || (q.state.as_deref() == Some("answered")
                        && q.continuation_task_id.is_null()
                        && q.answer.as_deref() == Some(*text)))
                    || !r.stop_requested_at.as_ref().is_none()
                {
                    return Err(invalid("This question has already closed.").into());
                }
                record_answer(&mut q, text, task, &at, *owner);
                append_continuation(&mut r, turn, &at)?;
                r.content = text.to_owned().into();
                c.questions.push(q);
                c.records.push(r);
                rid
            }
        };
        c.native_owner = Some(rid.clone());
        self.commit(c)?;
        Ok(rid)
    }
    fn person_reply_request(&self, folder: Option<&str>, chat: &str) -> Option<&RequestRecord> {
        self.records
            .values()
            .filter(|r| {
                r.owner().connected_folder_id.as_deref() == folder
                    && r.owner().conversation_id.as_deref() == Some(chat)
                    && r.engine_child.as_ref().is_none()
            })
            .max_by_key(|r| (r.created_at.as_deref(), r.request_id.as_deref()))
            .filter(|r| {
                r.state.as_deref() == Some("waiting")
                    && r.stop_requested_at.as_ref().is_none()
                    && self.waiting_questions(r).any(|q| {
                        q.state.as_deref() == Some("open")
                            && q.respondent.as_deref() == Some("person")
                    })
            })
    }
    pub fn queue_answer(
        &mut self,
        owner: Option<&str>,
        id: &str,
        text: &str,
    ) -> crate::EngineResult<()> {
        let (mut q, r) = self.answering(owner, id)?;
        self.check_budget(&r)?;
        if !r.stop_requested_at.as_ref().is_none()
            || matches!(r.state.as_deref(), Some("stopped" | "expired"))
        {
            return Err(invalid("This request has closed.").into());
        }
        if q.state.as_deref() == Some("answered")
            && q.continuation_task_id.is_null()
            && q.answer.as_deref() == Some(text)
        {
            return Ok(());
        }
        if q.state.as_deref() != Some("open") {
            return Err(invalid("This question already has an answer.").into());
        }
        q.state = "answered".into();
        q.updated_at = stamp(now()).into();
        q.answered_at = q.updated_at.clone();
        q.answered_by_connected_folder_id = owner.map(str::to_owned).into();
        q.answer = text.into();
        self.commit(Changes {
            questions: vec![q],
            ..Default::default()
        })?;
        self.refresh(r.request_id.as_deref().ok_or_else(missing)?)
    }
    fn answer_owner(
        &self,
        q: &Question,
        r: &RequestRecord,
        owner: Option<&str>,
    ) -> crate::EngineResult<()> {
        let expected = if q.respondent.as_deref() == Some("parent") {
            self.records
                .get(r.parent_request_id.as_deref().ok_or_else(missing)?)
                .ok_or_else(missing)?
        } else {
            r
        };
        if expected.owner().connected_folder_id.as_deref() != owner {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::PermissionDenied,
                "This question belongs to a different respondent.",
            ));
        }
        Ok(())
    }
    pub fn answering(
        &self,
        owner: Option<&str>,
        question: &str,
    ) -> crate::EngineResult<(Question, RequestRecord)> {
        let q = self.questions.get(question).ok_or_else(missing)?;
        let r = self
            .records
            .get(required(&q.request_id, "requestId")?)
            .ok_or_else(missing)?;
        self.answer_owner(q, r, owner)?;
        Ok((q.clone(), r.clone()))
    }
    pub fn open_questions(&self) -> BTreeMap<String, Question> {
        self.questions
            .iter()
            .filter(|(_, q)| q.state.as_deref() == Some("open"))
            .map(|(id, q)| (id.clone(), q.clone()))
            .collect()
    }
    pub fn ask(
        &mut self,
        receipt: Uuid,
        task: Uuid,
        owner: Option<&str>,
        input: crate::QuestionInput<'_>,
    ) -> crate::EngineResult<Question> {
        let crate::QuestionInput {
            text,
            options,
            respondent,
            asynchronous,
        } = input;
        let mut r = self.own(task, owner)?;
        let respondent = if respondent == "parent" && r.parent_request_id.as_ref().is_none() {
            "person"
        } else {
            respondent
        };
        if !matches!(respondent, "person" | "parent") {
            return Err(invalid("This task has no such respondent.").into());
        }
        use crate::limits::{QUESTION_BYTES, QUESTION_CHOICE_BYTES, QUESTION_CHOICES, refusal};
        if text.len() > QUESTION_BYTES {
            return Err(refusal(format!(
                "A question may be at most {} KB of text.",
                QUESTION_BYTES / 1024
            ))
            .into());
        }
        if options.len() > QUESTION_CHOICES {
            return Err(refusal(format!(
                "A question may offer at most {QUESTION_CHOICES} choices."
            ))
            .into());
        }
        if options
            .iter()
            .any(|choice| choice.len() > QUESTION_CHOICE_BYTES)
        {
            return Err(refusal(format!(
                "Each choice may be at most {} KB of text.",
                QUESTION_CHOICE_BYTES / 1024
            ))
            .into());
        }
        if text.trim().is_empty() {
            return Err(invalid("A question cannot be empty.").into());
        }
        let options: Vec<_> = options.iter().map(|choice| choice.trim()).collect();
        let mut offered = std::collections::HashSet::new();
        for &choice in &options {
            if choice.is_empty() {
                return Err(invalid("A question choice cannot be empty.").into());
            }
            if choice.contains(['\n', '\r']) {
                return Err(invalid("A question choice must be one line.").into());
            }
            if !offered.insert(choice) {
                return Err(invalid("A question offers the same choice twice.").into());
            }
        }
        let at = stamp(now());
        let qid = id("q", receipt);
        let q = Question {
            schema: "amplefile.request-question.v1".into(),
            question_id: qid.clone().into(),
            request_id: r.request_id.clone(),
            root_id: r.root_id.as_ref().cloned().into(),
            task_id: task.to_string().into(),
            respondent: respondent.into(),
            text: text.into(),
            asked_at: at.clone().into(),
            updated_at: at.clone().into(),
            expires_at: Field::Null,
            state: "open".into(),
            answer: Field::Null,
            answered_at: Field::Null,
            continuation_task_id: Field::Null,
            answered_by_connected_folder_id: Field::Null,
            asynchronous: if asynchronous {
                true.into()
            } else {
                Field::Missing
            },
            options: if options.is_empty() {
                Field::Missing
            } else {
                options
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
                    .into()
            },
            ..Default::default()
        };
        append(&mut r.question_ids, "questionIds", qid)?;
        r.state = "waiting".into();
        r.updated_at = at.to_owned().into();
        let rid = required(&r.request_id, "requestId")?.to_owned();
        self.commit(Changes {
            records: vec![r],
            questions: vec![q.clone()],
            ..Default::default()
        })?;
        self.refresh(&rid)?;
        Ok(q)
    }
    pub fn report(
        &mut self,
        receipt: Uuid,
        task: Uuid,
        owner: Option<&str>,
        envelope: Value,
    ) -> crate::EngineResult<Value> {
        let mut r = self.own(task, owner)?;
        let obj = envelope
            .as_object()
            .ok_or_else(|| invalid("A result envelope must be an object."))?;
        use crate::limits::{RESULT_DATA_BYTES, SUMMARY_BYTES, refusal};
        if obj
            .keys()
            .any(|k| !matches!(k.as_str(), "outcome" | "summary" | "data" | "files"))
            || !matches!(
                envelope["outcome"].as_str(),
                Some("succeeded" | "partial" | "failed")
            )
        {
            return Err(invalid("Invalid result envelope.").into());
        }
        let summary = envelope["summary"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| invalid("A result needs a summary."))?;
        if summary.len() > SUMMARY_BYTES {
            return Err(refusal(format!(
                "A result summary may be at most {} KB of text.",
                SUMMARY_BYTES / 1024
            ))
            .into());
        }
        if serde_json::to_vec(&envelope["data"])?.len() > RESULT_DATA_BYTES {
            return Err(refusal(format!(
                "Result details may be at most {} KB of JSON.",
                RESULT_DATA_BYTES / 1024
            ))
            .into());
        }
        let file_count = envelope["files"].as_array().map_or(0, Vec::len);
        let at = stamp(now());
        let result_id = id("res", receipt);
        let rid = required(&r.request_id, "requestId")?.to_owned();
        let envelope: ResultEnvelope = serde_json::from_value(envelope)?;
        let result = ResultRecord {
            schema: "amplefile.request-result.v1".into(),
            result_id: result_id.clone().into(),
            request_id: rid.clone().into(),
            root_id: r.root_id.as_ref().cloned().into(),
            task_id: task.to_string().into(),
            recorded_at: at.clone().into(),
            receipt_id: receipt.to_string().into(),
            envelope: envelope.clone().into(),
            ..Default::default()
        };
        append(
            &mut r.results,
            "results",
            ResultReference {
                result_id: result_id.into(),
                task_id: task.to_string().into(),
                outcome: envelope.outcome,
                recorded_at: at.clone().into(),
                receipt_id: receipt.to_string().into(),
                file_count: file_count.into(),
                ..Default::default()
            },
        )?;
        r.updated_at = at.into();
        self.commit(Changes {
            records: vec![r],
            results: vec![result.clone()],
            ..Default::default()
        })?;
        self.refresh(&rid)?;
        Ok(serde_json::to_value(result)?)
    }
    pub fn job(&mut self, source: &JobRecord, recovered: bool) -> crate::EngineResult<()> {
        let rid = required(&source.request_id, "requestId")?;
        let Some(mut r) = self.records.get(rid).cloned() else {
            return Ok(());
        };
        let id = required(&source.job_id, "jobId")?;
        let jobs = r.jobs.get_or_insert_default();
        let state = match source.state.as_deref() {
            Some("accepted" | "running") => "running",
            Some(v) => v,
            None => return Err(invalid("Invalid job state.").into()),
        };
        let row = Job {
            job_id: id.into(),
            task_id: source.task_id.as_ref().cloned().into(),
            name: source.name.as_ref().cloned().into(),
            state: state.into(),
            started_at: source.created_at.as_ref().cloned().into(),
            settled_at: source.settled_at.as_ref().cloned().into(),
            exit_code: source.exit_code.as_ref().copied().into(),
            service: if source.service.as_ref() == Some(&true) {
                true.into()
            } else {
                Field::Missing
            },
            ..Default::default()
        };
        let identical =
            if let Some(existing) = jobs.iter_mut().find(|j| j.job_id.as_deref() == Some(id)) {
                let same = *existing == row;
                *existing = row;
                same
            } else {
                jobs.push(row);
                false
            };
        // Reopening never launches model work left by an old process.
        let mark = recovered && state != "running" && !r.delivered_job_ids.iter().any(|v| v == id);
        if mark {
            r.delivered_job_ids
                .get_or_insert_default()
                .push(id.to_owned());
        }
        if !identical || mark {
            r.updated_at = stamp(now()).into();
            self.commit(Changes {
                records: vec![r],
                ..Default::default()
            })?;
            self.refresh(rid)?;
        }
        Ok(())
    }
    pub fn checklist(
        &mut self,
        task: Uuid,
        owner: Option<&str>,
        items: Value,
    ) -> crate::EngineResult<Value> {
        let mut r = self.own(task, owner)?;
        let mut clean = vec![];
        for item in items
            .as_array()
            .filter(|a| a.len() <= 200)
            .ok_or_else(|| invalid("A checklist has at most 200 items."))?
        {
            let text = item["text"]
                .as_str()
                .filter(|s| s.len() <= 2048)
                .ok_or_else(|| invalid("A checklist item must fit in 2 KiB."))?
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if text.is_empty()
                || !matches!(item["status"].as_str(), Some("todo" | "doing" | "done"))
                || item.as_object().is_none_or(|o| o.len() != 2)
            {
                return Err(invalid("Invalid checklist item.").into());
            }
            clean.push(ChecklistItem {
                text: text.into(),
                status: item["status"].as_str().map(str::to_owned).into(),
                ..Default::default()
            });
        }
        let at = stamp(now());
        let checklist = if clean.is_empty() {
            Field::Missing
        } else {
            Checklist {
                task_id: task.to_string().into(),
                items: clean.into(),
                updated_at: at.clone().into(),
                ..Default::default()
            }
            .into()
        };
        let value = serde_json::to_value(&checklist)?;
        r.checklist = checklist;
        r.updated_at = at.into();
        self.commit(Changes {
            records: vec![r],
            ..Default::default()
        })?;
        Ok(value)
    }
    pub fn unsettled(&self, folder_id: &str) -> bool {
        self.unsettled_chat(Some(folder_id), None)
    }
    pub fn unsettled_chat(&self, folder_id: Option<&str>, chat: Option<&str>) -> bool {
        self.records.values().any(|r| {
            r.owner().connected_folder_id.as_deref() == folder_id
                && chat.is_none_or(|id| {
                    r.owner().conversation_id.as_deref() == Some(id)
                        || r.turns
                            .iter()
                            .any(|t| t.conversation_id.as_deref() == Some(id))
                })
                && (matches!(
                    r.state.as_deref(),
                    Some("waiting" | "working" | "handed_off")
                ) || r.continuation_state.as_deref() == Some("pending")
                    || r.turns
                        .iter()
                        .any(|t| matches!(t.state.as_deref(), Some("accepted" | "running")))
                    || r.jobs.iter().any(|j| j.state.as_deref() == Some("running")))
        })
    }
    pub fn stop(&mut self, task: Uuid) -> crate::EngineResult<Vec<Uuid>> {
        if !self.tasks.contains_key(&task.to_string()) {
            return Ok(vec![task]);
        }
        self.stop_key(&task.to_string())
    }
    pub fn stop_key(&mut self, key: &str) -> crate::EngineResult<Vec<Uuid>> {
        let rid = self.tasks.get(key).cloned().ok_or_else(missing)?;
        let mut queue = vec![rid.clone()];
        let mut seen = HashSet::new();
        let at = stamp(now());
        let mut c = Changes::default();
        let mut tasks = vec![];
        while let Some(id) = queue.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(mut r) = self.records.get(&id).cloned() else {
                continue;
            };
            queue.extend(r.child_request_ids.iter().cloned());
            if !matches!(
                r.state.as_deref(),
                Some("working" | "waiting" | "handed_off")
            ) {
                continue;
            }
            r.stop_requested_at = at.to_owned().into();
            r.updated_at = at.to_owned().into();
            r.settled_at = at.to_owned().into();
            r.state = "stopped".into();
            tasks.extend(
                r.jobs
                    .iter()
                    .filter(|j| j.state.as_deref() == Some("running"))
                    .filter_map(|j| j.task_id.as_deref()?.parse::<Uuid>().ok()),
            );
            tasks.extend(
                r.turns
                    .iter()
                    .filter(|t| matches!(t.state.as_deref(), Some("accepted" | "running")))
                    .filter_map(|t| t.task_id.as_deref()?.parse::<Uuid>().ok()),
            );
            for qid in r.question_ids.iter() {
                if let Some(mut q) = self
                    .questions
                    .get(qid)
                    .filter(|q| q.state.as_deref() == Some("open"))
                    .cloned()
                {
                    q.state = "cancelled".into();
                    q.updated_at = at.to_owned().into();
                    c.questions.push(q);
                }
            }
            c.records.push(r);
        }
        if !c.records.is_empty() {
            self.commit(c)?;
            self.refresh(&rid)?
        }
        Ok(tasks)
    }
    pub fn settle(&mut self, turn: &TurnRecord) -> crate::EngineResult<()> {
        let Some(rid) = self.tasks.get(&turn.request.id.to_string()).cloned() else {
            return Ok(());
        };
        let mut r = self.records.get(&rid).cloned().ok_or_else(missing)?;
        let item = r
            .turns
            .as_mut()
            .and_then(|ts| ts.iter_mut().find(|t| same_task(t, turn.request.id)))
            .ok_or_else(missing)?;
        if !matches!(item.state.as_deref(), Some("running" | "accepted")) {
            // The turn row can commit before its request and ancestors refresh.
            return self.refresh(&rid);
        }
        item.state = match turn.status {
            TurnStatus::Succeeded => "succeeded",
            TurnStatus::Stopped => "aborted",
            TurnStatus::Failed => "failed",
            TurnStatus::Interrupted => "interrupted",
            TurnStatus::Running => return Ok(()),
        }
        .into();
        let at = stamp(turn.ended_at_ms.unwrap_or_else(now));
        item.settled_at = at.to_owned().into();
        item.error = turn.error.clone().into();
        item.message_id = turn.assistant_message_id().into();
        r.updated_at = at.to_owned().into();
        if let Some(usage) = &turn.usage {
            r.usage.get_or_insert_default().accumulate(usage);
        }
        if turn.status == TurnStatus::Interrupted {
            r.reconciled_at = at.to_owned().into()
        }
        let mut changed = vec![];
        if let Some(cap) = self.provider_budget_usd
            && turn.usage.as_ref().is_some_and(|u| u.amount_usd.is_some())
        {
            let root_id = required(&r.root_id, "rootId")?;
            let root = self.records.get(root_id).ok_or_else(missing)?;
            if root.limit_hit.as_ref().is_none() {
                let spend = self
                    .records
                    .values()
                    .filter(|v| {
                        v.root_id.as_deref() == Some(root_id)
                            && v.request_id.as_deref() != Some(rid.as_str())
                    })
                    .filter_map(|v| v.usage.as_ref().map(RequestUsage::amount_usd))
                    .sum::<f64>()
                    + r.usage
                        .as_ref()
                        .map(RequestUsage::amount_usd)
                        .unwrap_or(0.0);
                if spend > cap {
                    let hit = Field::Present(LimitHit {
                        limit: "providerBudget".into(),
                        at: at.into(),
                        ..Default::default()
                    });
                    if root_id == rid {
                        r.limit_hit = hit;
                    } else {
                        let mut root = root.clone();
                        root.limit_hit = hit;
                        changed.push(root);
                    }
                }
            }
        }
        changed.push(r);
        self.commit(Changes {
            records: changed,
            ..Default::default()
        })?;
        self.refresh(&rid)
    }
    fn check_budget(&self, r: &RequestRecord) -> Result<(), RequestError> {
        if r.root_id
            .as_deref()
            .and_then(|id| self.records.get(id))
            .is_some_and(RequestRecord::provider_budget_hit)
        {
            return Err(RequestError::ProviderBudget(self.provider_budget_usd));
        }
        Ok(())
    }
    fn refresh(&mut self, rid: &str) -> crate::EngineResult<()> {
        let mut current = Some(rid.to_owned());
        let mut seen = HashSet::new();
        while let Some(id) = current {
            if !seen.insert(id.clone()) {
                return Err(invalid("Cyclic request ancestry.").into());
            }
            let mut r = self.records.get(&id).cloned().ok_or_else(missing)?;
            current = r.parent_request_id.as_deref().map(str::to_owned);
            if matches!(r.state.as_deref(), Some("stopped" | "expired")) {
                continue;
            }
            let latest = r.turns.iter().last();
            let turn_state = latest.and_then(|turn| turn.state.as_deref());
            let has_job =
                |state: &str| request_jobs(&r).any(|job| job.state.as_deref() == Some(state));
            let children = r
                .child_request_ids
                .iter()
                .map(|v| {
                    self.records
                        .get(v)
                        .and_then(|r| r.state.as_deref())
                        .unwrap_or("failed")
                })
                .collect::<Vec<_>>();
            let outcome = r
                .results
                .iter()
                .rfind(|item| latest.is_some_and(|turn| item.task_id == turn.task_id))
                .and_then(|item| item.outcome.as_deref());
            let state = if !r.stop_requested_at.as_ref().is_none() || turn_state == Some("aborted")
            {
                "stopped"
            } else if r.provider_budget_hit() {
                "failed"
            } else if self
                .waiting_questions(&r)
                .any(|q| q.asynchronous.as_ref() != Some(&true))
            {
                "waiting"
            } else if matches!(turn_state, Some("running" | "accepted"))
                || r.continuation_state.as_deref() == Some("pending")
                || has_job("running")
            {
                "working"
            } else if self.waiting_questions(&r).next().is_some() || children.contains(&"waiting") {
                "waiting"
            } else if children
                .iter()
                .any(|s| matches!(*s, "working" | "handed_off"))
            {
                "handed_off"
            } else if matches!(turn_state, Some("failed" | "interrupted"))
                || r.continuation_state.as_deref() == Some("failed")
                || has_job("interrupted")
                || children.contains(&"failed")
            {
                "failed"
            } else if children.iter().any(|s| matches!(*s, "stopped" | "expired")) {
                "stopped"
            } else if outcome == Some("failed") {
                "failed"
            } else if outcome == Some("partial") || children.contains(&"partial") {
                "partial"
            } else {
                "done"
            };
            if r.state.as_deref() != Some(state) {
                let at = stamp(now());
                r.state = state.into();
                r.updated_at = at.clone().into();
                r.settled_at = if matches!(state, "stopped" | "failed" | "partial" | "done") {
                    at.into()
                } else {
                    Field::Null
                };
                self.commit(Changes {
                    records: vec![r],
                    ..Default::default()
                })?;
            }
        }
        Ok(())
    }
}
