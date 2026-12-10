//! The installed CLI and the harness tool server use these same task-scoped verbs.
use crate::error::CliResult;
use super::{Output, ReceiptId, client, invalid};
use amplefile_engine::{EngineOperation as Op, WorktreeAction};
use clap::{Args, Subcommand, ValueEnum};
use std::{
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
pub struct JobId {
    #[command(flatten)]
    scope: Scope,
    #[arg(long)]
    job: String,
}
#[derive(Subcommand)]
pub enum Jobs {
    Start {
        #[arg(long)]
        parent_task: Option<String>,
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        task: Uuid,
        #[arg(
            long,
            required_unless_present = "command_file",
            conflicts_with = "command_file"
        )]
        command: Option<String>,
        #[arg(long)]
        command_file: Option<PathBuf>,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        cwd: Option<PathBuf>,
        #[arg(long)]
        timeout: Option<u64>,
        #[arg(long)]
        interactive: bool,
        #[arg(long)]
        service: bool,
    },
    List {
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        conversation: Option<String>,
        #[arg(long)]
        running: bool,
    },
    Show(JobId),
    Output {
        #[command(flatten)]
        job: JobId,
        #[arg(long, allow_negative_numbers = true, value_parser = super::arguments::job_offset)]
        offset: Option<u64>,
        #[arg(long, allow_negative_numbers = true, value_parser = super::arguments::job_limit)]
        limit: Option<u64>,
        #[arg(long, allow_negative_numbers = true, value_parser = super::arguments::job_wait)]
        wait: Option<f64>,
        #[arg(long)]
        until: Option<String>,
        #[arg(long)]
        task: Option<Uuid>,
    },
    Stop {
        #[command(flatten)]
        job: JobId,
        #[arg(long)]
        parent_task: Option<String>,
    },
    Input {
        #[command(flatten)]
        job: JobId,
        #[arg(long)]
        task: Uuid,
        #[arg(long)]
        text: String,
        #[arg(long)]
        eof: bool,
    },
}
#[derive(ValueEnum, Clone)]
pub enum CopyAction {
    List,
    Create,
    Archive,
    Restore,
}
#[derive(Subcommand)]
pub enum Worktrees {
    Manage {
        #[command(flatten)]
        scope: Scope,
        #[arg(long)]
        task: Uuid,
        #[arg(long)]
        action: CopyAction,
        #[arg(long)]
        id: Option<String>,
        #[arg(long = "ref")]
        revision: Option<String>,
    },
}
#[derive(Args)]
pub struct Checklist {
    #[command(flatten)]
    scope: Scope,
    #[arg(long)]
    task: Uuid,
    #[arg(long)]
    items: String,
}
fn run(root: &Path, scope: Scope, op: Op) -> CliResult<Output> {
    run_for(root, scope, op, None)
}
fn run_for(root: &Path, scope: Scope, op: Op, parent: Option<String>) -> CliResult<Output> {
    let id = scope.receipt.get();
    let name = op.name();
    let data = client(root)?.with_parent(parent).engine_operation(
        id,
        scope.connected_folder.as_deref(),
        op,
    )?;
    Ok(Output::act(name, id, data))
}
pub fn checklist(root: &Path, value: Checklist) -> CliResult<Output> {
    run(
        root,
        value.scope,
        Op::Checklist {
            task: value.task,
            items: serde_json::from_str(&value.items)?,
        },
    )
}
pub fn jobs(root: &Path, action: Jobs) -> CliResult<Output> {
    let parent = match &action {
        Jobs::Start { parent_task, .. } | Jobs::Stop { parent_task, .. } => parent_task.clone(),
        _ => None,
    };
    let (scope, op) = match action {
        Jobs::Start {
            parent_task: _,
            scope,
            task,
            command,
            command_file,
            name,
            cwd,
            timeout,
            interactive,
            service,
        } => {
            let command = match command {
                Some(c) => c,
                None => amplefile_host::CliFile::Command
                    .read(&command_file.ok_or_else(|| invalid("Provide the job command."))?)?,
            };
            (
                scope,
                Op::JobStart {
                    task,
                    command,
                    name,
                    cwd,
                    timeout,
                    interactive,
                    service,
                },
            )
        }
        Jobs::List {
            scope,
            conversation,
            running,
        } => (
            scope,
            Op::Jobs {
                conversation,
                running,
            },
        ),
        Jobs::Show(id) => (id.scope, Op::JobShow { job: id.job }),
        Jobs::Output {
            job,
            offset,
            limit,
            wait,
            until,
            task,
        } => (
            job.scope,
            Op::JobOutput {
                job: job.job,
                offset,
                limit,
                wait,
                until,
                task,
            },
        ),
        Jobs::Stop {
            job: id,
            parent_task: _,
        } => (
            id.scope,
            Op::JobStop {
                job: id.job,
                parent: None,
            },
        ),
        Jobs::Input {
            job,
            task,
            text,
            eof,
        } => (
            job.scope,
            Op::JobInput {
                task,
                job: job.job,
                text,
                eof,
            },
        ),
    };
    run_for(root, scope, op, parent)
}
pub fn worktrees(root: &Path, group: Worktrees) -> CliResult<Output> {
    let Worktrees::Manage {
        scope,
        task,
        action,
        id,
        revision,
    } = group;
    let action = match action {
        CopyAction::Create => WorktreeAction::Create,
        CopyAction::List => WorktreeAction::List,
        CopyAction::Archive => WorktreeAction::Archive,
        CopyAction::Restore => WorktreeAction::Restore,
    };
    if id.is_some() != matches!(action, WorktreeAction::Archive | WorktreeAction::Restore)
        || (revision.is_some() && action != WorktreeAction::Create)
    {
        return Err(invalid(
            "Use --id for archive or restore and --ref for create.",
        ));
    }
    run(
        root,
        scope,
        Op::Worktree {
            task,
            action,
            id,
            revision,
        },
    )
}
