use crate::{Server, Surface};
use amplefile_engine::Automations;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Condvar, Mutex, atomic::Ordering},
    time::Duration,
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub enum ManagementAct {
    CommandLineStatus,
    InstallCommandLine {
        targets: Vec<String>,
    },
    FolderAutomationSuggestions {
        folder: String,
    },
    SetTemplateEnabled {
        folder: String,
        template: String,
        enabled: bool,
    },
    SetAutomationEnabled {
        id: String,
        enabled: bool,
    },
    CreateFolder {
        name: String,
    },
    SearchEverywhere {
        query: String,
        scope: String,
        limit: Option<usize>,
    },
    ListAutomations,
    AutomationModels,
    ShowAutomation {
        id: String,
    },
    EnableAutomation {
        proposal: PathBuf,
    },
    DisableAutomation {
        id: String,
    },
    RunAutomation {
        id: String,
    },
    StopAutomation {
        id: String,
    },
    AutomationStatus {
        id: String,
        run: Option<String>,
    },
    AutomationReceipts {
        id: Option<String>,
    },
    ListRecentlyDeleted,
    RestoreRecentlyDeleted {
        id: String,
    },
}
impl ManagementAct {
    pub(crate) fn window_only(&self) -> bool {
        matches!(
            self,
            Self::InstallCommandLine { .. }
                | Self::CommandLineStatus
                | Self::FolderAutomationSuggestions { .. }
                | Self::SetTemplateEnabled { .. }
                | Self::SetAutomationEnabled { .. }
        )
    }
    pub fn name(&self) -> &'static str {
        match self {
            Self::CommandLineStatus => "command-line.status",
            Self::InstallCommandLine { .. } => "command-line.install",
            Self::FolderAutomationSuggestions { .. } => "automations.templates",
            Self::SetTemplateEnabled { enabled, .. }
            | Self::SetAutomationEnabled { enabled, .. } => {
                if *enabled {
                    "automations.enable"
                } else {
                    "automations.disable"
                }
            }
            Self::CreateFolder { .. } => "connected-folders.create",
            Self::SearchEverywhere { .. } => "search",
            Self::ListAutomations => "automations.list",
            Self::AutomationModels => "automations.models",
            Self::ShowAutomation { .. } => "automations.show",
            Self::EnableAutomation { .. } => "automations.enable",
            Self::DisableAutomation { .. } => "automations.disable",
            Self::RunAutomation { .. } => "automations.run",
            Self::StopAutomation { .. } => "automations.stop",
            Self::AutomationStatus { .. } => "automations.status",
            Self::AutomationReceipts { .. } => "automations.receipts",
            Self::ListRecentlyDeleted => "recently-deleted.list",
            Self::RestoreRecentlyDeleted { .. } => "recently-deleted.restore",
        }
    }
}
#[derive(Default)]
pub(crate) struct Scheduler {
    generation: Mutex<u64>,
    wake: Condvar,
}
impl Scheduler {
    pub fn wake(&self) {
        let mut g = self.generation.lock().unwrap_or_else(|p| p.into_inner());
        *g = g.wrapping_add(1);
        self.wake.notify_all();
    }
    pub fn run(&self, host: &Server) {
        let mut g = self.generation.lock().unwrap_or_else(|p| p.into_inner());
        while !host.quitting.load(Ordering::Acquire) {
            let epoch = *g;
            if host.automations.has_active_triggers() {
                let (guard, _) = self
                    .wake
                    .wait_timeout_while(g, Duration::from_secs(2), |g| *g == epoch)
                    .unwrap_or_else(|p| p.into_inner());
                drop(guard);
                if !host.quitting.load(Ordering::Acquire)
                    && let Err(e) = host.automations.tick()
                {
                    eprintln!("AmpleFile Automation scheduler: {e}");
                }
                g = self.generation.lock().unwrap_or_else(|p| p.into_inner());
            } else {
                g = self
                    .wake
                    .wait_while(g, |g| *g == epoch && !host.quitting.load(Ordering::Acquire))
                    .unwrap_or_else(|p| p.into_inner());
            }
        }
    }
}
impl Server {
    pub(crate) fn management(
        &self,
        receipt: Uuid,
        surface: Surface,
        act: ManagementAct,
    ) -> io::Result<Value> {
        let s = surface.label();
        let service = &self.automations;
        match act {
            ManagementAct::CommandLineStatus => crate::command_line::status(),
            ManagementAct::InstallCommandLine { targets } => crate::command_line::install(&targets),
            ManagementAct::FolderAutomationSuggestions { folder } => self.folder_templates(&folder),
            ManagementAct::SetTemplateEnabled {
                folder,
                template,
                enabled,
            } => {
                let result = self.set_template(receipt, s, &folder, &template, enabled)?;
                self.scheduler.wake();
                Ok(result)
            }
            ManagementAct::SetAutomationEnabled { id, enabled } => {
                let result = if enabled {
                    let saved = service.show(&id)?;
                    service.enable(
                        receipt,
                        s,
                        saved["declaration"].clone(),
                        saved["digest"]
                            .as_str()
                            .ok_or_else(|| io::Error::other("Missing Automation digest."))?,
                    )?
                } else {
                    service.disable(receipt, s, &id)?
                };
                self.scheduler.wake();
                Ok(result)
            }
            ManagementAct::CreateFolder { name } => {
                let _guard = self
                    .work_fence
                    .write()
                    .map_err(|_| io::Error::other("Connected Folder registration unavailable."))?;
                Ok(
                    json!({"connectedFolder":crate::folder_ref(&amplefile_core::create_managed_folder(&self.root,&name)?)}),
                )
            }
            ManagementAct::SearchEverywhere {
                query,
                scope,
                limit,
            } => {
                if !matches!(scope.as_str(), "all" | "files" | "chats") {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Choose files, chats or all.",
                    ));
                }
                let options = amplefile_core::RecallOptions {
                    limit: limit.unwrap_or(10).min(50),
                    files: scope != "chats",
                    chats: scope != "files",
                    ..Default::default()
                };
                let ranked = amplefile_core::smart_search_everywhere(&self.root, &query, &options)?;
                Ok(json!({"everywhere":true,"scope":scope,"query":query,"ranked":ranked}))
            }
            ManagementAct::ListRecentlyDeleted => {
                let items = amplefile_core::list_recently_deleted(&self.root)?;
                Ok(
                    json!({"entries":items.entries,"retentionDays":items.retention_days,"damagedCount":items.damaged.len()}),
                )
            }
            ManagementAct::RestoreRecentlyDeleted { id } => {
                let _fence = self
                    .work_fence
                    .write()
                    .map_err(|_| io::Error::other("Active work reservation unavailable"))?;
                let list = amplefile_core::list_recently_deleted(&self.root)?;
                let entry = list
                    .entries
                    .iter()
                    .find(|e| e["id"] == id || e["entryId"] == id)
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::NotFound, "Recently Deleted entry not found.")
                    })?;
                let folder = entry["connectedFolderId"]
                    .as_str()
                    .or_else(|| entry["sourceConnectedFolderId"].as_str())
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Missing Connected Folder identity.",
                        )
                    })?;
                service.while_folder_idle(folder, || {
                    if self.engine.has_unsettled_work(folder) {
                        return Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "This Connected Folder has unfinished work.",
                        ));
                    }
                    if entry["kind"] == "connected-folder"
                        && entry["reason"] == "connected-folders.delete"
                    {
                        let recovered = amplefile_core::restore_managed_folder(&self.root, &id)?;
                        return Ok(json!({"entry":entry,"restored":recovered}));
                    }
                    Ok(json!(amplefile_core::restore_recently_deleted(
                        &self.root, &id
                    )?))
                })
            }
            ManagementAct::ListAutomations => Ok(json!({"automations":service.list()?})),
            ManagementAct::AutomationModels => {
                let rows = self.engine.model_catalog(false);
                let models=rows.iter().filter(|h|h.ready()).flat_map(|h|h.models.iter().map(|m|json!({"provider":h.status.harness,"providerName":h.status.harness.label(),"id":m.id,"name":m.name,"seesImages":m.sees_images}))).collect::<Vec<_>>();
                Ok(json!({"models":models}))
            }
            ManagementAct::ShowAutomation { id } => Ok(json!({"automation":service.show(&id)?})),
            ManagementAct::EnableAutomation { proposal } => {
                let file = fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(proposal)?;
                if !file.metadata()?.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Choose a regular Automation proposal file.",
                    ));
                }
                let mut bytes = Vec::new();
                file.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
                if bytes.len() > 1024 * 1024 {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "The Automation proposal is too large.",
                    ));
                }
                let document = Automations::declaration(serde_json::from_slice(&bytes)?)?;
                let digest = document["digest"].as_str().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "Invalid declaration digest.")
                })?;
                let result = service.enable(receipt, s, document["declaration"].clone(), digest)?;
                self.scheduler.wake();
                Ok(result)
            }
            ManagementAct::DisableAutomation { id } => {
                let result = service.disable(receipt, s, &id)?;
                self.scheduler.wake();
                Ok(result)
            }
            ManagementAct::RunAutomation { id } => service.run(receipt, s, &id),
            ManagementAct::AutomationReceipts { id } => Ok(
                json!({"receipts":service.receipts(id.as_deref())?.into_iter().rev().collect::<Vec<_>>()}),
            ),
            ManagementAct::AutomationStatus { id, run } => {
                self.automation_status(&id, run.as_deref())
            }
            ManagementAct::StopAutomation { id } => {
                let status = self.automation_status(&id, None)?;
                let run = status["run"]["runId"].as_str();
                if let Some(run) = run
                    && status["running"] == true
                {
                    service.stop(receipt, s, run)?;
                    return Ok(json!({"automationId":id,"runId":run,"stopped":true}));
                }
                Ok(json!({"automationId":id,"runId":null,"stopped":false}))
            }
        }
    }
    fn automation_status(&self, id: &str, run: Option<&str>) -> io::Result<Value> {
        let record = self.automations.show(id)?;
        let row = match run {
            Some(run) => {
                let r = self.automations.run_status(run)?;
                if r["automationId"] != id {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "Run not found for this Automation.",
                    ));
                }
                r
            }
            None => self
                .automations
                .receipts(Some(id))?
                .into_iter()
                .rev()
                .find(|r| r["scope"] == "run")
                .unwrap_or(Value::Null),
        };
        let active = row["outcome"] == "accepted"
            || row["status"] == "started"
            || row["state"] == "running"
            || row["outcome"] == "started"
            || row["status"] == "running";
        Ok(json!({"automationId":id,"health":record["health"],"run":row,"running":active}))
    }
}
