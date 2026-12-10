use crate::{Server, Surface};
use amplefile_core::RecoverPoison;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs, io,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Condvar, Mutex, atomic::Ordering},
    time::{Duration, SystemTime},
};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub enum ManagementAct {
    CommandLineStatus,
    DeleteRecentlyDeleted {
        id: String,
    },
    RemoveCommandLine {
        target: Option<String>,
    },
    SetContinuations {
        enabled: bool,
    },
    SetRetention {
        days: u64,
    },
    AgentOverview,
    RenameAgentChat {
        chat: String,
        title: String,
    },
    DeleteAgentChat {
        chat: String,
    },
    MarkOverviewSeen {
        cursor: String,
    },
    StopAgent {
        task: String,
    },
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
    DeleteAutomation {
        id: String,
    },
    RestoreAutomation {
        deleted_by: Uuid,
    },
    ListAutomations,
    SettingsAutomations {
        selected: Option<String>,
    },
    EnableListedAutomation {
        file: String,
        digest: String,
    },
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
    RetryManagedTransfer {
        id: String,
    },
}
impl ManagementAct {
    pub(crate) fn window_only(&self) -> bool {
        matches!(
            self,
            Self::EnableListedAutomation { .. }
                | Self::SettingsAutomations { .. }
                | Self::DeleteRecentlyDeleted { .. }
                | Self::RetryManagedTransfer { .. }
                | Self::RemoveCommandLine { .. }
                | Self::InstallCommandLine { .. }
                | Self::CommandLineStatus
                | Self::SetContinuations { .. }
                | Self::SetRetention { .. }
                | Self::RenameAgentChat { .. }
                | Self::DeleteAgentChat { .. }
                | Self::MarkOverviewSeen { .. }
                | Self::FolderAutomationSuggestions { .. }
                | Self::SetTemplateEnabled { .. }
                | Self::SetAutomationEnabled { .. }
        )
    }
    pub fn name(&self) -> &'static str {
        match self {
            Self::SetContinuations { .. } => "requests.continuations",
            Self::SetRetention { .. } => "recently-deleted.retention",
            Self::AgentOverview => "agent.overview",
            Self::RenameAgentChat { .. } => "agent.chat.rename",
            Self::DeleteAgentChat { .. } => "agent.chat.delete",
            Self::MarkOverviewSeen { .. } => "agent.overview.seen",
            Self::StopAgent { .. } => "agent.stop",
            Self::CommandLineStatus => "command-line.status",
            Self::RemoveCommandLine { .. } => "command-line.remove",
            Self::DeleteRecentlyDeleted { .. } => "recently-deleted.delete-now",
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
            Self::DeleteAutomation { .. } => "automations.delete",
            Self::RestoreAutomation { .. } => "automations.restore",
            Self::ListAutomations => "automations.list",
            Self::SettingsAutomations { .. } => "settings.automations",
            Self::AutomationModels => "automations.models",
            Self::ShowAutomation { .. } => "automations.show",
            Self::EnableAutomation { .. } | Self::EnableListedAutomation { .. } => {
                "automations.enable"
            }
            Self::DisableAutomation { .. } => "automations.disable",
            Self::RunAutomation { .. } => "automations.run",
            Self::StopAutomation { .. } => "automations.stop",
            Self::AutomationStatus { .. } => "automations.status",
            Self::AutomationReceipts { .. } => "automations.receipts",
            Self::ListRecentlyDeleted => "recently-deleted.list",
            Self::RestoreRecentlyDeleted { .. } => "recently-deleted.restore",
            Self::RetryManagedTransfer { .. } => "recently-deleted.retry-transfer",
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
        let mut g = self.generation.lock().recover_poison();
        *g = g.wrapping_add(1);
        self.wake.notify_all();
    }
    /// Keep cleanup off the accept and Automation threads. An hourly wall-clock
    /// check also catches up after the computer resumes from sleep.
    pub fn run_retention(&self, host: &Server) {
        let day = Duration::from_secs(24 * 60 * 60);
        let mut last = None;
        while !host.quitting.load(Ordering::Acquire) {
            let now = SystemTime::now();
            if last.is_none_or(|last| now.duration_since(last).map_or(true, |d| d >= day)) {
                if let Err(e) = amplefile_core::purge_expired_recently_deleted(&host.root, now) {
                    eprintln!("AmpleFile could not clean Recently Deleted: {e}");
                }
                if let Err(e) = host.engine.purge_if_due() {
                    eprintln!("AmpleFile could not tidy completed requests and jobs: {e}");
                }
                last = Some(now);
            }
            let guard = self.generation.lock().recover_poison();
            drop(
                self.wake
                    .wait_timeout_while(guard, Duration::from_secs(3600), |_| {
                        !host.quitting.load(Ordering::Acquire)
                    })
                    .recover_poison(),
            );
        }
    }
    pub fn run(&self, host: &Server) {
        let mut g = self.generation.lock().recover_poison();
        while !host.quitting.load(Ordering::Acquire) {
            let epoch = *g;
            if host.automations.has_active_triggers() {
                let (guard, _) = self
                    .wake
                    .wait_timeout_while(g, Duration::from_secs(2), |g| *g == epoch)
                    .recover_poison();
                drop(guard);
                if !host.quitting.load(Ordering::Acquire)
                    && (!host.desktop_detached.load(Ordering::Acquire)
                        || host.desktop_background.retained())
                    && let Ok(_work) = host.engine.begin_work()
                    && let Err(e) = host.automations.tick()
                {
                    eprintln!("AmpleFile Automation scheduler: {e}");
                }
                g = self.generation.lock().recover_poison();
            } else {
                g = self
                    .wake
                    .wait_while(g, |g| *g == epoch && !host.quitting.load(Ordering::Acquire))
                    .recover_poison();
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
    ) -> crate::HostResult<Value> {
        let s = surface.label();
        let service = &self.automations;
        match act {
            ManagementAct::SetContinuations { enabled } => {
                self.engine.set_continuations(enabled).map_err(Into::into)
            }
            ManagementAct::SetRetention { days } => {
                amplefile_core::set_recently_deleted_retention(&self.root, days)?;
                Ok(json!({"retentionDays":days}))
            }
            ManagementAct::AgentOverview => {
                self.engine.overview(None).map_err(crate::HostError::from)
            }
            ManagementAct::RenameAgentChat { chat, title } => {
                self.rename_agent_chat(receipt, &chat, &title)
            }
            ManagementAct::DeleteAgentChat { chat } => self.delete_agent_chat(receipt, &chat),
            ManagementAct::MarkOverviewSeen { cursor } => self
                .engine
                .mark_overview_seen(s, &cursor)
                .map_err(Into::into),
            ManagementAct::StopAgent { task } => self.engine.stop_agent(&task).map_err(Into::into),
            ManagementAct::CommandLineStatus => crate::command_line::status(),
            ManagementAct::RemoveCommandLine { target } => {
                crate::command_line::remove(&self.root, target.as_deref())
            }
            ManagementAct::DeleteRecentlyDeleted { id } => {
                let _fence = self.work_fence.write().map_err(|_| {
                    io::Error::other(crate::error::HostProblem::WorkReservationUnavailable)
                })?;
                amplefile_core::delete_recently_deleted(&self.root, &id).map_err(Into::into)
            }
            ManagementAct::InstallCommandLine { targets } => crate::command_line::install(&targets),
            ManagementAct::FolderAutomationSuggestions { folder } => self.folder_templates(&folder),
            ManagementAct::SetTemplateEnabled {
                folder,
                template,
                enabled,
            } => self.set_template_enabled(receipt, s, &folder, &template, enabled),
            ManagementAct::SetAutomationEnabled { id, enabled } => {
                self.set_automation_enabled(receipt, s, &id, enabled)
            }
            ManagementAct::CreateFolder { name } => self.create_folder(surface, &name),
            ManagementAct::SearchEverywhere {
                query,
                scope,
                limit,
            } => self.search_everywhere(query, scope, limit),
            ManagementAct::ListRecentlyDeleted => {
                let items = amplefile_core::list_recently_deleted(&self.root)?;
                Ok(json!({
                    "entries": items.entries,
                    "retentionDays": items.retention_days,
                    "damagedCount": items.damaged.len()
                }))
            }
            ManagementAct::RetryManagedTransfer { id } => self.retry_managed_transfer(&id),
            ManagementAct::RestoreRecentlyDeleted { id } => self.restore_recently_deleted(&id),
            ManagementAct::DeleteAutomation { id } => {
                let result = service.delete(receipt, s, &id)?;
                self.scheduler.wake();
                Ok(result)
            }
            ManagementAct::RestoreAutomation { deleted_by } => service
                .restore_deleted(receipt, s, deleted_by)
                .map_err(Into::into),
            ManagementAct::SettingsAutomations { selected } => {
                self.automation_settings(selected.as_deref(), None, true)
            }
            ManagementAct::ListAutomations => Ok(json!({"automations":service.summaries()?})),
            ManagementAct::AutomationModels => self.automation_models(),
            ManagementAct::ShowAutomation { id } => Ok(json!({"automation":service.details(&id)?})),
            request @ (ManagementAct::EnableAutomation { .. }
            | ManagementAct::EnableListedAutomation { .. }) => {
                self.enable_automation(receipt, s, request)
            }
            ManagementAct::DisableAutomation { id } => self.disable_automation(receipt, s, &id),
            ManagementAct::RunAutomation { id } => self.run_automation(receipt, s, &id),
            ManagementAct::AutomationReceipts { id } => service
                .receipt_projection(id.as_deref())
                .map_err(Into::into),
            ManagementAct::AutomationStatus { id, run } => service
                .status_view(
                    &id,
                    run.as_deref().ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "Provide the run id from automations run.",
                        )
                    })?,
                )
                .map_err(Into::into),
            ManagementAct::StopAutomation { id } => self.stop_automation(receipt, s, &id),
        }
    }

    fn set_template_enabled(
        &self,
        receipt: Uuid,
        s: &str,
        folder: &str,
        template: &str,
        enabled: bool,
    ) -> crate::HostResult<Value> {
        let result = self.set_template(receipt, s, folder, template, enabled)?;
        self.scheduler.wake();
        Ok(result)
    }

    fn set_automation_enabled(
        &self,
        receipt: Uuid,
        s: &str,
        id: &str,
        enabled: bool,
    ) -> crate::HostResult<Value> {
        let service = &self.automations;
        let result = if enabled {
            let saved = service.show(id)?;
            service.enable(
                receipt,
                s,
                saved["declaration"].clone(),
                saved["digest"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("Missing Automation digest."))?,
            )?
        } else {
            service.disable(receipt, s, id)?
        };
        self.scheduler.wake();
        Ok(result)
    }

    fn create_folder(&self, surface: Surface, name: &str) -> crate::HostResult<Value> {
        let _guard = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other("Connected Folder registration unavailable."))?;
        let folder = amplefile_core::create_managed_folder(&self.root, name)?;
        if matches!(surface, Surface::MainWindow) {
            crate::folder_setup::offer(&self.root, &folder.id)?;
        }
        Ok(json!({"connectedFolder":crate::folder_ref(&folder)}))
    }

    fn search_everywhere(
        &self,
        query: String,
        scope: String,
        limit: Option<usize>,
    ) -> crate::HostResult<Value> {
        if !matches!(scope.as_str(), "all" | "files" | "chats") {
            return Err(crate::HostError::with_kind(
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

    fn retry_managed_transfer(&self, id: &str) -> crate::HostResult<Value> {
        let service = &self.automations;
        let _fence = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other(crate::error::HostProblem::WorkReservationUnavailable))?;
        let items = amplefile_core::list_recently_deleted(&self.root)?;
        let folder = items
            .entries
            .iter()
            .find(|item| item["id"] == id && item["managedTransferRetry"] == true)
            .and_then(|item| item["connectedFolderId"].as_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "This Connected Folder transfer no longer needs recovery.",
                )
            })?;
        service
            .while_folder_idle(folder, || {
                if self.engine.has_unsettled_work(folder) {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "This Connected Folder has unfinished work.",
                    ));
                }
                amplefile_core::retry_managed_folder_transfer(&self.root, id, folder)?;
                Ok(json!({"id":id,"recovered":true}))
            })
            .map_err(Into::into)
    }

    fn restore_recently_deleted(&self, id: &str) -> crate::HostResult<Value> {
        let service = &self.automations;
        let read = self
            .work_fence
            .read()
            .map_err(|_| io::Error::other(crate::error::HostProblem::WorkReservationUnavailable))?;
        let list = amplefile_core::list_recently_deleted(&self.root)?;
        let entry = list
            .entries
            .iter()
            .find(|e| e["id"] == id || e["entryId"] == id)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "Recently Deleted entry not found.")
            })?;
        if matches!(
            entry["reason"].as_str(),
            Some("files.delete" | "history.restore.interrupted")
        ) {
            return Ok(json!(amplefile_core::restore_recently_deleted(
                &self.root, id
            )?));
        }
        drop(read);
        let fence = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other(crate::error::HostProblem::WorkReservationUnavailable))?;
        if entry["connectedFolderId"] == "amplefile-agent" && entry["reason"] == "agent.chat.delete"
        {
            let chat = entry["originalPath"]
                .as_str()
                .and_then(|path| path.strip_prefix(".amplefile/conversations/"))
                .and_then(|name| name.strip_suffix(".jsonl"))
                .filter(|id| amplefile_core::valid_chat_id(id))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "Invalid deleted Chat.")
                })?;
            let change = self.engine.while_agent_chat_settled(chat, || {
                Ok(json!(amplefile_core::restore_recently_deleted(
                    &self.root, id
                )?))
            });
            drop(fence);
            return change?.finish().map_err(Into::into);
        }
        let folder = entry["connectedFolderId"]
            .as_str()
            .or_else(|| entry["sourceConnectedFolderId"].as_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Missing Connected Folder identity.",
                )
            })?;
        let managed =
            entry["kind"] == "connected-folder" && entry["reason"] == "connected-folders.delete";
        let result = service.while_folder_idle(folder, || {
            if self.engine.has_unsettled_work(folder) {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "This Connected Folder has unfinished work.",
                ));
            }
            if managed {
                let recovered = amplefile_core::restore_managed_folder(&self.root, id)?;
                return Ok(json!({"entry":entry,"restored":recovered}));
            }
            Ok(json!(amplefile_core::restore_recently_deleted(
                &self.root, id
            )?))
        })?;
        if managed {
            let _ = service.note_folder_registered(folder);
        }
        Ok(result)
    }

    fn automation_models(&self) -> crate::HostResult<Value> {
        let rows = self.engine.model_catalog(false);
        let models = rows
            .iter()
            .filter(|h| h.ready())
            .flat_map(|h| {
                h.models.iter().map(|m| {
                    json!({
                        "provider": h.status.harness,
                        "providerName": h.status.harness.label(),
                        "id": m.id,
                        "name": m.name,
                        "seesImages": m.sees_images
                    })
                })
            })
            .collect::<Vec<_>>();
        Ok(json!({"models":models}))
    }

    fn enable_automation(
        &self,
        receipt: Uuid,
        s: &str,
        request: ManagementAct,
    ) -> crate::HostResult<Value> {
        let service = &self.automations;
        let document = match request {
            ManagementAct::EnableAutomation { proposal } => crate::automation_proposals::document(
                fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                    .open(proposal)?,
            )?,
            ManagementAct::EnableListedAutomation { file, digest } => {
                crate::automation_proposals::reviewed(&self.root, &file, &digest)?
            }
            _ => unreachable!(),
        };
        let digest = document["digest"].as_str().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "Invalid declaration digest.")
        })?;
        let declaration = &document["declaration"];
        let id = declaration["id"]
            .as_str()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Missing Automation id."))?;
        let row = service.enable(receipt, s, declaration.clone(), digest)?;
        let grant = row["grants"]
            .as_array()
            .and_then(|v| v.last())
            .ok_or_else(|| io::Error::other("Missing Automation grant."))?;
        let details = service.details(id)?;
        let result = json!({
            "automationId": id,
            "title": declaration["title"],
            "declarationDigest": digest,
            "referencedConnectedFolderIds": details["referencedConnectedFolderIds"],
            "health": row["health"],
            "enabledAt": grant["enabledAt"],
            "alreadyEnabled": grant["requestId"]!=receipt.to_string(),
            "stoppedRunId": null
        });
        self.scheduler.wake();
        Ok(result)
    }

    fn disable_automation(&self, receipt: Uuid, s: &str, id: &str) -> crate::HostResult<Value> {
        let service = &self.automations;
        let stopped = service.active_run(id);
        let row = service.disable(receipt, s, id)?;
        let result = json!({"automationId":id,"disabled":true,"digest":row["digest"],"stoppedRunId":stopped});
        self.scheduler.wake();
        Ok(result)
    }

    fn run_automation(&self, receipt: Uuid, s: &str, id: &str) -> crate::HostResult<Value> {
        let service = &self.automations;
        let admission = service.run(receipt, s, id)?;
        service
            .status_view(
                id,
                admission["runId"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("Missing Automation run id."))?,
            )
            .map_err(Into::into)
    }

    fn stop_automation(&self, receipt: Uuid, s: &str, id: &str) -> crate::HostResult<Value> {
        let service = &self.automations;
        service.show(id)?;
        let run = service.active_run(id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::WouldBlock,
                "This Automation has no active run.",
            )
        })?;
        service.stop(receipt, s, &run)?;
        Ok(json!({"automationId":id,"runId":run,"stopped":true}))
    }
}
