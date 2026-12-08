//! Keep release request, question and result files readable in both directions.
//! A short-lived transaction file makes changes spanning two append logs atomic
//! to the Engine and recoverable across process death. Recovery never dispatches.
use crate::{
    TurnRecord, TurnStatus, Uuid, invalid, now, stamp,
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
use journal::Changes;
mod work_view;
pub use work_view::{ChatWork, ChatWorkState, WorkFile, WorkPlacement, WorkerChatActivity};

pub(crate) fn missing() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "The requested work was not found.")
}
fn same_task(v: &Value, task: Uuid) -> bool {
    v["taskId"]
        .as_str()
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
fn string(v: &Value, key: &str) -> io::Result<String> {
    v[key].as_str().map(str::to_owned).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Damaged request field {key}."),
        )
    })
}
fn rows<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}
fn request_jobs(record: &Value) -> impl Iterator<Item = &Value> {
    rows(record, "jobs").filter(|job| job["service"] != true)
}
fn push(v: &mut Value, key: &str, item: Value) -> io::Result<()> {
    v[key]
        .as_array_mut()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Damaged request field {key}."),
            )
        })?
        .push(item);
    Ok(())
}

fn append_continuation(request: &mut Value, mut turn: Value, at: &str) -> io::Result<()> {
    turn["role"] = "continuation".into();
    push(request, "turns", turn)?;
    request["state"] = "working".into();
    request["settledAt"] = Value::Null;
    request["updatedAt"] = json!(at);
    request["continuationCount"] = (request["continuationCount"].as_u64().unwrap_or(0) + 1).into();
    Ok(())
}

