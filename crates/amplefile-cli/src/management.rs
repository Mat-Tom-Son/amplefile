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
#[derive(Subcommand)]
pub enum Automations {
    List(ReceiptId),
    Models(ReceiptId),
    Show(AutomationId),
    Enable {
        #[arg(long)]
        proposal: PathBuf,
        #[command(flatten)]
        receipt: ReceiptId,
    },
    Disable(AutomationId),
    Run(AutomationId),
    Stop(AutomationId),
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
        entry: String,
        #[command(flatten)]
        receipt: ReceiptId,
    },
}
fn perform(root: &Path, receipt: ReceiptId, act: ManagementAct) -> io::Result<Output> {
    let id = receipt.get();
    let name = act.name();
    Ok(Output::act(
        name,
        id,
        client(root)?.management(id, act, Surface::Cli)?,
    ))
}
pub fn recently_deleted(root: &Path, action: RecentlyDeleted) -> io::Result<Output> {
    let (id, act) = match action {
        RecentlyDeleted::List(id) => (id, ManagementAct::ListRecentlyDeleted),
        RecentlyDeleted::Restore { entry, receipt } => {
            (receipt, ManagementAct::RestoreRecentlyDeleted { id: entry })
        }
    };
    perform(root, id, act)
}
pub fn automations(root: &Path, action: Automations) -> io::Result<Output> {
    let (id, act) = match action {
        Automations::List(id) => (id, ManagementAct::ListAutomations),
        Automations::Models(id) => (id, ManagementAct::AutomationModels),
        Automations::Show(a) => (
            a.receipt,
            ManagementAct::ShowAutomation { id: a.automation },
        ),
        Automations::Enable { proposal, receipt } => (
            receipt,
            ManagementAct::EnableAutomation {
                proposal: std::path::absolute(proposal)?,
            },
        ),
        Automations::Disable(a) => (
            a.receipt,
            ManagementAct::DisableAutomation { id: a.automation },
        ),
        Automations::Run(a) => (a.receipt, ManagementAct::RunAutomation { id: a.automation }),
        Automations::Stop(a) => (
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
                let value = host.management(
                    Uuid::new_v4(),
                    ManagementAct::AutomationStatus {
                        id: automation.clone(),
                        run: Some(run.clone()),
                    },
                    Surface::Cli,
                )?;
                if value["running"] == false {
                    return Ok(Output::read("automations.wait", value));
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
    perform(root, id, act)
}
