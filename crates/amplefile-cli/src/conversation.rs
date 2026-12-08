use super::{Output, ReceiptId, client, invalid};
use amplefile_engine::Harness;
use amplefile_host::{ActText, ConversationAct, Selection, Surface};
use clap::{Args, Subcommand};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};
use uuid::Uuid;
#[derive(Args)]
pub struct Scope {
    #[arg(long)]
    connected_folder: Option<String>,
    #[command(flatten)]
    receipt: ReceiptId,
}
#[derive(Args)]
pub struct Target {
    #[arg(long)]
    parent_task: Option<String>,
    #[arg(long, conflicts_with = "task")]
    conversation: Option<String>,
    #[arg(long)]
    task: Option<String>,
}
impl Target {
    fn select(self, agent: bool) -> io::Result<Selection> {
        match (self.task, self.conversation) {
            (Some(id), _) => Ok(Selection::Task(id)),
            (None, Some(id)) => Ok(Selection::Chat(id)),
            (None, None) if agent => Ok(Selection::Current),
            (None, None) => Err(invalid("Provide --conversation <id> or --task <id>.")),
        }
    }
}
#[derive(Args)]
pub struct Prompt {
    #[arg(
        long,
        required_unless_present = "message_file",
        conflicts_with = "message_file"
    )]
    message: Option<String>,
    #[arg(long)]
    message_file: Option<PathBuf>,
}
impl Prompt {
    fn read(self) -> io::Result<String> {
        match self.message {
            Some(text) => Ok(text),
            None => read_message_file(self.message_file.expect("clap requires a message")),
        }
    }
}
fn read_message_file(path: PathBuf) -> io::Result<String> {
    const MAX: usize = 16 * 1024 * 1024;
    let from_file = |error: io::Error| io::Error::other(error.to_string());
    if !std::fs::metadata(&path).map_err(from_file)?.is_file() {
        return Err(invalid("--message-file must name a regular file."));
    }
    let mut content = Vec::new();
    std::fs::File::open(path)
        .map_err(from_file)?
        .take(MAX as u64 + 1)
        .read_to_end(&mut content)
        .map_err(from_file)?;
    if content.len() > MAX {
        return Err(invalid("--message-file exceeds 16777216 bytes."));
    }
    String::from_utf8(content).map_err(|_| invalid("--message-file must be UTF-8."))
}