fn record_answer(question: &mut Value, answer: &str, task: Uuid, at: &str, owner: Option<&str>) {
    question["state"] = "answered".into();
    question["answer"] = json!(answer);
    if question["answeredAt"].is_null() {
        question["answeredAt"] = json!(at);
    }
    question["updatedAt"] = json!(at);
    question["continuationTaskId"] = json!(task);
    question["answeredByConnectedFolderId"] = json!(owner);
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
    records: BTreeMap<String, Value>,
    questions: BTreeMap<String, Value>,
    tasks: HashMap<String, String>,
    compact_after: [u64; 2],
}
impl Graph {
    pub(super) fn record_action(&mut self, task: Uuid, mut action: Value) -> io::Result<()> {
        let key = self.tasks.get(&task.to_string()).ok_or_else(missing)?;
        let mut record = self.records.get(key).ok_or_else(missing)?.clone();
        let at = stamp(now());
        action["at"] = json!(at);
        push(&mut record, "actions", action)?;
        record["updatedAt"] = json!(at);
        self.commit(Changes {
            records: vec![record],
            ..Default::default()
        })
    }
    pub(crate) fn mark_native_children(&mut self, task: Uuid) -> io::Result<()> {
        let id = self.tasks.get(&task.to_string()).ok_or_else(missing)?;
        let mut record = self.records.get(id).ok_or_else(missing)?.clone();
        let mut ids = record["nativeChildTurns"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if ids.contains(&json!(task)) {
            return Ok(());
        }
        ids.push(json!(task));
        record["nativeChildTurns"] = Value::Array(ids);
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
            let folder = record["owner"]["connectedFolderId"]
                .as_str()
                .unwrap_or("amplefile-agent");
            if !scopes.iter().any(|s| s == folder) {
                continue;
            }
            native.extend(
                rows(record, "nativeChildTurns").filter_map(|v| v.as_str()?.parse::<Uuid>().ok()),
            );
            let Some(chat) = record["owner"]["conversationId"].as_str() else {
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
            if origin["surface"] != "system" || origin["owner"] != record["owner"] {
                continue;
            }
            let Some(parent) = origin["parentRequestId"]
                .as_str()
                .and_then(|id| self.records.get(id))
            else {
                continue;
            };
            if parent["owner"]["connectedFolderId"] != record["owner"]["connectedFolderId"] {
                continue;
            }
            let Some(parent_chat) = parent["owner"]["conversationId"]
                .as_str()
                .filter(|id| *id != chat)
            else {
                continue;
            };
            let Some(task) = rows(record, "turns")
                .last()
                .and_then(|t| t["taskId"].as_str())
                .and_then(|id| id.parse().ok())
            else {
                continue;
            };
            let question = rows(record, "questionIds")
                .filter_map(|q| self.questions.get(q.as_str()?))
                .any(|q| q["state"] == "open" && q["respondent"] == "person");
            let parent_task = origin["parentTaskId"]
                .as_str()
                .and_then(|id| id.parse().ok());
            edges.push(crate::child_chats::Edge {
                folder: folder.into(),
                parent: parent_chat.into(),
                parent_task,
                chat: chat.into(),
                task,
                state: record["state"].as_str().unwrap_or("").into(),
                question,
            });
        }
        (edges, native)
    }

    pub fn list(&self, folder: Option<&str>) -> Vec<Value> {
        let mut out = self
            .records
            .values()
            .filter(|v| folder.is_none_or(|f| v["owner"]["connectedFolderId"] == f))
            .cloned()
            .collect::<Vec<_>>();
        out.sort_by(|a, b| b["updatedAt"].as_str().cmp(&a["updatedAt"].as_str()));
        out
    }
    pub fn open_person_questions(&self, folder: Option<&str>, chat: &str) -> Vec<Value> {
        let mut visible: Vec<_> = self.records.values()
            .filter(|r| r["owner"]["conversationId"] == chat
                && r["owner"]["connectedFolderId"].as_str() == folder)
            .flat_map(|r| self.waiting_questions(r))
            .filter(|q| q["respondent"] == "person")
            .map(|q| json!({"questionId":q["questionId"], "requestId":q["requestId"], "text":q["text"],
                          "options":q["options"].as_array().cloned().unwrap_or_default(), "askedAt":q["askedAt"],
                          "savedAnswer": if q["state"] == "answered" { q["answer"].as_str() } else { None }}))
          .collect();
        visible.sort_by(|a, b| {
            (a["askedAt"].as_str(), a["questionId"].as_str())
                .cmp(&(b["askedAt"].as_str(), b["questionId"].as_str()))
        });
        visible.truncate(4);
        visible
    }

    pub fn open_question_count(&self, id: &str) -> usize {
        self.records
            .get(id)
            .into_iter()
            .flat_map(|r| rows(r, "questionIds"))
            .filter_map(|k| self.questions.get(k.as_str()?))
            .filter(|q| q["state"] == "open")
            .count()
    }
    pub(crate) fn turn_lineage(
        &self,
        request: &str,
        task: Uuid,
    ) -> io::Result<crate::turn_context::Lineage> {
        let record = self.records.get(request).ok_or_else(missing)?;
        let task = task.to_string();
        let first = rows(record, "turns")
            .next()
            .and_then(|turn| turn["taskId"].as_str());
        let answered_question = rows(record, "questionIds")
            .filter_map(|id| id.as_str())
            .find(|id| {
                self.questions
                    .get(*id)
                    .is_some_and(|q| q["continuationTaskId"] == task)
            });
        Ok(crate::turn_context::Lineage {
            parent_task: record["parentTaskId"].as_str().map(str::to_owned),
            first_task: first.and_then(|id| id.parse().ok()),
            assignment: (first != Some(task.as_str()))
                .then(|| record["assignment"].as_str().map(str::to_owned))
                .flatten(),
            answered_question: answered_question.map(str::to_owned),
            checklist: record
                .pointer("/checklist/items")
                .filter(|items| items.is_array())
                .cloned(),
        })
    }
    pub(crate) fn is_delegated(&self, task: Uuid) -> bool {
        self.tasks
            .get(&task.to_string())
            .and_then(|id| self.records.get(id))
            .is_some_and(|request| request["parentTaskId"].is_string())
    }
    pub fn show(&self, id: &str) -> io::Result<Value> {
        let r = self
            .records
            .get(id)
            .or_else(|| self.tasks.get(id).and_then(|key| self.records.get(key)))
            .ok_or_else(missing)?;
        let mut results = vec![];
        for rref in rows(r, "results") {
            let rid = string(rref, "resultId")?;
            let req = string(r, "requestId")?;
            if !safe_id(&rid, "res") || !safe_id(&req, "req") {
                return Err(invalid("Invalid recorded result id."));
            }
            let result: Value = serde_json::from_reader(File::open(
                self.base
                    .join("results")
                    .join(req)
                    .join(format!("{rid}.json")),
            )?)?;
            results.push(result);
        }
        Ok(json!({
            "record": r,
            "questions": rows(r,"questionIds").filter_map(|k|self.questions.get(k.as_str()?)).collect::<Vec<_>>(),
            "results": results
        }))
    }
    pub fn direct_children(&self, task: Uuid, scope: Option<&str>) -> io::Result<Value> {
        let id = self.tasks.get(&task.to_string()).ok_or_else(missing)?;
        let parent = self
            .records
            .get(id)
            .filter(|r| r["owner"]["connectedFolderId"].as_str() == scope)
            .ok_or_else(missing)?;
        let mut children = vec![];
        for child in rows(parent, "childRequestIds") {
            let node = self
                .records
                .get(child.as_str().ok_or_else(missing)?)
                .filter(|n| n["parentRequestId"].as_str() == Some(id.as_str()))
                .ok_or_else(missing)?;
            children.push(json!({
                "taskId": rows(node,"turns").last().map(|v|&v["taskId"]),
                "requestId": node["requestId"],
                "conversationId": node["owner"]["conversationId"],
                "connectedFolderId": node["owner"]["connectedFolderId"],
                "state": node["state"],
                "resultAvailable": rows(node,"results").next().is_some()
            }));
        }
        Ok(json!({"children":children}))
    }
    pub fn show_for(&self, caller: Uuid, requested: &str) -> io::Result<Value> {
        let caller = self.tasks.get(&caller.to_string()).ok_or_else(missing)?;
        let id = self
            .records
            .get(requested)
            .and_then(|r| r["requestId"].as_str())
            .or_else(|| self.tasks.get(requested).map(String::as_str))
            .ok_or_else(missing)?;
        if caller == id {
            return self.show(id);
        }
        let child = &self.records[id];
        if child["parentRequestId"].as_str() != Some(caller) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "This request was not handed off by the calling task's request.",
            ));
        }
        let show = self.show(id)?;
        Ok(json!({
            "record": {
                "requestId": id,
                "parentRequestId": caller,
                "state": child["state"],
                "owner": child["owner"],
                "updatedAt": child["updatedAt"],
                "taskId": rows(child,"turns").last().map(|t|&t["taskId"])
            },
            "questions": show["questions"].as_array().into_iter().flatten().filter(|q|q["respondent"]=="parent").collect::<Vec<_>>(),
            "results": show["results"]
        }))
    }
    pub fn authorize_chat(&self, caller: &Value, folder: &str, chat: &str) -> io::Result<()> {
        if !caller["stopRequestedAt"].is_null()
            || !matches!(
                caller["state"].as_str(),
                Some("working" | "handed_off" | "waiting")
            )
        {
            return Err(invalid("The calling request has stopped."));
        }
        if caller["owner"]["connectedFolderId"] == folder
            && caller["owner"]["conversationId"] == chat
        {
            return Ok(());
        }
        self.handed_to(caller, folder, chat)
    }
    pub fn handed_to(&self, caller: &Value, folder: &str, chat: &str) -> io::Result<()> {
        if self.records.values().any(|r| {
            r["owner"]["connectedFolderId"] == folder
                && r["owner"]["conversationId"] == chat
                && r["parentRequestId"]
                    .as_str()
                    .and_then(|id| self.records.get(id))
                    .is_some_and(|p| p["owner"] == caller["owner"])
        }) {
            return Ok(());
        }
        Err(invalid(
            "This Chat has not handed work to the selected Chat.",
        ))
    }
    pub fn in_lineage(&self, origin: Uuid, folder: Option<&str>, task: Option<Uuid>) -> bool {
        let Some(r) = self
            .tasks
            .get(&origin.to_string())
            .and_then(|r| self.records.get(r))
        else {
            return false;
        };
        let root = &r["rootId"];
        if let Some(t) = task
            && self
                .tasks
                .get(&t.to_string())
                .and_then(|id| self.records.get(id))
                .is_some_and(|r| &r["rootId"] == root)
        {
            return true;
        }
        folder.is_some_and(|f| {
            self.records
                .values()
                .any(|r| &r["rootId"] == root && r["owner"]["connectedFolderId"] == f)
        })
    }
    pub fn own(&self, task: Uuid, owner: Option<&str>) -> io::Result<Value> {
        let r = self
            .tasks
            .get(&task.to_string())
            .and_then(|id| self.records.get(id))
            .ok_or_else(missing)?;
        self.check_budget(r)?;
        if r["owner"]["connectedFolderId"].as_str() != owner {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "This task belongs to another Chat owner.",
            ));
        }
        if !rows(r, "turns").any(|t| {
            same_task(t, task) && matches!(t["state"].as_str(), Some("running" | "accepted"))
        }) {
            return Err(invalid("This task has already finished."));
        }
        Ok(r.clone())
    }
    pub fn begin(&mut self, record: &TurnRecord, admission: &Admission) -> io::Result<String> {
        let task = record.request.id;
        let at = stamp(record.started_at_ms);
        if self.tasks.contains_key(&task.to_string()) {
            return Err(invalid("An existing request already owns this task."));
        }
        let turn = json!({
            "taskId": task,
            "acceptedAt": at,
            "role": "origin",
            "state": "running",
            "settledAt": null,
            "messageId": null,
            "error": null
        });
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
                .filter(|q| q["state"] == "open" && q["respondent"] == "person")
                .cloned()
            {
                record_answer(&mut question, &answer, task, &at, owner);
                c.questions.push(question);
            }
            if !c.questions.is_empty() {
                self.check_budget(&request)?;
                let rid = string(&request, "requestId")?;
                append_continuation(&mut request, turn, &at)?;
                request["content"] =
                    crate::limits::request_projection(&record.request.prompt).into();
                request["attachments"] = json!(
                    record
                        .attachments
                        .iter()
                        .map(|file| file.reference())
                        .collect::<Vec<_>>()
                );
                c.records.push(request);
                c.native_owner = Some(rid.clone());
                self.commit(c)?;
                return Ok(rid);
            }
        }
        let rid = match admission {
            Admission::Compact => return Err(invalid("Compaction has a separate kernel task.")),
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
                    return Err(invalid("Unknown request surface."));
                }
                let rid = id("req", task);
                if self.records.contains_key(&rid) {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "Request identity collision.",
                    ));
                }
                let mut root = rid.clone();
                let mut parent_id = Value::Null;
                let mut depth = 0;
                if let Some(parent) = parent {
                    let mut r = self
                        .tasks
                        .get(&parent.to_string())
                        .and_then(|id| self.records.get(id))
                        .cloned()
                        .ok_or_else(missing)?;
                    self.check_budget(&r)?;
                    if !rows(&r, "turns").any(|t| same_task(t, *parent) && t["state"] == "running")
                        || !r["stopRequestedAt"].is_null()
                    {
                        return Err(invalid("The parent task is no longer running."));
                    }
                    if record.is_agent && !r["owner"]["connectedFolderId"].is_null() {
                        return Err(invalid(
                            "A Worker cannot transfer its private Chat to the AmpleFile Agent.",
                        ));
                    }
                    root = string(&r, "rootId")?;
                    parent_id = r["requestId"].clone();
                    depth = r["depth"].as_u64().unwrap_or(0) + 1;
                    push(&mut r, "childRequestIds", json!(rid))?;
                    r["updatedAt"] = json!(at);
                    c.records.push(r);
                }
                let mut owner = json!({"conversationId":record.request.chat_id});
                if let Some(f) = &record.connected_folder_id {
                    owner["connectedFolderId"] = json!(f);
                }
                let projection = crate::limits::request_projection(&record.request.prompt);
                let kind = match (automation_title, record.is_agent, *surface) {
                    (Some(_), _, _) => "automation",
                    (_, true, _) => "agent",
                    (_, false, "cli") => "cli",
                    _ => "connected-folder",
                };
                c.records.push(json!({
                    "schema": "amplefile.request.v1",
                    "requestId": rid,
                    "kind": kind,
                    "rootId": root,
                    "parentRequestId": parent_id,
                    "parentTaskId": parent,
                    "depth": depth,
                    "owner": owner,
                    "surface": surface,
                    "createdAt": at,
                    "updatedAt": at,
                    "settledAt": null,
                    "deadline": null,
                    "state": "working",
                    "turns": [turn],
                    "childRequestIds": [],
                    "questionIds": [],
                    "results": [],
                    "usage": {
                        "turns": 0,
                        "inputTokens": 0,
                        "outputTokens": 0,
                        "amountUsdComplete": true
                    },
                    "continuationCount": 0,
                    "deliveredChildTaskIds": [],
                    "continuationState": null,
                    "stopRequestedAt": null,
                    "limitHit": null,
                    "reconciledAt": null,
                    "remote": null,
                    "assignment": projection,
                    "content": projection,
                    "attachments": record.attachments.iter().map(|a|a.reference()).collect::<Vec<_>>(),
                    "actions": [],
                    "continuedFromTaskId": null
                }));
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
                    return Err(invalid("The child results changed."));
                }
                for task in &batch.tasks {
                    push(&mut r, "deliveredChildTaskIds", json!(task))?;
                }
                if !batch.jobs.is_empty() {
                    if r["deliveredJobIds"].is_null() {
                        r["deliveredJobIds"] = json!([]);
                    }
                    for job in &batch.jobs {
                        push(&mut r, "deliveredJobIds", json!(job))?;
                    }
                }
                append_continuation(&mut r, turn, &at)?;
                r["continuationState"] = Value::Null;
                c.records.push(r);
                batch.request.clone()
            }
            Admission::Answer {
                question,
                text,
                owner,
            } => {
                let mut q = self.questions.get(*question).cloned().ok_or_else(missing)?;
                let rid = string(&q, "requestId")?;
                let mut r = self.records.get(&rid).cloned().ok_or_else(missing)?;
                self.check_budget(&r)?;
                self.answer_owner(&q, &r, *owner)?;
                if !(q["state"] == "open"
                    || (q["state"] == "answered"
                        && q.get("continuationTaskId") == Some(&Value::Null)
                        && q["answer"] == *text))
                    || !r["stopRequestedAt"].is_null()
                {
                    return Err(invalid("This question has already closed."));
                }
                record_answer(&mut q, text, task, &at, *owner);
                append_continuation(&mut r, turn, &at)?;
                r["content"] = json!(text);
                c.questions.push(q);
                c.records.push(r);
                rid
            }
        };
        c.native_owner = Some(rid.clone());
        self.commit(c)?;
        Ok(rid)
    }
    fn person_reply_request(&self, folder: Option<&str>, chat: &str) -> Option<&Value> {
        self.records
            .values()
            .filter(|r| {
                r["owner"]["connectedFolderId"].as_str() == folder
                    && r["owner"]["conversationId"] == chat
                    && r["engineChild"].is_null()
            })
            .max_by_key(|r| (r["createdAt"].as_str(), r["requestId"].as_str()))
            .filter(|r| {
                r["state"] == "waiting"
                    && r["stopRequestedAt"].is_null()
                    && self
                        .waiting_questions(r)
                        .any(|q| q["state"] == "open" && q["respondent"] == "person")
            })
    }
    pub fn queue_answer(&mut self, owner: Option<&str>, id: &str, text: &str) -> io::Result<()> {
        let (mut q, r) = self.answering(owner, id)?;
        self.check_budget(&r)?;
        if !r["stopRequestedAt"].is_null()
            || matches!(r["state"].as_str(), Some("stopped" | "expired"))
        {
            return Err(invalid("This request has closed."));
        }
        if q["state"] == "answered"
            && q.get("continuationTaskId") == Some(&Value::Null)
            && q["answer"] == text
        {
            return Ok(());
        }
        if q["state"] != "open" {
            return Err(invalid("This question already has an answer."));
        }
        q["state"] = "answered".into();
        q["updatedAt"] = stamp(now()).into();
        q["answeredAt"] = q["updatedAt"].clone();
        q["answeredByConnectedFolderId"] = json!(owner);
        q["answer"] = text.into();
        self.commit(Changes {
            questions: vec![q],
            ..Default::default()
        })?;
        self.refresh(r["requestId"].as_str().ok_or_else(missing)?)
    }
    fn answer_owner(&self, q: &Value, r: &Value, owner: Option<&str>) -> io::Result<()> {
        let expected = if q["respondent"] == "parent" {
            self.records
                .get(r["parentRequestId"].as_str().ok_or_else(missing)?)
                .ok_or_else(missing)?
        } else {
            r
        };
        if expected["owner"]["connectedFolderId"].as_str() != owner {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "This question belongs to a different respondent.",
            ));
        }
        Ok(())
    }
    pub fn answering(&self, owner: Option<&str>, question: &str) -> io::Result<(Value, Value)> {
        let q = self.questions.get(question).ok_or_else(missing)?;
        let r = self
            .records
            .get(&string(q, "requestId")?)
            .ok_or_else(missing)?;
        self.answer_owner(q, r, owner)?;
        Ok((q.clone(), r.clone()))
    }
    pub fn open_questions(&self) -> BTreeMap<String, Value> {
        self.questions
            .iter()
            .filter(|(_, q)| q["state"] == "open")
            .map(|(id, q)| (id.clone(), q.clone()))
            .collect()
    }
    pub fn ask(
        &mut self,
        receipt: Uuid,
        task: Uuid,
        owner: Option<&str>,
        input: crate::QuestionInput<'_>,
    ) -> io::Result<Value> {
        let crate::QuestionInput {
            text,
            options,
            respondent,
            asynchronous,
        } = input;
        let mut r = self.own(task, owner)?;
        let respondent = if respondent == "parent" && r["parentRequestId"].is_null() {
            "person"
        } else {
            respondent
        };
        if !matches!(respondent, "person" | "parent") {
            return Err(invalid("This task has no such respondent."));
        }
        use crate::limits::{QUESTION_BYTES, QUESTION_CHOICE_BYTES, QUESTION_CHOICES, refusal};
        if text.len() > QUESTION_BYTES {
            return Err(refusal(format!(
                "A question may be at most {} KB of text.",
                QUESTION_BYTES / 1024
            )));
        }
        if options.len() > QUESTION_CHOICES {
            return Err(refusal(format!(
                "A question may offer at most {QUESTION_CHOICES} choices."
            )));
        }
        if options
            .iter()
            .any(|choice| choice.len() > QUESTION_CHOICE_BYTES)
        {
            return Err(refusal(format!(
                "Each choice may be at most {} KB of text.",
                QUESTION_CHOICE_BYTES / 1024
            )));
        }
        if text.trim().is_empty() {
            return Err(invalid("A question cannot be empty."));
        }
        let options: Vec<_> = options.iter().map(|choice| choice.trim()).collect();
        let mut offered = std::collections::HashSet::new();
        for &choice in &options {
            if choice.is_empty() {
                return Err(invalid("A question choice cannot be empty."));
            }
            if choice.contains(['\n', '\r']) {
                return Err(invalid("A question choice must be one line."));
            }
            if !offered.insert(choice) {
                return Err(invalid("A question offers the same choice twice."));
            }
        }
        let at = stamp(now());
        let qid = id("q", receipt);
        let mut q = json!({
            "schema": "amplefile.request-question.v1",
            "questionId": qid,
            "requestId": r["requestId"],
            "rootId": r["rootId"],
            "taskId": task,
            "respondent": respondent,
            "text": text,
            "askedAt": at,
            "updatedAt": at,
            "expiresAt": null,
            "state": "open",
            "answer": null,
            "answeredAt": null,
            "continuationTaskId": null,
            "answeredByConnectedFolderId": null
        });
        if asynchronous {
            q["asynchronous"] = true.into();
        }
        if !options.is_empty() {
            q["options"] = json!(options);
        }
        push(&mut r, "questionIds", json!(qid))?;
        r["state"] = "waiting".into();
        r["updatedAt"] = json!(at);
        let rid = string(&r, "requestId")?;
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
    ) -> io::Result<Value> {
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
            return Err(invalid("Invalid result envelope."));
        }
        let summary = envelope["summary"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| invalid("A result needs a summary."))?;
        if summary.len() > SUMMARY_BYTES {
            return Err(refusal(format!(
                "A result summary may be at most {} KB of text.",
                SUMMARY_BYTES / 1024
            )));
        }
        if serde_json::to_vec(&envelope["data"])?.len() > RESULT_DATA_BYTES {
            return Err(refusal(format!(
                "Result details may be at most {} KB of JSON.",
                RESULT_DATA_BYTES / 1024
            )));
        }
        let file_count = envelope["files"].as_array().map_or(0, Vec::len);
        let at = stamp(now());
        let result_id = id("res", receipt);
        let rid = string(&r, "requestId")?;
        let result = json!({
            "schema": "amplefile.request-result.v1",
            "resultId": result_id,
            "requestId": rid,
            "rootId": r["rootId"],
            "taskId": task,
            "recordedAt": at,
            "receiptId": receipt,
            "envelope": envelope
        });
        push(
            &mut r,
            "results",
            json!({
                "resultId": result_id,
                "taskId": task,
                "outcome": envelope["outcome"],
                "recordedAt": at,
                "receiptId": receipt,
                "fileCount": file_count
            }),
        )?;
        r["updatedAt"] = json!(at);
        self.commit(Changes {
            records: vec![r],
            results: vec![result.clone()],
            ..Default::default()
        })?;
        self.refresh(&rid)?;
        Ok(result)
    }
    pub fn job(&mut self, job: &Value, recovered: bool) -> io::Result<()> {
        let rid = string(job, "requestId")?;
        let Some(mut r) = self.records.get(&rid).cloned() else {
            return Ok(());
        };
        let id = string(job, "jobId")?;
        if r["jobs"].is_null() {
            r["jobs"] = json!([]);
        }
        let jobs = r["jobs"]
            .as_array_mut()
            .ok_or_else(|| invalid("Invalid request jobs."))?;
        let state = match job["state"].as_str() {
            Some("accepted" | "running") => "running",
            Some(v) => v,
            None => return Err(invalid("Invalid job state.")),
        };
        let mut row = json!({
            "jobId": id,
            "taskId": job["taskId"],
            "name": job["name"],
            "state": state,
            "startedAt": job["createdAt"],
            "settledAt": job["settledAt"],
            "exitCode": job["exitCode"]
        });
        if job["service"] == true {
            row["service"] = true.into();
        }
        let identical = if let Some(existing) = jobs.iter_mut().find(|j| j["jobId"] == id) {
            let same = *existing == row;
            *existing = row;
            same
        } else {
            jobs.push(row);
            false
        };
        // Reopening never launches model work left by an old process.
        let mark =
            recovered && state != "running" && !rows(&r, "deliveredJobIds").any(|v| v == &id);
        if mark {
            if r["deliveredJobIds"].is_null() {
                r["deliveredJobIds"] = json!([]);
            }
            push(&mut r, "deliveredJobIds", json!(id))?;
        }
        if !identical || mark {
            r["updatedAt"] = json!(stamp(now()));
            self.commit(Changes {
                records: vec![r],
                ..Default::default()
            })?;
            self.refresh(&rid)?;
        }
        Ok(())
    }
    pub fn checklist(
        &mut self,
        task: Uuid,
        owner: Option<&str>,
        items: Value,
    ) -> io::Result<Value> {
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
                return Err(invalid("Invalid checklist item."));
            }
            clean.push(json!({"text":text,"status":item["status"]}));
        }
        let at = stamp(now());
        let value = if clean.is_empty() {
            Value::Null
        } else {
            json!({"taskId":task,"items":clean,"updatedAt":at})
        };
        if value.is_null() {
            r.as_object_mut()
                .ok_or_else(|| invalid("Invalid request record."))?
                .remove("checklist");
        } else {
            r["checklist"] = value.clone();
        }
        r["updatedAt"] = json!(at);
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
            r["owner"]["connectedFolderId"].as_str() == folder_id
                && chat.is_none_or(|id| {
                    r["owner"]["conversationId"] == id
                        || rows(r, "turns").any(|t| t["conversationId"] == id)
                })
                && (matches!(
                    r["state"].as_str(),
                    Some("waiting" | "working" | "handed_off")
                ) || r["continuationState"] == "pending"
                    || rows(r, "turns")
                        .any(|t| matches!(t["state"].as_str(), Some("accepted" | "running")))
                    || rows(r, "jobs").any(|j| j["state"] == "running"))
        })
    }
    pub fn stop(&mut self, task: Uuid) -> io::Result<Vec<Uuid>> {
        if !self.tasks.contains_key(&task.to_string()) {
            return Ok(vec![task]);
        }
        self.stop_key(&task.to_string())
    }
    pub fn stop_key(&mut self, key: &str) -> io::Result<Vec<Uuid>> {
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
            queue.extend(
                rows(&r, "childRequestIds").filter_map(|id| id.as_str().map(str::to_owned)),
            );
            if !matches!(
                r["state"].as_str(),
                Some("working" | "waiting" | "handed_off")
            ) {
                continue;
            }
            r["stopRequestedAt"] = json!(at);
            r["updatedAt"] = json!(at);
            r["settledAt"] = json!(at);
            r["state"] = "stopped".into();
            tasks.extend(
                rows(&r, "jobs")
                    .filter(|j| j["state"] == "running")
                    .filter_map(|j| j["taskId"].as_str()?.parse::<Uuid>().ok()),
            );
            tasks.extend(
                rows(&r, "turns")
                    .filter(|t| matches!(t["state"].as_str(), Some("accepted" | "running")))
                    .filter_map(|t| t["taskId"].as_str()?.parse::<Uuid>().ok()),
            );
            for qid in rows(&r, "questionIds").filter_map(|v| v.as_str()) {
                if let Some(mut q) = self
                    .questions
                    .get(qid)
                    .filter(|q| q["state"] == "open")
                    .cloned()
                {
                    q["state"] = "cancelled".into();
                    q["updatedAt"] = json!(at);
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
    pub fn settle(&mut self, turn: &TurnRecord) -> io::Result<()> {
        let Some(rid) = self.tasks.get(&turn.request.id.to_string()).cloned() else {
            return Ok(());
        };
        let mut r = self.records.get(&rid).cloned().ok_or_else(missing)?;
        let item = r["turns"]
            .as_array_mut()
            .and_then(|ts| ts.iter_mut().find(|t| same_task(t, turn.request.id)))
            .ok_or_else(missing)?;
        if !matches!(item["state"].as_str(), Some("running" | "accepted")) {
            // The turn row can commit before its request and ancestors refresh.
            return self.refresh(&rid);
        }
        item["state"] = json!(match turn.status {
            TurnStatus::Succeeded => "succeeded",
            TurnStatus::Stopped => "aborted",
            TurnStatus::Failed => "failed",
            TurnStatus::Interrupted => "interrupted",
            TurnStatus::Running => return Ok(()),
        });
        let at = stamp(turn.ended_at_ms.unwrap_or_else(now));
        item["settledAt"] = json!(at);
        item["error"] = json!(turn.error);
        item["messageId"] = json!(turn.assistant_message_id());
        r["updatedAt"] = json!(at);
        if let Some(usage) = &turn.usage {
            crate::usage::accumulate(&mut r["usage"], usage);
        }
        if turn.status == TurnStatus::Interrupted {
            r["reconciledAt"] = json!(at)
        }
        let mut changed = vec![];
        if let Some(cap) = self.provider_budget_usd
            && turn.usage.as_ref().is_some_and(|u| u.amount_usd.is_some())
        {
            let root_id = string(&r, "rootId")?;
            let root = self.records.get(&root_id).ok_or_else(missing)?;
            if root["limitHit"].is_null() {
                let spend = self
                    .records
                    .values()
                    .filter(|v| v["rootId"] == root_id && v["requestId"] != rid)
                    .filter_map(|v| v["usage"]["amountUsd"].as_f64())
                    .sum::<f64>()
                    + r["usage"]["amountUsd"].as_f64().unwrap_or(0.0);
                if spend > cap {
                    let hit = json!({"limit":"providerBudget","at":at});
                    if root_id == rid {
                        r["limitHit"] = hit;
                    } else {
                        let mut root = root.clone();
                        root["limitHit"] = hit;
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
    fn check_budget(&self, r: &Value) -> io::Result<()> {
        if r["rootId"]
            .as_str()
            .and_then(|id| self.records.get(id))
            .is_some_and(|root| root["limitHit"]["limit"] == "providerBudget")
        {
            return Err(invalid(match self.provider_budget_usd {
                Some(cap) => format!("This request exceeded its ${cap} provider budget in Settings → Automations → Limits."),
                None => "This request exceeded its recorded provider budget in Settings → Automations → Limits.".into()
            }));
        }
        Ok(())
    }
    fn refresh(&mut self, rid: &str) -> io::Result<()> {
        let mut current = Some(rid.to_owned());
        let mut seen = HashSet::new();
        while let Some(id) = current {
            if !seen.insert(id.clone()) {
                return Err(invalid("Cyclic request ancestry."));
            }
            let mut r = self.records.get(&id).cloned().ok_or_else(missing)?;
            current = r["parentRequestId"].as_str().map(str::to_owned);
            if matches!(r["state"].as_str(), Some("stopped" | "expired")) {
                continue;
            }
            let latest = rows(&r, "turns").last();
            let turn_state = latest.and_then(|turn| turn["state"].as_str());
            let has_job = |state: &str| request_jobs(&r).any(|job| job["state"] == state);
            let children = rows(&r, "childRequestIds")
                .map(|v| {
                    v.as_str()
                        .and_then(|s| self.records.get(s))
                        .and_then(|r| r["state"].as_str())
                        .unwrap_or("failed")
                })
                .collect::<Vec<_>>();
            let outcome = rows(&r, "results")
                .filter(|item| latest.is_some_and(|turn| item["taskId"] == turn["taskId"]))
                .last()
                .and_then(|item| item["outcome"].as_str());
            let state = if !r["stopRequestedAt"].is_null() || turn_state == Some("aborted") {
                "stopped"
            } else if r["limitHit"]["limit"] == "providerBudget" {
                "failed"
            } else if self
                .waiting_questions(&r)
                .any(|q| q["asynchronous"] != true)
            {
                "waiting"
            } else if matches!(turn_state, Some("running" | "accepted"))
                || r["continuationState"] == "pending"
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
                || r["continuationState"] == "failed"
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
            if r["state"] != state {
                let at = stamp(now());
                r["state"] = json!(state);
                r["updatedAt"] = json!(at);
                r["settledAt"] = if matches!(state, "stopped" | "failed" | "partial" | "done") {
                    json!(at)
                } else {
                    Value::Null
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
