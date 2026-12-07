//! Worker and AmpleFile Agent conversations share their lifecycle. The owner
//! determines the transcript, model choice, and which tasks may be observed.
use crate::{Server, Surface, folder_ref};
use amplefile_core::{ChatMessage, ConnectedFolder, Registry};
use amplefile_engine::{Harness, TurnRecord, TurnRequest, TurnStatus};
use chrono::{DateTime, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io, path::Path};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub enum Selection {
    Task(String),
    Chat(String),
}
#[derive(Serialize, Deserialize)]
pub enum ConversationAct {
    List,
    Steer {
        target: Uuid,
        caller: Option<Uuid>,
        text: String,
    },
    Send {
        #[serde(default)]
        attachments: Vec<String>,
        #[serde(default)]
        caller_cwd: Option<std::path::PathBuf>,
        chat: Option<String>,
        prompt: String,
        harness: Option<Harness>,
        model: Option<String>,
        parent: Option<Uuid>,
    },
    Status(Selection),
    Result {
        selection: Selection,
        messages: usize,
    },
    Abort {
        chat: String,
    },
    Ask {
        task: Uuid,
        question: String,
        options: Vec<String>,
        respondent: String,
    },
    Answer {
        question: String,
        answer: String,
    },
    Report {
        task: Uuid,
        envelope: Value,
    },
    Handoff {
        task: Uuid,
        destination: String,
        chat: Option<String>,
        message: String,
    },
    Children {
        task: Uuid,
    },
}
impl ConversationAct {
    pub fn name(&self, agent: bool) -> &'static str {
        match self {
            Self::List => {
                if agent {
                    "agent.list"
                } else {
                    "chats.list"
                }
            }
            Self::Steer { .. } => "chat.steer",
            Self::Send { .. } => {
                if agent {
                    "agent.send"
                } else {
                    "chat.send"
                }
            }
            Self::Status(_) => {
                if agent {
                    "agent.status"
                } else {
                    "chat.status"
                }
            }
            Self::Result { .. } => {
                if agent {
                    "agent.result"
                } else {
                    "chat.result"
                }
            }
            Self::Abort { .. } => {
                if agent {
                    "agent.abort"
                } else {
                    "chat.abort"
                }
            }
            Self::Ask { .. } => {
                if agent {
                    "agent.ask"
                } else {
                    "chat.ask"
                }
            }
            Self::Answer { .. } => {
                if agent {
                    "agent.answer"
                } else {
                    "chat.answer"
                }
            }
            Self::Report { .. } => "chat.report",
            Self::Handoff { .. } => "chat.handoff",
            Self::Children { .. } => "chat.children",
        }
    }
}
fn absent(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("{what} not found in this Chat scope."),
    )
}
fn conflict(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, msg)
}
pub(crate) fn timestamp(ms: u64) -> Option<String> {
    DateTime::from_timestamp_millis(ms.try_into().ok()?)
        .map(|t| t.to_rfc3339_opts(SecondsFormat::Millis, true))
}
fn state(r: &TurnRecord) -> &'static str {
    match r.status {
        TurnStatus::Running => "running",
        TurnStatus::Succeeded => "succeeded",
        TurnStatus::Failed | TurnStatus::Interrupted => "failed",
        TurnStatus::Stopped => "aborted",
    }
}
fn message(m: &ChatMessage) -> Value {
    let mut v = json!({"id":m.id,"role":m.role,"content":m.content,"createdAt":m.created_at});
    if m.details.get("interruption").is_some_and(|i| !i.is_null()) {
        v["interrupted"] = true.into();
    }
    v
}
fn count(v: &Value) -> usize {
    v.as_array().map_or(0, Vec::len)
}
fn request_ref(r: &Value, scope: Option<&str>) -> Value {
    let root = if let Some(folder) = scope
        && r["rootId"] != r["requestId"]
    {
        json!(format!(
            "parent-{:x}",
            Sha256::digest(serde_json::to_vec(&(folder, &r["rootId"])).unwrap_or_default())
        ))
    } else {
        r["rootId"].clone()
    };
    json!({"id":r["requestId"],"rootId":root,"kind":r["kind"],"state":r["state"],"depth":r["depth"],
        "connectedFolderId":r["owner"]["connectedFolderId"],"connectedFolderName":r["owner"]["connectedFolderName"],"conversationId":r["owner"]["conversationId"],
        "deadline":r["deadline"],"openQuestions":0,"children":count(&r["childRequestIds"]),"results":count(&r["results"])})
}
fn sent(r: &TurnRecord) -> Value {
    json!({"taskId":r.request.id,"conversationId":r.request.chat_id,"messageId":r.user_message_id()})
}
fn owner(r: &TurnRecord, folder: Option<&str>) -> bool {
    match folder {
        Some(id) => r.connected_folder_id.as_deref() == Some(id) && !r.is_agent,
        None => r.is_agent,
    }
}
impl Server {
    fn by_task(&self, folder: Option<&str>, task: Uuid) -> io::Result<TurnRecord> {
        let r = self.engine.get(task)?;
        if !owner(&r, folder) {
            return Err(absent("Task"));
        }
        Ok(r)
    }
    fn latest(&self, folder: Option<&str>, chat: &str) -> io::Result<Option<TurnRecord>> {
        Ok(self
            .engine
            .list(Some(chat))?
            .into_iter()
            .rev()
            .find(|r| owner(r, folder)))
    }
    fn task_status(&self, r: &TurnRecord, scope: Option<&str>) -> io::Result<Value> {
        let detail = self.engine.request(&r.request.id.to_string())?;
        let record = &detail["record"];
        let questions: Vec<_> = detail["questions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|q| q["state"] == "open")
            .collect();
        let waiting = if questions.is_empty() {
            Value::Null
        } else {
            json!({"questions":questions})
        };
        let mut request = request_ref(record, scope);
        request["openQuestions"] = json!(questions.len());
        let wait = match record["state"].as_str() {
            Some("waiting") => "waiting",
            Some("working" | "handed_off") => "running",
            _ if !r.status.is_terminal() => "running",
            _ => "settled",
        };
        Ok(
            json!({"task":{"taskId":r.request.id,"state":state(r),"conversationId":r.request.chat_id,"messageId":r.status.is_terminal().then(||r.assistant_message_id()),"error":r.error,"endedAt":r.ended_at_ms.and_then(timestamp)},
            "waitState":wait,"waiting":waiting,"request":request}),
        )
    }
    fn saved_task(&self, task: &str, scope: Option<&str>, result: bool) -> io::Result<Value> {
        let row = match self.engine.recorded_turn(task, scope) {
            Ok(row) => row,
            Err(e) if e.kind() == io::ErrorKind::NotFound && !result => {
                return Ok(
                    json!({"task":{"taskId":task,"state":"unknown","conversationId":null,"messageId":null,"error":null,"endedAt":null},"request":null,"waiting":null,"waitState":"settled"}),
                );
            }
            Err(e) => return Err(e),
        };
        let detail = row["requestId"]
            .as_str()
            .and_then(|id| self.engine.request(id).ok())
            .filter(|d| {
                d["record"]["owner"]["connectedFolderId"].as_str() == scope
                    && d["record"]["owner"]["conversationId"] == row["conversationId"]
            });
        let request = detail.as_ref().map(|d| request_ref(&d["record"], scope));
        let questions = detail
            .as_ref()
            .and_then(|d| d["questions"].as_array())
            .into_iter()
            .flatten()
            .filter(|q| q["state"] == "open")
            .collect::<Vec<_>>();
        let waiting = (!questions.is_empty()).then(|| json!({"questions":questions}));
        if result {
            if waiting.is_some() {
                return Err(conflict("The request is waiting on an answer."));
            }
            if row["state"] != "succeeded" {
                return Err(io::Error::other(
                    row["error"]
                        .as_str()
                        .unwrap_or("The recorded turn did not succeed."),
                ));
            }
            let reply: ChatMessage = serde_json::from_value(row["message"].clone())
                .map_err(|_| absent("Turn response"))?;
            let envelope = detail
                .as_ref()
                .and_then(|d| d["results"].as_array())
                .and_then(|r| r.last())
                .map(|r| &r["envelope"]);
            return Ok(
                json!({"conversationId":row["conversationId"],"task":{"taskId":task,"state":row["state"],"endedAt":row["endedAt"]},"message":message(&reply),"request":request,"result":envelope}),
            );
        }
        Ok(
            json!({"task":{"taskId":task,"state":row["state"],"conversationId":row["conversationId"],"messageId":row["messageId"],"error":row["error"],"endedAt":row["endedAt"]},
            "request":request,"waiting":waiting,"waitState":if waiting.is_some(){"waiting"}else{"settled"}}),
        )
    }
    pub(crate) fn conversation(
        &self,
        id: Uuid,
        f: Option<&ConnectedFolder>,
        act: ConversationAct,
        surface: Surface,
    ) -> io::Result<Value> {
        let management = self.root.join("management");
        let root = f.map_or(management.as_path(), |f| f.root.as_path());
        let scope = f.map(|f| f.id.as_str());
        let agent = scope.is_none();
        let mut data = match act {
            ConversationAct::List => {
                json!({"conversations":if root.exists(){amplefile_core::list_chats(root)?}else{vec![]}})
            }
            ConversationAct::Steer {
                target,
                caller,
                text,
            } => {
                if let Some(caller) = caller {
                    self.by_task(scope, caller)?;
                    let detail = self.engine.request_for(caller, &target.to_string())?;
                    if detail["record"]["owner"]["connectedFolderId"].as_str() != scope {
                        return Err(absent("Task"));
                    }
                }
                self.engine.steer(id, scope, target, &text)?
            }
            ConversationAct::Send {
                attachments,
                caller_cwd,
                chat,
                prompt,
                harness,
                model,
                parent,
            } => {
                if let Some(chat) = &chat {
                    amplefile_core::read_chat(root, chat)?;
                }
                let chat = chat.unwrap_or_else(|| Uuid::new_v4().to_string());
                let (harness, model) = match harness {
                    Some(h) => (h, model),
                    None => {
                        let choice = self
                            .engine
                            .resolve_model(scope.or(Some("amplefile-agent")), Some(&chat))?;
                        (choice.id, model.or(Some(choice.model)))
                    }
                };
                let request = TurnRequest {
                    id,
                    chat_id: chat,
                    cwd: if agent {
                        caller_cwd.unwrap_or_else(|| root.to_owned())
                    } else {
                        root.to_owned()
                    },
                    harness,
                    prompt,
                    model,
                };
                let r = if agent {
                    self.engine.start_agent_attached(
                        request,
                        surface.label(),
                        parent,
                        &attachments,
                    )?
                } else {
                    self.start(request, scope, surface, parent, &attachments)?
                };
                sent(&r)
            }
            ConversationAct::Abort { chat } => {
                let mut stopped = false;
                if let Some(r) = self.latest(scope, &chat)? {
                    let status = self.task_status(&r, scope)?;
                    if status["waitState"] != "settled" {
                        self.engine.stop(r.request.id)?;
                        stopped = true;
                    }
                }
                json!({"conversationId":chat,"aborted":stopped})
            }
            ConversationAct::Status(Selection::Task(task)) if task.parse::<Uuid>().is_err() => {
                self.saved_task(&task, scope, false)?
            }
            ConversationAct::Status(Selection::Task(task)) => {
                match self.by_task(scope, task.parse().map_err(|_| absent("Task"))?) {
                    Ok(r) => self.task_status(&r, scope)?,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        json!({"task":{"taskId":task,"state":"unknown","conversationId":null,"messageId":null,"error":null,"endedAt":null},"request":null,"waiting":null,"waitState":"settled"})
                    }
                    Err(e) => return Err(e),
                }
            }
            ConversationAct::Status(Selection::Chat(chat)) => {
                let summary = amplefile_core::list_chats(root)?
                    .into_iter()
                    .find(|c| c.id == chat)
                    .ok_or_else(|| absent("Chat"))?;
                let running = self
                    .latest(scope, &chat)?
                    .is_some_and(|r| !r.status.is_terminal());
                json!({"conversation":summary,"state":if running{"running"}else{"idle"}})
            }
            ConversationAct::Result {
                selection: Selection::Task(task),
                ..
            } if task.parse::<Uuid>().is_err() => self.saved_task(&task, scope, true)?,
            ConversationAct::Result {
                selection: Selection::Task(task),
                ..
            } => {
                let mut r = self.by_task(scope, task.parse().map_err(|_| absent("Task"))?)?;
                let detail = self.engine.request(&task.to_string())?;
                if let Some(latest) = detail["record"]["turns"]
                    .as_array()
                    .and_then(|t| t.last())
                    .and_then(|t| t["taskId"].as_str())
                    .and_then(|s| s.parse().ok())
                {
                    r = self.by_task(scope, latest)?;
                }
                let status = self.task_status(&r, scope)?;
                if status["waitState"] != "settled" {
                    return Err(conflict("The request is outstanding. Use status or wait."));
                }
                match r.status {
                    TurnStatus::Stopped => return Err(conflict("The turn was stopped.")),
                    TurnStatus::Failed | TurnStatus::Interrupted => {
                        return Err(io::Error::other(
                            r.error.as_deref().unwrap_or("The turn failed."),
                        ));
                    }
                    TurnStatus::Running => return Err(conflict("The turn is still running.")),
                    TurnStatus::Succeeded => {}
                }
                let contents = amplefile_core::read_chat(root, &r.request.chat_id)?;
                let reply = contents
                    .iter()
                    .find(|m| m.id == r.assistant_message_id())
                    .ok_or_else(|| absent("Turn response"))?;
                let envelope = detail["results"]
                    .as_array()
                    .and_then(|a| a.last())
                    .map(|r| &r["envelope"]);
                json!({"conversationId":r.request.chat_id,"task":{"taskId":r.request.id,"state":"succeeded","endedAt":r.ended_at_ms.and_then(timestamp)},"message":message(reply),"request":status["request"],"result":envelope})
            }
            ConversationAct::Result {
                selection: Selection::Chat(chat),
                messages: limit,
            } => {
                if !(1..=100000).contains(&limit) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Choose between 1 and 100000 messages.",
                    ));
                }
                let rows: Vec<_> = amplefile_core::read_chat(root, &chat)?
                    .into_iter()
                    .filter(|m| matches!(m.role.as_str(), "assistant" | "user"))
                    .collect();
                let last = rows
                    .iter()
                    .rev()
                    .find(|m| m.role == "assistant")
                    .map(|m| &m.content);
                let running = self
                    .latest(scope, &chat)?
                    .is_some_and(|r| !r.status.is_terminal());
                json!({"conversationId":chat,"state":if running{"running"}else{"idle"},"total":rows.len(),"lastAssistant":last,"messages":rows.iter().skip(rows.len().saturating_sub(limit)).map(message).collect::<Vec<_>>()})
            }
            ConversationAct::Ask {
                task,
                question,
                options,
                respondent,
            } => json!({"question":self.engine.ask(id,scope,task,&question,&options,&respondent)?}),
            ConversationAct::Answer { question, answer } => {
                let _fence = self
                    .work_fence
                    .read()
                    .map_err(|_| io::Error::other("Active work reservation unavailable"))?;
                let r = self.engine.answer(id, scope, &question, &answer)?;
                json!({"questionId":question,"continuation":sent(&r)})
            }
            ConversationAct::Report { task, envelope } if !agent => {
                json!({"result":self.engine.report(id,scope,task,envelope)?})
            }
            ConversationAct::Handoff {
                task,
                destination,
                chat,
                message,
            } if !agent => {
                let _fence = self
                    .work_fence
                    .read()
                    .map_err(|_| io::Error::other("Active work reservation unavailable"))?;
                let r = self.engine.handoff(
                    id,
                    scope,
                    task,
                    &destination,
                    chat.as_deref(),
                    &message,
                )?;
                sent(&r)
            }
            ConversationAct::Children { task } if !agent => {
                let r = self.by_task(scope, task)?;
                let detail = self.engine.request(&r.request.id.to_string())?;
                let mut children = Vec::new();
                for child in detail["record"]["childRequestIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    let exposed = self.engine.request_for(
                        task,
                        child.as_str().ok_or_else(|| absent("Child request"))?,
                    )?;
                    let r = &exposed["record"];
                    children.push(json!({"taskId":r["turns"].as_array().and_then(|t|t.last()).map(|t|&t["taskId"]),"conversationId":r["owner"]["conversationId"],"connectedFolderId":r["owner"]["connectedFolderId"],"state":r["state"],"resultAvailable":count(&r["results"])>0}));
                }
                json!({"children":children})
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "This action needs a Worker Chat.",
                ));
            }
        };
        if let Some(folder) = f {
            data["connectedFolder"] = folder_ref(folder);
        }
        Ok(data)
    }
    pub(crate) fn request_read(&self, cwd: &Path, id: Option<&str>) -> io::Result<Value> {
        let reg = Registry::load(&self.root)?;
        if reg.context(cwd).is_some() || reg.context(&cwd.canonicalize()?).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Use chat status to follow work inside a Connected Folder.",
            ));
        }
        let records = self.engine.requests(None)?;
        if let Some(id) = id {
            let record = self.engine.request(id)?;
            return Ok(
                json!({"request":self.request_tree(record,&mut std::collections::HashSet::new())?}),
            );
        }
        let roots = records
            .iter()
            .filter(|r| r["rootId"] == r["requestId"])
            .map(|r| summary(r, None))
            .collect::<Vec<_>>();
        Ok(json!({"requests":roots,"truncated":false}))
    }
    fn request_tree(
        &self,
        detail: Value,
        seen: &mut std::collections::HashSet<String>,
    ) -> io::Result<Value> {
        let record = &detail["record"];
        let id = record["requestId"]
            .as_str()
            .ok_or_else(|| absent("Request"))?;
        if !seen.insert(id.to_owned()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Cyclic request graph.",
            ));
        }
        let mut v = summary(record, None);
        for field in [
            "parentRequestId",
            "parentTaskId",
            "content",
            "turns",
            "usage",
            "stopRequestedAt",
            "reconciledAt",
        ] {
            v[field] = record[field].clone();
        }
        v["jobs"] = record.get("jobs").cloned().unwrap_or_else(|| json!([]));
        v["questions"] = detail["questions"].clone();
        v["resultRecords"] = detail["results"].clone();
        let mut children = Vec::new();
        for child in record["childRequestIds"].as_array().into_iter().flatten() {
            children.push(
                self.request_tree(
                    self.engine
                        .request(child.as_str().ok_or_else(|| absent("Child"))?)?,
                    seen,
                )?,
            );
        }
        v["childRequests"] = children.into();
        Ok(v)
    }
}
fn summary(r: &Value, scope: Option<&str>) -> Value {
    let mut v = request_ref(r, scope);
    for key in [
        "surface",
        "createdAt",
        "updatedAt",
        "settledAt",
        "continuationCount",
        "limitHit",
    ] {
        v[key] = r[key].clone();
    }
    v["latestTaskId"] = r["turns"]
        .as_array()
        .and_then(|t| t.last())
        .map(|t| t["taskId"].clone())
        .unwrap_or(Value::Null);
    v
}