#[derive(Subcommand)]
pub enum Chat {
    Copy {
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        conversation: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, conflicts_with = "message_file")]
        message: Option<String>,
        #[arg(long)]
        message_file: Option<PathBuf>,
        #[arg(long)]
        task: Option<Uuid>,
        #[arg(long)]
        parent_task: Option<String>,
    },
    Create(Scope),
    Compact {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        conversation: String,
    },
    Rename {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        conversation: String,
        #[arg(long)]
        title: String,
    },
    Snooze {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        conversation: String,
        #[arg(long)]
        until: String,
    },
    Archive {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        conversation: String,
    },
    Resume {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        conversation: String,
    },
    List(Scope),
    Steer {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        target_task: Uuid,
        #[arg(long)]
        task: Option<Uuid>,
        #[command(flatten)]
        prompt: Prompt,
    },
    Send {
        #[arg(skip)]
        attachments: Vec<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long, required_unless_present = "new", conflicts_with = "new")]
        conversation: Option<String>,
        #[arg(long)]
        new: bool,
        #[command(flatten)]
        prompt: Prompt,
        #[arg(long)]
        harness: Option<Harness>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        parent_task: Option<String>,
    },
    Status {
        #[command(flatten)]
        scope: Scope,
        #[command(flatten)]
        target: Target,
    },
    Result {
        #[command(flatten)]
        scope: Scope,
        #[command(flatten)]
        target: Target,
        #[arg(long, conflicts_with = "task")]
        messages: Option<usize>,
    },
    Wait {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long)]
        connected_folder: Option<String>,
        #[arg(long)]
        task: String,
        #[arg(long, default_value_t = super::wait::DEFAULT_SECONDS, value_parser = super::wait::seconds)]
        timeout: u64,
    },
    Abort {
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        conversation: Option<String>,
    },
    Ask {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long)]
        asynchronous: bool,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        task: Uuid,
        #[arg(
            long,
            required_unless_present = "question_file",
            conflicts_with = "question_file"
        )]
        question: Option<String>,
        #[arg(long)]
        question_file: Option<PathBuf>,
        #[arg(long = "option")]
        options: Vec<String>,
        #[arg(long, default_value = "person")]
        to: String,
    },
    Answer {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        question: String,
        #[arg(
            long,
            required_unless_present = "answer_file",
            conflicts_with = "answer_file"
        )]
        answer: Option<String>,
        #[arg(long)]
        answer_file: Option<PathBuf>,
    },
    Report {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        task: Uuid,
        #[arg(
            long,
            required_unless_present = "summary_file",
            conflicts_with = "summary_file"
        )]
        summary: Option<String>,
        #[arg(long)]
        summary_file: Option<PathBuf>,
        #[arg(long, default_value = "succeeded")]
        outcome: String,
        #[arg(long)]
        data: Option<String>,
        #[arg(long = "file")]
        files: Vec<String>,
    },
    Handoff {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long = "file")]
        files: Vec<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        task: Uuid,
        #[arg(long)]
        to_connected_folder: String,
        #[arg(long)]
        to_conversation: Option<String>,
        #[command(flatten)]
        prompt: Prompt,
    },
    Children {
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        task: Uuid,
    },
}
#[derive(Subcommand)]
pub enum Agent {
    Overview(ReceiptId),
    Stop {
        #[arg(long)]
        task: String,
        #[command(flatten)]
        receipt: ReceiptId,
    },
    List(ReceiptId),
    Send {
        #[arg(long = "attach")]
        attachments: Vec<String>,
        #[command(flatten)]
        receipt: ReceiptId,
        #[arg(long, conflicts_with = "new")]
        conversation: Option<String>,
        #[arg(long)]
        new: bool,
        #[command(flatten)]
        prompt: Prompt,
        #[arg(long)]
        harness: Option<Harness>,
        #[arg(long)]
        model: Option<String>,
    },
    Status {
        #[command(flatten)]
        receipt: ReceiptId,
        #[command(flatten)]
        target: Target,
    },
    Result {
        #[command(flatten)]
        receipt: ReceiptId,
        #[command(flatten)]
        target: Target,
        #[arg(long, conflicts_with = "task")]
        messages: Option<usize>,
    },
    Wait {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long)]
        task: String,
        #[arg(long, default_value_t = super::wait::DEFAULT_SECONDS, value_parser = super::wait::seconds)]
        timeout: u64,
    },
    Abort {
        #[command(flatten)]
        receipt: ReceiptId,
        #[arg(long)]
        conversation: Option<String>,
    },
    Ask {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long)]
        asynchronous: bool,
        #[command(flatten)]
        receipt: ReceiptId,
        #[arg(long)]
        task: Uuid,
        #[arg(
            long,
            required_unless_present = "question_file",
            conflicts_with = "question_file"
        )]
        question: Option<String>,
        #[arg(long)]
        question_file: Option<PathBuf>,
        #[arg(long = "option")]
        options: Vec<String>,
    },
    Answer {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        receipt: ReceiptId,
        #[arg(long)]
        question: String,
        #[arg(
            long,
            required_unless_present = "answer_file",
            conflicts_with = "answer_file"
        )]
        answer: Option<String>,
        #[arg(long)]
        answer_file: Option<PathBuf>,
    },
}
pub fn agent(root: &Path, agent: Agent) -> io::Result<Output> {
    let scope = |receipt| Scope {
        connected_folder: None,
        receipt,
    };
    let chat = match agent {
        Agent::Overview(receipt) => {
            return super::management::perform(
                root,
                receipt,
                amplefile_host::ManagementAct::AgentOverview,
            );
        }
        Agent::Stop { task, receipt } => {
            return super::management::perform(
                root,
                receipt,
                amplefile_host::ManagementAct::StopAgent { task },
            );
        }
        Agent::List(receipt) => Chat::List(scope(receipt)),
        Agent::Send {
            attachments,
            receipt,
            conversation,
            new,
            prompt,
            harness,
            model,
        } => Chat::Send {
            attachments,
            scope: scope(receipt),
            conversation,
            new,
            prompt,
            harness,
            model,
            parent_task: None,
        },
        Agent::Status { receipt, target } => Chat::Status {
            scope: scope(receipt),
            target,
        },
        Agent::Result {
            receipt,
            target,
            messages,
        } => Chat::Result {
            scope: scope(receipt),
            target,
            messages,
        },
        Agent::Wait {
            task,
            timeout,
            parent_task,
        } => Chat::Wait {
            parent_task,
            connected_folder: None,
            task,
            timeout,
        },
        Agent::Abort {
            receipt,
            conversation,
        } => Chat::Abort {
            scope: scope(receipt),
            conversation,
        },
        Agent::Ask {
            parent_task,
            asynchronous,
            receipt,
            task,
            question,
            question_file,
            options,
        } => Chat::Ask {
            parent_task,
            asynchronous,
            scope: scope(receipt),
            task,
            question,
            question_file,
            options,
            to: "person".into(),
        },
        Agent::Answer {
            parent_task,
            receipt,
            question,
            answer,
            answer_file,
        } => Chat::Answer {
            parent_task,
            scope: scope(receipt),
            question,
            answer,
            answer_file,
        },
    };
    execute(root, chat, true)
}
fn act_text(text: Option<String>, file: Option<PathBuf>) -> io::Result<ActText> {
    match (text, file) {
        (Some(text), None) => Ok(ActText::Inline(text)),
        (None, Some(path)) => Ok(ActText::File {
            cwd: std::env::current_dir()?,
            path,
        }),
        _ => Err(invalid("Provide exactly one text source.")),
    }
}

