//! Worker and AmpleFile Agent conversations share their lifecycle. The owner
//! determines the transcript, model choice, and which tasks may be observed.
use crate::error::HostProblem;
use crate::{ActText, ChatAdmission, ChatStart, InputPath, Server, Surface, cli_input, folder_ref};
use amplefile_core::{ConnectedFolder, Registry};
use amplefile_engine::{Field, Question, RequestDetail, ResultEnvelope};
use amplefile_engine::{Harness, TurnRecord, TurnRequest, TurnStatus};
use chrono::{DateTime, SecondsFormat};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use std::{io, path::Path};
use uuid::Uuid;

mod placements;
mod views;
use placements::{AgentPlacements, placement_rows};
use views::*;

#[derive(Serialize, Deserialize)]
pub enum Selection {
    Task(String),
    Chat(String),
    Current,
}
#[derive(Serialize, Deserialize)]
pub enum ConversationAct {
    Copy {
        chat: String,
        title: Option<String>,
        prompt: Option<String>,
        caller: Option<Uuid>,
        agent_parent: Option<Uuid>,
    },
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
        #[serde(default)]
        use_current: bool,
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
        chat: Option<String>,
    },
    Ask {
        task: Uuid,
        question: ActText,
        options: Vec<String>,
        respondent: String,
        #[serde(default)]
        asynchronous: bool,
    },
    Answer {
        question: String,
        answer: ActText,
    },
    Report {
        task: Uuid,
        summary: ActText,
        outcome: String,
        files: Vec<String>,
        data: Option<Value>,
        data_file: Option<InputPath>,
    },
    Handoff {
        #[serde(default)]
        files: Vec<String>,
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
    pub(crate) fn has_text_file(&self) -> bool {
        matches!(
            self,
            Self::Report {
                summary: ActText::File(_),
                ..
            } | Self::Ask {
                question: ActText::File(_),
                ..
            } | Self::Answer {
                answer: ActText::File(_),
                ..
            }
        )
    }

    pub(crate) fn resolve_text_files(&mut self) -> crate::HostResult<()> {
        use crate::CliFile;
        match self {
            Self::Report { summary, .. } => summary.resolve_file(CliFile::Summary),
            Self::Ask { question, .. } => question.resolve_file(CliFile::Question),
            Self::Answer { answer, .. } => answer.resolve_file(CliFile::Answer),
            _ => Ok(()),
        }
    }

    pub fn name(&self, agent: bool) -> &'static str {
        match self {
            Self::Copy { .. } => "chat.copy",
            Self::List => "agent.list",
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
fn absent(what: &'static str) -> crate::HostError {
    HostProblem::MissingFromChat(what).into()
}
fn current_agent(root: &Path) -> crate::HostResult<Option<String>> {
    Ok(amplefile_core::list_chats(root)?
        .into_iter()
        .find(|chat| chat.archived_at.is_none())
        .map(|chat| chat.id))
}

fn require_current_agent(root: &Path) -> crate::HostResult<String> {
    current_agent(root)?.ok_or_else(|| HostProblem::MissingAgent.into())
}

pub(crate) fn timestamp(ms: u64) -> Option<String> {
    DateTime::from_timestamp_millis(ms.try_into().ok()?)
        .map(|t| t.to_rfc3339_opts(SecondsFormat::Millis, true))
}
fn completed_envelope(detail: &RequestDetail, task: &str, reply: &str) -> Option<ResultEnvelope> {
    let outcome = match detail.record.state.as_deref() {
        Some("done") => "succeeded",
        Some("partial") => "partial",
        Some("failed" | "stopped" | "expired") => "failed",
        _ => return None,
    };
    let mut envelope = if let Some(result) = detail
        .results
        .iter()
        .rev()
        .find(|r| r.task_id.as_deref() == Some(task))
    {
        result.envelope.as_ref().cloned().unwrap_or_default()
    } else {
        let summary = if reply.is_empty() {
            "The request ended without a reported result."
        } else {
            reply
        };
        const MAX: usize = 4 * 1024 * 1024;
        let summary = if summary.len() <= MAX {
            summary.to_owned()
        } else {
            let mut end = MAX - "…".len();
            while !summary.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}…", &summary[..end])
        };
        ResultEnvelope {
            summary: summary.into(),
            ..Default::default()
        }
    };
    envelope.outcome = outcome.into();
    Some(envelope)
}

fn question_pending(q: &Question) -> bool {
    (q.state.as_deref() == Some("open")
        || (q.state.as_deref() == Some("answered") && q.continuation_task_id.is_null()))
        && q.expires_at.as_deref().is_none_or(|at| {
            DateTime::parse_from_rfc3339(at)
                .is_ok_and(|v| v.timestamp_millis() > chrono::Utc::now().timestamp_millis())
        })
}
fn owner(r: &TurnRecord, folder: Option<&str>) -> bool {
    match folder {
        Some(id) => r.connected_folder_id.as_deref() == Some(id) && !r.is_agent,
        None => r.is_agent,
    }
}
struct CopyInput {
    chat: String,
    title: Option<String>,
    prompt: Option<String>,
    caller: Option<Uuid>,
    agent_parent: Option<Uuid>,
}

struct SendInput {
    attachments: Vec<String>,
    caller_cwd: Option<std::path::PathBuf>,
    chat: Option<String>,
    use_current: bool,
    prompt: String,
    harness: Option<Harness>,
    model: Option<String>,
    parent: Option<Uuid>,
}

struct AskInput {
    question: ActText,
    options: Vec<String>,
    respondent: String,
    asynchronous: bool,
}

struct ReportInput {
    summary: ActText,
    outcome: String,
    files: Vec<String>,
    data: Option<Value>,
    data_file: Option<InputPath>,
}

struct HandoffInput {
    destination: String,
    chat: Option<String>,
    message: String,
    files: Vec<String>,
}

impl Server {
    fn by_task(&self, folder: Option<&str>, task: Uuid) -> crate::HostResult<TurnRecord> {
        let r = self.engine.get(task)?;
        if !owner(&r, folder) {
            return Err(absent("Task"));
        }
        Ok(r)
    }
    fn latest(&self, folder: Option<&str>, chat: &str) -> crate::HostResult<Option<TurnRecord>> {
        Ok(self
            .engine
            .list(Some(chat))?
            .into_iter()
            .rev()
            .find(|r| owner(r, folder)))
    }
    fn task_status(&self, r: &TurnRecord, scope: Option<&str>) -> crate::HostResult<TaskStatus> {
        let detail = self.engine.request_detail(&r.request.id.to_string())?;
        let record = &detail.record;
        let questions: Vec<_> = detail
            .questions
            .iter()
            .filter(|q| question_pending(q))
            .collect();
        let waiting = waiting_ref(&questions);
        let mut request = request_ref(record, scope);
        request.open_questions = questions.len();
        let runtime_question = !r.status.is_terminal()
            && r.interaction.is_some()
            && record.stop_requested_at.as_ref().is_none();
        let wait_state = match record.state.as_deref() {
            _ if runtime_question || !questions.is_empty() => WaitState::Waiting,
            Some("waiting") => WaitState::Waiting,
            Some("working" | "handed_off") => WaitState::Running,
            _ if !r.status.is_terminal() => WaitState::Running,
            _ => WaitState::Settled,
        };
        Ok(TaskStatus {
            task: TaskView {
                task_id: r.request.id.to_string(),
                state: r.status.task_state().into(),
                conversation_id: r.request.chat_id.clone().into(),
                message_id: r
                    .status
                    .is_terminal()
                    .then(|| r.assistant_message_id())
                    .into(),
                error: r.error.clone().into(),
                ended_at: r.ended_at_ms.and_then(timestamp).into(),
            },
            request: Some(request),
            waiting,
            wait_state,
            agent: r.is_agent.then(|| AgentPlacements::from_record(record)),
            waiting_for_runtime_answer: runtime_question,
        })
    }
    pub(crate) fn chat_work(
        &self,
        scope: &str,
        chat: &str,
    ) -> crate::HostResult<Option<amplefile_engine::ChatWork>> {
        let mut work = self.engine.chat_work(scope, chat)?;
        if scope == "amplefile-agent"
            && let Some(work) = &mut work
        {
            let detail = self.engine.request_detail(&work.task_id.to_string())?;
            let record = &detail.record;
            if !matches!(record.state.as_deref(), Some("working" | "handed_off")) {
                work.placements = placement_rows(record);
            }
        }
        Ok(work)
    }

    fn saved_task(
        &self,
        task: &str,
        scope: Option<&str>,
        result: bool,
    ) -> crate::HostResult<Value> {
        let row = match self.engine.recorded_turn_view(task, scope) {
            Ok(row) => row,
            Err(e) if e.kind() == io::ErrorKind::NotFound && !result => {
                return Ok(serde_json::to_value(TaskStatus::unknown(task))?);
            }
            Err(e) => return Err(e.into()),
        };
        let detail = self.engine.request_detail(task).ok().filter(|d| {
            d.record.owner().connected_folder_id.as_deref() == scope
                && d.record.owner().conversation_id.as_deref() == row.conversation_id.as_str()
        });

        let questions = detail
            .iter()
            .flat_map(|d| d.questions.iter())
            .filter(|q| question_pending(q))
            .collect::<Vec<_>>();
        let request = detail.as_ref().map(|d| {
            let mut view = request_ref(&d.record, scope);
            view.open_questions = questions.len();
            view
        });
        let waiting = waiting_ref(&questions);
        if result {
            if waiting.is_some() {
                return Err(HostProblem::WaitingForAnswer.into());
            }
            if row.state != "succeeded" {
                return Err(row.error.as_str().map_or_else(
                    || HostProblem::RecordedTurnFailed.into(),
                    crate::HostError::failure,
                ));
            }
            let reply = row.message.ok_or_else(|| absent("Turn response"))?;
            let envelope = detail
                .as_ref()
                .map(|d| completed_envelope(d, task, &reply.content));
            return Ok(json!({
                "conversationId": row.conversation_id,
                "task": {
                    "taskId": task,
                    "state": row.state,
                    "endedAt": row.ended_at
                },
                "message": message(&reply),
                "request": request,
                "result": envelope
            }));
        }
        Ok(serde_json::to_value(TaskStatus {
            task: TaskView {
                task_id: task.into(),
                state: row.state,
                conversation_id: row.conversation_id,
                message_id: row.message_id,
                error: row.error,
                ended_at: row.ended_at,
            },
            request,
            wait_state: if waiting.is_some() {
                WaitState::Waiting
            } else {
                WaitState::Settled
            },
            waiting,
            ..TaskStatus::unknown(task)
        })?)
    }
    pub(crate) fn conversation(
        &self,
        id: Uuid,
        f: Option<&ConnectedFolder>,
        act: ConversationAct,
        surface: Surface,
    ) -> crate::HostResult<Value> {
        let management = self.root.join("management");
        let root = f.map_or(management.as_path(), |f| f.root.as_path());
        let scope = f.map(|f| f.id.as_str());
        let agent = scope.is_none();
        let act = match act {
            ConversationAct::Status(Selection::Current) if agent => {
                ConversationAct::Status(Selection::Chat(require_current_agent(root)?))
            }
            ConversationAct::Result {
                selection: Selection::Current,
                messages,
            } if agent => ConversationAct::Result {
                selection: Selection::Chat(require_current_agent(root)?),
                messages,
            },
            act => act,
        };
        let mut data = match act {
            ConversationAct::Copy {
                chat,
                title,
                prompt,
                caller,
                agent_parent,
            } => self.copy_conversation(
                id,
                f,
                surface,
                CopyInput {
                    chat,
                    title,
                    prompt,
                    caller,
                    agent_parent,
                },
            )?,
            ConversationAct::List => {
                if !agent {
                    return Err(crate::HostError::with_kind(
                        io::ErrorKind::InvalidInput,
                        "Use chats list for a Connected Folder.",
                    ));
                }
                json!({"conversations":if root.exists(){amplefile_core::list_chats(root)?}else{vec![]}})
            }
            ConversationAct::Steer {
                target,
                caller,
                text,
            } => {
                if let Some(caller) = caller {
                    self.engine.authorize_steer(
                        scope.ok_or_else(|| absent("Connected Folder"))?,
                        target,
                        caller,
                    )?;
                }
                self.engine.steer(id, scope, target, &text)?
            }
            ConversationAct::Send {
                attachments,
                caller_cwd,
                chat,
                use_current,
                prompt,
                harness,
                model,
                parent,
            } => self.send_conversation(
                id,
                root,
                scope,
                surface,
                SendInput {
                    attachments,
                    caller_cwd,
                    chat,
                    use_current,
                    prompt,
                    harness,
                    model,
                    parent,
                },
            )?,
            ConversationAct::Abort { chat } => self.abort_conversation(root, scope, chat)?,
            ConversationAct::Status(Selection::Task(task)) if task.parse::<Uuid>().is_err() => {
                self.saved_task(&task, scope, false)?
            }
            ConversationAct::Status(Selection::Task(task)) => {
                self.conversation_task_status(scope, task)?
            }
            ConversationAct::Status(Selection::Chat(chat)) => {
                self.conversation_chat_status(root, scope, &chat)?
            }
            ConversationAct::Result {
                selection: Selection::Task(task),
                ..
            } if task.parse::<Uuid>().is_err() => self.saved_task(&task, scope, true)?,
            ConversationAct::Result {
                selection: Selection::Task(task),
                ..
            } => self.conversation_task_result(root, scope, &task)?,
            ConversationAct::Result {
                selection: Selection::Chat(chat),
                messages: limit,
            } => self.conversation_chat_result(root, scope, &chat, limit)?,
            ConversationAct::Ask {
                task,
                question,
                options,
                respondent,
                asynchronous,
            } => self.ask_in_conversation(
                id,
                scope,
                task,
                AskInput {
                    question,
                    options,
                    respondent,
                    asynchronous,
                },
            )?,
            ConversationAct::Answer { question, answer } => {
                self.answer_in_conversation(id, scope, &question, answer)?
            }
            ConversationAct::Report {
                task,
                summary,
                outcome,
                files,
                data,
                data_file,
            } if !agent => self.report_in_conversation(
                id,
                f,
                task,
                ReportInput {
                    summary,
                    outcome,
                    files,
                    data,
                    data_file,
                },
            )?,
            ConversationAct::Handoff {
                files,
                task,
                destination,
                chat,
                message,
            } if !agent => self.handoff_conversation(
                id,
                scope,
                task,
                HandoffInput {
                    destination,
                    chat,
                    message,
                    files,
                },
            )?,
            ConversationAct::Children { task } if !agent => {
                serde_json::to_value(self.engine.direct_children(task, scope)?)?
            }
            _ => {
                return Err(crate::HostError::from(
                    crate::error::HostProblem::WorkerChatRequired,
                ));
            }
        };
        if let Some(folder) = f {
            data["connectedFolder"] = folder_ref(folder);
        }
        Ok(data)
    }
    fn copy_conversation(
        &self,
        id: Uuid,
        f: Option<&ConnectedFolder>,
        surface: Surface,
        input: CopyInput,
    ) -> crate::HostResult<Value> {
        let CopyInput {
            chat,
            title,
            prompt,
            caller,
            agent_parent,
        } = input;
        let folder = f.ok_or_else(|| absent("Connected Folder"))?;
        if prompt
            .as_ref()
            .is_some_and(|p| p.trim().is_empty() || p.len() > 1024 * 1024)
            || (caller.is_some() && prompt.is_none())
        {
            return Err(crate::HostError::from(
                crate::error::HostProblem::WorkerAssignmentMessage,
            ));
        }
        let _guard = self
            .work_fence
            .read()
            .map_err(|_| io::Error::other(crate::error::HostProblem::FolderAdmissionUnavailable))?;
        self.engine
            .authorize_copy(&folder.id, &chat, caller, agent_parent)?;
        let copied = self
            .engine
            .copy_chat(id, &folder.id, &chat, title.as_deref())?;
        let mut result: CopyReply = serde_json::from_value(copied)?;
        result.fields.remove("copiedFromConversationId");
        result.copied_from_conversation_id = chat;
        if let Some(prompt) = prompt {
            let target = result
                .conversation
                .as_ref()
                .and_then(|c| c.id.as_ref().and_then(Value::as_str))
                .ok_or_else(|| absent("Copied Chat"))?;
            let choice = self.engine.resolve_model(Some(&folder.id), Some(target))?;
            let turn = self.engine.start_worker_from(
                TurnRequest {
                    id,
                    chat_id: target.into(),
                    cwd: folder.root.clone(),
                    harness: choice.id,
                    prompt,
                    model: Some(choice.model),
                },
                &folder.id,
                surface.label(),
                caller.or(agent_parent),
            )?;
            result.fields.remove("taskId");
            result.fields.remove("request");
            result.task_id = Some(turn.request.id);
            result.request = Some(request_ref(
                &self.engine.request_detail(&id.to_string())?.record,
                Some(&folder.id),
            ));
        }
        Ok(serde_json::to_value(result)?)
    }

    fn send_conversation(
        &self,
        id: Uuid,
        root: &Path,
        scope: Option<&str>,
        surface: Surface,
        input: SendInput,
    ) -> crate::HostResult<Value> {
        let SendInput {
            attachments,
            caller_cwd,
            chat,
            use_current,
            prompt,
            harness,
            model,
            parent,
        } = input;
        let agent = scope.is_none();
        if let Some(chat) = &chat {
            amplefile_core::read_chat(root, chat)?;
        }
        let chat = if chat.is_none() && agent && use_current {
            current_agent(root)?
        } else {
            chat
        };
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
            self.engine
                .start_agent_attached(request, surface.label(), parent, &attachments)?
        } else {
            self.start(
                request,
                ChatStart {
                    expected_folder: scope,
                    surface,
                    parent,
                    attachments: &attachments,
                    addressed_connected_folder_ids: &[],
                    admission: ChatAdmission::Send,
                },
            )?
        };
        Ok(serde_json::to_value(sent(&r))?)
    }

    fn abort_conversation(
        &self,
        root: &Path,
        scope: Option<&str>,
        chat: Option<String>,
    ) -> crate::HostResult<Value> {
        let agent = scope.is_none();
        let chat = match chat {
            Some(chat) => chat,
            None if agent => require_current_agent(root)?,
            None => return Err(absent("Chat")),
        };
        let mut stopped = false;
        if let Some(r) = self.latest(scope, &chat)? {
            let status = self.task_status(&r, scope)?;
            if status.wait_state != WaitState::Settled {
                self.engine.stop(r.request.id)?;
                stopped = true;
            }
        }
        Ok(json!({"conversationId":chat,"aborted":stopped}))
    }

    fn conversation_task_status(
        &self,
        scope: Option<&str>,
        task: String,
    ) -> crate::HostResult<Value> {
        let status = match self.by_task(scope, task.parse().map_err(|_| absent("Task"))?) {
            Ok(r) => self.task_status(&r, scope)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => TaskStatus::unknown(&task),
            Err(e) => return Err(e),
        };
        Ok(serde_json::to_value(status)?)
    }

    fn conversation_chat_status(
        &self,
        root: &Path,
        scope: Option<&str>,
        chat: &str,
    ) -> crate::HostResult<Value> {
        let summary = amplefile_core::chat_summary(root, chat)?;
        let running = self
            .latest(scope, chat)?
            .is_some_and(|r| !r.status.is_terminal());
        Ok(json!({"conversation":summary,"state":if running{"running"}else{"idle"}}))
    }

    fn conversation_task_result(
        &self,
        root: &Path,
        scope: Option<&str>,
        task: &str,
    ) -> crate::HostResult<Value> {
        let mut r = self.by_task(scope, task.parse().map_err(|_| absent("Task"))?)?;
        let detail = self.engine.request_detail(task)?;
        if let Some(latest) = detail
            .record
            .turns
            .iter()
            .last()
            .and_then(|t| t.task_id.as_deref())
            .and_then(|s| s.parse().ok())
        {
            r = self.by_task(scope, latest)?;
        }
        let status = self.task_status(&r, scope)?;
        if status.wait_state != WaitState::Settled {
            return Err(HostProblem::RequestOutstanding.into());
        }
        match r.status {
            TurnStatus::Stopped => return Err(HostProblem::TurnStopped.into()),
            TurnStatus::Failed | TurnStatus::Interrupted => {
                return Err(r
                    .error
                    .as_deref()
                    .map_or_else(|| HostProblem::TurnFailed.into(), crate::HostError::failure));
            }
            TurnStatus::Running => return Err(HostProblem::TurnRunning.into()),
            TurnStatus::Succeeded => {}
        }
        let contents = amplefile_core::read_chat(root, &r.request.chat_id)?;
        let reply = contents
            .iter()
            .find(|m| m.id == r.assistant_message_id())
            .ok_or_else(|| absent("Turn response"))?;
        let envelope = completed_envelope(&detail, &r.request.id.to_string(), &reply.content);
        Ok(json!({
            "conversationId": r.request.chat_id,
            "task": {
                "taskId": r.request.id,
                "state": "succeeded",
                "endedAt": r.ended_at_ms.and_then(timestamp)
            },
            "message": message(reply),
            "request": status.request,
            "result": envelope
        }))
    }

    fn conversation_chat_result(
        &self,
        root: &Path,
        scope: Option<&str>,
        chat: &str,
        limit: usize,
    ) -> crate::HostResult<Value> {
        if !(1..=100000).contains(&limit) {
            return Err(HostProblem::ChatMessageLimit.into());
        }
        let rows: Vec<_> = amplefile_core::read_chat(root, chat)?
            .into_iter()
            .filter(|m| matches!(m.role.as_str(), "assistant" | "user"))
            .collect();
        let last = rows
            .iter()
            .rev()
            .find(|m| m.role == "assistant")
            .map(|m| &m.content);
        let running = self
            .latest(scope, chat)?
            .is_some_and(|r| !r.status.is_terminal());
        Ok(json!({
            "conversationId": chat,
            "state": if running{"running"}else{"idle"},
            "total": rows.len(),
            "lastAssistant": last,
            "messages": rows.iter().skip(rows.len().saturating_sub(limit)).map(message).collect::<Vec<_>>()
        }))
    }

    fn ask_in_conversation(
        &self,
        id: Uuid,
        scope: Option<&str>,
        task: Uuid,
        input: AskInput,
    ) -> crate::HostResult<Value> {
        let AskInput {
            question,
            options,
            respondent,
            asynchronous,
        } = input;
        let asked = self.engine.ask_record(
            id,
            scope,
            task,
            amplefile_engine::QuestionInput {
                text: question.inline()?,
                options: &options,
                respondent: &respondent,
                asynchronous,
            },
        )?;
        let detail = self.engine.request_detail(&task.to_string())?;
        let mut request = request_ref(&detail.record, scope);
        request.open_questions = self.engine.open_questions(
            detail
                .record
                .request_id
                .as_deref()
                .ok_or_else(|| absent("Request"))?,
        );
        Ok(json!({
            "taskId": task,
            "redirectedToPerson": respondent=="parent" && asked.respondent.as_deref() == Some("person"),
            "question": question_ref(&asked),
            "request": request
        }))
    }

    fn answer_in_conversation(
        &self,
        id: Uuid,
        scope: Option<&str>,
        question: &str,
        answer: ActText,
    ) -> crate::HostResult<Value> {
        let _fence = self
            .work_fence
            .read()
            .map_err(|_| io::Error::other(crate::error::HostProblem::WorkReservationUnavailable))?;
        let turn = self
            .engine
            .answer_or_queue(id, scope, question, answer.inline()?)?;
        let (asked, detail) = self.engine.answer_record(scope, question)?;
        let mut request = request_ref(&detail, scope);
        request.open_questions = self.engine.open_questions(
            detail
                .request_id
                .as_deref()
                .ok_or_else(|| absent("Request"))?,
        );
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Answer<'a> {
            question: QuestionRef<'a>,
            continuation: Option<SentTurn<'a>>,
            request: RequestRef,
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            queued: bool,
        }
        Ok(serde_json::to_value(Answer {
            question: question_ref(&asked),
            continuation: turn.as_ref().map(sent),
            request,
            queued: turn.is_none(),
        })?)
    }

    fn report_in_conversation(
        &self,
        id: Uuid,
        f: Option<&ConnectedFolder>,
        task: Uuid,
        input: ReportInput,
    ) -> crate::HostResult<Value> {
        let ReportInput {
            summary,
            outcome,
            files,
            data,
            data_file,
        } = input;
        let scope = f.map(|f| f.id.as_str());
        let task_id = task.to_string();
        let detail = self.engine.request_detail(&task_id).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                crate::HostError::from(HostProblem::TaskWithoutRequest)
            } else {
                error.into()
            }
        })?;
        let record = &detail.record;
        if record.owner().connected_folder_id.as_deref() != scope {
            return Err(HostProblem::TaskInAnotherFolder.into());
        }
        if record
            .turns
            .iter()
            .last()
            .and_then(|turn| turn.task_id.as_deref())
            != Some(task_id.as_str())
        {
            return Err(HostProblem::SupersededTask.into());
        }
        if !self.engine.accepting_parent(task) {
            return Err(HostProblem::TurnSettling.into());
        }

        #[derive(Serialize)]
        struct Report<'a> {
            summary: &'a str,
            outcome: String,
            #[serde(skip_serializing_if = "<[String]>::is_empty")]
            files: &'a [String],
            #[serde(skip_serializing_if = "Option::is_none")]
            data: Option<Value>,
        }
        let input = Report {
            summary: summary.inline()?,
            outcome,
            files: &files,
            data: data_file
                .as_ref()
                .map(cli_input::result_data)
                .transpose()?
                .or(data),
        };
        let result = self
            .engine
            .report_record(id, scope, task, serde_json::to_value(input)?)?;
        let detail = self.engine.request_detail(&task_id)?;
        let mut request = request_ref(&detail.record, scope);
        request.open_questions = open_questions(&detail);
        Ok(json!({
            "connectedFolder": f.map(folder_ref),
            "taskId": task,
            "resultId": result.result_id,
            "result": result.envelope,
            "request": request,
        }))
    }

    fn handoff_conversation(
        &self,
        id: Uuid,
        scope: Option<&str>,
        task: Uuid,
        input: HandoffInput,
    ) -> crate::HostResult<Value> {
        let HandoffInput {
            destination,
            chat,
            message,
            files,
        } = input;
        let _fence = self
            .work_fence
            .read()
            .map_err(|_| io::Error::other(crate::error::HostProblem::WorkReservationUnavailable))?;
        let (turn, copied, checkpoint) = self.engine.handoff_files(
            id,
            scope,
            task,
            &destination,
            chat.as_deref(),
            &message,
            &files,
        )?;
        let reg = Registry::load(&self.root)?;
        let target = reg.select(&destination)?;
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Handoff<'a> {
            #[serde(flatten)]
            turn: SentTurn<'a>,
            to_connected_folder: Value,
            copied: Vec<String>,
            checkpoint_id: Option<String>,
            request: RequestRef,
            #[serde(skip_serializing_if = "std::ops::Not::not")]
            follow_up: bool,
        }
        Ok(serde_json::to_value(Handoff {
            turn: sent(&turn),
            to_connected_folder: folder_ref(target),
            copied,
            checkpoint_id: checkpoint,
            request: request_ref(
                &self
                    .engine
                    .request_detail(&turn.request.id.to_string())?
                    .record,
                scope,
            ),
            follow_up: chat.is_some(),
        })?)
    }

    pub(crate) fn request_read(&self, cwd: &Path, id: Option<&str>) -> crate::HostResult<Value> {
        let reg = Registry::load(&self.root)?;
        if reg.context(cwd).is_some() || reg.context(&cwd.canonicalize()?).is_some() {
            return Err(HostProblem::RequestReadFromConnectedFolder.into());
        }
        let records = self.engine.requests(None)?;
        if let Some(id) = id {
            let record = self.engine.request_detail(id)?;
            return Ok(
                json!({"request":self.request_tree(record,&mut std::collections::HashSet::new())?}),
            );
        }
        let roots = records
            .iter()
            .filter(|r| r.root_id.as_deref() == r.request_id.as_deref())
            .map(|r| {
                let mut view = summary(r, None);
                view.request.open_questions = self
                    .engine
                    .open_questions(r.request_id.as_deref().ok_or_else(|| absent("Request"))?);
                Ok(view)
            })
            .collect::<crate::HostResult<Vec<_>>>()?;
        Ok(json!({"requests":roots,"truncated":false}))
    }
    fn request_tree(
        &self,
        detail: RequestDetail,
        seen: &mut std::collections::HashSet<String>,
    ) -> crate::HostResult<RequestTree> {
        let record = detail.record;
        let id = record
            .request_id
            .as_deref()
            .ok_or_else(|| absent("Request"))?;
        if !seen.insert(id.to_owned()) {
            return Err(HostProblem::CyclicRequest.into());
        }
        let mut summary = summary(&record, None);
        summary.request.open_questions = detail
            .questions
            .iter()
            .filter(|q| q.state.as_deref() == Some("open"))
            .count();
        let mut children = Vec::new();
        for child in record.child_request_ids.iter() {
            children.push(self.request_tree(self.engine.request_detail(child)?, seen)?);
        }
        let turns = record
            .turns
            .as_ref()
            .into_iter()
            .flatten()
            .map(|turn| RequestTurnView {
                task_id: turn.task_id.clone(),
                role: turn.role.clone(),
                state: turn.state.clone(),
                accepted_at: turn.accepted_at.clone(),
                settled_at: turn.settled_at.clone(),
                error: turn.error.clone(),
            })
            .collect();
        Ok(RequestTree {
            summary,
            parent_request_id: record.parent_request_id,
            parent_task_id: record.parent_task_id,
            content: record.content,
            usage: record.usage,
            stop_requested_at: record.stop_requested_at,
            reconciled_at: record.reconciled_at,
            turns,
            jobs: match record.jobs {
                Field::Missing => Vec::new().into(),
                jobs => jobs,
            },
            questions: detail.questions,
            result_records: detail.results,
            child_requests: children,
        })
    }
}
fn open_questions(detail: &RequestDetail) -> usize {
    detail
        .questions
        .iter()
        .filter(|q| q.state.as_deref() == Some("open"))
        .count()
}
#[cfg(test)]
mod agent_placement_tests {
    use super::*;
    use amplefile_engine::WorkPlacement;

