use super::{Output, ReceiptId, client};
use amplefile_host::{ManagementAct, Surface};
use clap::{Args, Subcommand};
use std::{
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
#[derive(Args)]
pub struct AutomationId {
    #[arg(long)]
    automation: String,
    #[command(flatten)]
    receipt: ReceiptId,
}
#[derive(Args)]
pub struct AttributedAutomation {
    #[command(flatten)]
    target: AutomationId,
    #[arg(long)]
    parent_task: Option<String>,
}
#[derive(Subcommand)]
pub enum Automations {
    List(ReceiptId),
    Models(ReceiptId),
    Show(AutomationId),
    Enable {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long)]
        proposal: PathBuf,
        #[command(flatten)]
        receipt: ReceiptId,
    },
    Disable(AttributedAutomation),
    Delete(AttributedAutomation),
    Restore {
        #[arg(long)]
        receipt: Uuid,
        #[command(flatten)]
        request: ReceiptId,
    },
    Run(AttributedAutomation),
    Stop(AttributedAutomation),
    Status {
        #[command(flatten)]
        target: AutomationId,
        #[arg(long)]
        run: Option<String>,
    },
    Wait {
        #[arg(long)]
        automation: String,
        #[arg(long)]
        run: String,
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
    Receipts {
        #[arg(long)]
        automation: Option<String>,
        #[command(flatten)]
        receipt: ReceiptId,
    },
}
#[derive(Subcommand)]
pub enum RecentlyDeleted {
    List(ReceiptId),
    Restore {
        #[arg(long)]
        parent_task: Option<String>,
        #[arg(long)]
        entry: String,
        #[command(flatten)]
        receipt: ReceiptId,
    },
}
pub(super) fn perform(root: &Path, receipt: ReceiptId, act: ManagementAct) -> io::Result<Output> {
    perform_for(root, receipt, act, None)
}
fn perform_for(root: &Path, receipt: ReceiptId, act: ManagementAct, parent: Option<String>) -> io::Result<Output> {
    let id = receipt.get();
    let name = act.name();
    Ok(Output::act(
        name,
        id,
        client(root)?.with_parent(parent).management(id, act, Surface::Cli)?,
    ))
}
pub fn recently_deleted(root: &Path, action: RecentlyDeleted) -> io::Result<Output> {
    let parent = match &action { RecentlyDeleted::Restore { parent_task, .. } => parent_task.clone(), _ => None };
    let (id, act) = match action {
        RecentlyDeleted::List(id) => (id, ManagementAct::ListRecentlyDeleted),
        RecentlyDeleted::Restore { entry, receipt, .. } => {
            (receipt, ManagementAct::RestoreRecentlyDeleted { id: entry })
        }
    };
    perform_for(root, id, act, parent)
}
pub fn automations(root: &Path, action: Automations) -> io::Result<Output> {
    let parent = match &action {
        Automations::Enable { parent_task, .. } => parent_task.clone(),
        Automations::Run(a) | Automations::Stop(a) | Automations::Disable(a) | Automations::Delete(a) => a.parent_task.clone(),
        _ => None,
    };
    let (id, act) = match action {
        Automations::List(id) => (id, ManagementAct::ListAutomations),
        Automations::Models(id) => (id, ManagementAct::AutomationModels),
        Automations::Show(a) => (
            a.receipt,
            ManagementAct::ShowAutomation { id: a.automation },
        ),
        Automations::Enable { proposal, receipt, .. } => (
            receipt,
            ManagementAct::EnableAutomation {
                proposal: std::path::absolute(proposal)?,
            },
        ),
        Automations::Delete(AttributedAutomation { target: a, .. }) => (
            a.receipt,
            ManagementAct::DeleteAutomation { id: a.automation },
        ),
        Automations::Restore { receipt, request } => (
            request,
            ManagementAct::RestoreAutomation {
                deleted_by: receipt,
            },
        ),
        Automations::Disable(AttributedAutomation { target: a, .. }) => (
            a.receipt,
            ManagementAct::DisableAutomation { id: a.automation },
        ),
        Automations::Run(AttributedAutomation { target: a, .. }) => (a.receipt, ManagementAct::RunAutomation { id: a.automation }),
        Automations::Stop(AttributedAutomation { target: a, .. }) => (
            a.receipt,
            ManagementAct::StopAutomation { id: a.automation },
        ),
        Automations::Status { target, run } => (
            target.receipt,
            ManagementAct::AutomationStatus {
                id: target.automation,
                run,
            },
        ),
        Automations::Receipts {
            automation,
            receipt,
        } => (
            receipt,
            ManagementAct::AutomationReceipts { id: automation },
        ),
        Automations::Wait {
            automation,
            run,
            timeout,
        } => {
            let host = client(root)?;
            let start = Instant::now();
            let timeout = Duration::from_secs(timeout);
            loop {
                let receipt = Uuid::new_v4();
                let value = host.management(
                    receipt,
                    ManagementAct::AutomationStatus {
                        id: automation.clone(),
                        run: Some(run.clone()),
                    },
                    Surface::Cli,
                )?;
                if value["run"]["state"] == "settled" {
                    let success = value["run"]["outcome"] == "success";
                    let mut output = Output::act("automations.status", receipt, value);
                    if !success {
                        output.exit_code = std::process::ExitCode::FAILURE;
                    }
                    return Ok(output);
                }
                if start.elapsed() >= timeout {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Timed out waiting for the Automation.",
                    ));
                }
                thread::sleep(
                    Duration::from_millis(250).min(timeout.saturating_sub(start.elapsed())),
                );
            }
        }
    };
    perform_for(root, id, act, parent)
}