fn check_scope(agent: bool, id: Option<&str>) -> io::Result<()> {
    if agent && id.is_some() {
        return Err(invalid("AmpleFile Agent commands have their own scope."));
    }
    if !agent && id.is_none() {
        return Err(invalid("Provide --connected-folder <id-or-name>."));
    }
    Ok(())
}
pub fn execute(root: &Path, chat: Chat, agent: bool) -> io::Result<Output> {
    let parent = match &chat {
        Chat::Compact { parent_task, .. }
        | Chat::Rename { parent_task, .. }
        | Chat::Snooze { parent_task, .. }
        | Chat::Archive { parent_task, .. }
        | Chat::Resume { parent_task, .. }
        | Chat::Steer { parent_task, .. }
        | Chat::Ask { parent_task, .. }
        | Chat::Answer { parent_task, .. }
        | Chat::Report { parent_task, .. }
        | Chat::Handoff { parent_task, .. }
        | Chat::Send { parent_task, .. }
        | Chat::Copy { parent_task, .. } => parent_task.clone(),
        _ => None,
    };
    let edit = |scope: Scope, edit: amplefile_host::ChatEdit| {
        if agent {
            return Err(invalid(
                "This command belongs to a Connected Folder's Worker Chat.",
            ));
        }
        let scope = super::Scoped {
            parent_task: parent.clone(),
            connected_folder: scope
                .connected_folder
                .ok_or_else(|| invalid("Provide --connected-folder."))?,
            receipt: scope.receipt,
        };
        super::perform(root, scope, amplefile_host::FolderAct::ChatEdit(edit))
    };
    let reader = match &chat {
        Chat::Result { target, .. } | Chat::Status { target, .. } => target.parent_task.clone(),
        _ => None,
    };
    let (scope, act) = match chat {
        Chat::Copy {
            scope,
            conversation,
            title,
            message,
            message_file,
            task,
            parent_task: _,
        } => {
            let prompt = match message_file {
                Some(file) => Some(read_message_file(file)?),
                None => message,
            };
            (
                scope,
                ConversationAct::Copy {
                    chat: conversation,
                    title,
                    prompt,
                    caller: task,
                    agent_parent: None,
                },
            )
        }
        Chat::Compact {
            parent_task: _,
            scope,
            conversation,
        } => {
            check_scope(agent, scope.connected_folder.as_deref())?;
            if agent {
                return Err(invalid("Choose a Worker Chat to compact."));
            }
            let id = scope.receipt.get();
            let op = amplefile_engine::EngineOperation::Compact {
                conversation,
                instructions: None,
            };
            let data = client(root)?.with_parent(parent).engine_operation(
                id,
                scope.connected_folder.as_deref().map(str::trim),
                op,
            )?;
            return Ok(Output::act("chat.compact", id, data));
        }
        Chat::Create(scope) => return edit(scope, amplefile_host::ChatEdit::Create),
        Chat::Rename {
            parent_task: _,
            scope,
            conversation,
            title,
        } => {
            return edit(
                scope,
                amplefile_host::ChatEdit::Rename {
                    chat: conversation,
                    title,
                },
            );
        }
        Chat::Snooze {
            parent_task: _,
            scope,
            conversation,
            until,
        } => {
            return edit(
                scope,
                amplefile_host::ChatEdit::Snooze {
                    chat: conversation,
                    until,
                },
            );
        }
        Chat::Archive {
            parent_task: _,
            scope,
            conversation,
        } => return edit(scope, amplefile_host::ChatEdit::Archive(conversation)),
        Chat::Resume {
            parent_task: _,
            scope,
            conversation,
        } => return edit(scope, amplefile_host::ChatEdit::Resume(conversation)),
        Chat::List(scope) => (scope, ConversationAct::List),
        Chat::Wait {
            parent_task,
            connected_folder,
            task,
            timeout,
        } => {
            return wait(
                root,
                agent,
                connected_folder.as_deref().map(str::trim),
                task,
                timeout,
                parent_task.as_deref(),
            );
        }
        Chat::Steer {
            parent_task: _,
            scope,
            target_task,
            task,
            prompt,
        } => (
            scope,
            ConversationAct::Steer {
                target: target_task,
                caller: task,
                text: prompt.read()?,
            },
        ),
        Chat::Send {
            attachments,
            scope,
            conversation,
            prompt,
            harness,
            model,
            parent_task: _,
            new,
        } => (
            scope,
            ConversationAct::Send {
                use_current: agent && !new,
                attachments,
                caller_cwd: Some(std::env::current_dir()?),
                chat: conversation,
                prompt: prompt.read()?,
                harness,
                model,
                parent: None,
            },
        ),
        Chat::Status { scope, target } => (scope, ConversationAct::Status(target.select(agent)?)),
        Chat::Result {
            scope,
            target,
            messages,
        } => (
            scope,
            ConversationAct::Result {
                selection: target.select(agent)?,
                messages: messages.unwrap_or(10),
            },
        ),
        Chat::Abort {
            scope,
            conversation,
        } => {
            if !agent && conversation.is_none() {
                return Err(invalid("Provide --conversation <id>."));
            }
            (scope, ConversationAct::Abort { chat: conversation })
        }
        Chat::Ask {
            parent_task: _,
            asynchronous,
            scope,
            task,
            question,
            question_file,
            options,
            to,
        } => (
            scope,
            ConversationAct::Ask {
                asynchronous,
                task,
                question: act_text(question, question_file)?,
                options,
                respondent: to,
            },
        ),
        Chat::Answer {
            parent_task: _,
            scope,
            question,
            answer,
            answer_file,
        } => (
            scope,
            ConversationAct::Answer {
                question,
                answer: act_text(answer, answer_file)?,
            },
        ),
        Chat::Report {
            parent_task: _,
            scope,
            task,
            summary,
            summary_file,
            outcome,
            data,
            files,
        } => {
            let (data, data_file) = match data.as_deref().map(str::trim) {
                None => (None, None),
                Some(raw) if raw.starts_with('@') => {
                    let path = raw[1..].trim();
                    if path.is_empty() {
                        return Err(invalid("Provide --data <json> or --data @<path>."));
                    }
                    (None, Some(std::path::absolute(path)?))
                }
                Some(raw) => (
                    Some(
                        serde_json::from_str(raw)
                            .map_err(|_| invalid("--data must contain valid JSON."))?,
                    ),
                    None,
                ),
            };
            (
                scope,
                ConversationAct::Report {
                    task,
                    summary: act_text(summary, summary_file)?,
                    outcome,
                    files,
                    data,
                    data_file,
                },
            )
        }
        Chat::Handoff {
            parent_task: _,
            files,
            scope,
            task,
            to_connected_folder,
            to_conversation,
            prompt,
        } => (
            scope,
            ConversationAct::Handoff {
                files,
                task,
                destination: to_connected_folder,
                chat: to_conversation,
                message: prompt.read()?,
            },
        ),
        Chat::Children { scope, task } => (scope, ConversationAct::Children { task }),
    };
    check_scope(agent, scope.connected_folder.as_deref())?;
    let id = scope.receipt.get();
    let name = act.name(agent);
    let result = client(root)?.with_parent(parent).conversation_for(
        id,
        scope.connected_folder.as_deref().map(str::trim),
        act,
        Surface::Cli,
        reader.as_deref(),
    )?;
    Ok(Output::act(name, id, result))
}
fn wait(
    root: &Path,
    agent: bool,
    folder: Option<&str>,
    task: String,
    timeout: u64,
    reader: Option<&str>,
) -> io::Result<Output> {
    check_scope(agent, folder)?;
    let host = client(root)?;
    let wait = super::wait::Wait::new(if agent { "agent" } else { "chat" }, timeout);
    let status_name = if agent { "agent.status" } else { "chat.status" };
    let result_name = if agent { "agent.result" } else { "chat.result" };
    loop {
        let status_id = Uuid::new_v4();
        let status = host.conversation_for(
            status_id,
            folder,
            ConversationAct::Status(Selection::Task(task.clone())),
            Surface::Cli,
            reader,
        )?;
        match status["waitState"].as_str() {
            Some("waiting") => return Ok(Output::act(status_name, status_id, status)),
            Some("settled") => {
                let result_id = Uuid::new_v4();
                let result = host.conversation_for(
                    result_id,
                    folder,
                    ConversationAct::Result {
                        selection: Selection::Task(task.clone()),
                        messages: 1,
                    },
                    Surface::Cli,
                    reader,
                )?;
                return Ok(Output::act(result_name, result_id, result));
            }
            Some("running") => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Unrecognized task status.",
                ));
            }
        }
        wait.pause()?;
    }
}