    #[test]
    fn agent_work_trail_uses_recorded_placement_and_only_one_row_per_registration() {
        let attachments = json!([
            {"kind": "file", "target": "/tmp/report", "name": "report"},
            {"kind": "folder", "target": "/tmp/lab", "name": "lab"},
            {"kind": "url", "target": "https://example.test", "name": "Reference"}
        ]);
        let actions = json!([
            {"command": "files.add", "sources": ["/tmp/other"], "connectedFolderName": "Wrong"},
            {"command": "files.add", "sources": ["/tmp/report"], "connectedFolderName": "Reports"},
            {"command": "connected-folders.register", "connectedFolderRoot": "/tmp/lab", "connectedFolderName": "Lab"},
            {"command": "connected-folders.create", "connectedFolderName": "Archive"},
            {"command": "connected-folders.register", "connectedFolderRoot": "/tmp/ref", "connectedFolderName": "Other"},
            {"command": "chat.send", "connectedFolderName": "Reports"}
        ]);
        assert_eq!(
            placement_rows(
                &serde_json::from_value::<amplefile_engine::RequestRecord>(json!({
                    "attachments": attachments, "actions": actions
                }))
                .unwrap()
            ),
            [
                WorkPlacement::Copied {
                    name: "report".into(),
                    destination: "Reports".into()
                },
                WorkPlacement::Connected {
                    name: Some("lab".into()),
                    destination: "Lab".into()
                },
                WorkPlacement::Unrecorded("Reference".into()),
                WorkPlacement::Created("Archive".into()),
                WorkPlacement::Connected {
                    name: None,
                    destination: "Other".into()
                },
            ]
        );
    }
}
