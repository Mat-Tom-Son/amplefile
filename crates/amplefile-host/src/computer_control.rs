//! Setup and takeover are person actions on the private window connection.
use crate::{HostClient, Server};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;
#[derive(Clone, Copy, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ComputerControlAction {
    Status,
    Check,
    RequestPermissions,
    StartSharing,
    StopSharing,
    TakeOver { task: Uuid },
}
impl HostClient {
    pub fn computer_control(&self, action: ComputerControlAction) -> std::io::Result<Value> {
        self.call(crate::wire::Command::ComputerControl {
            id: Uuid::new_v4(),
            action,
        })
        .map_err(std::io::Error::from)
    }
}
impl Server {
    pub(super) fn computer_control(
        &self,
        action: ComputerControlAction,
    ) -> crate::HostResult<Value> {
        let service = self.engine.computer_controls();
        let mut status = match action {
            ComputerControlAction::Status => service.status(),
            ComputerControlAction::Check => service.recheck(),
            ComputerControlAction::RequestPermissions => service.request_permissions()?,
            ComputerControlAction::StartSharing => service.start_sharing()?,
            ComputerControlAction::StopSharing => service.stop_sharing()?,
            ComputerControlAction::TakeOver { task } => {
                let owner = self.engine.get(task)?;
                let is_using =
                    service.status()["activeSessions"]
                        .as_array()
                        .is_some_and(|sessions| {
                            sessions.iter().any(|id| {
                                id.as_str().and_then(|s| Uuid::parse_str(s).ok()) == Some(task)
                            })
                        });
                if !is_using || owner.status.is_terminal() {
                    return Err(crate::HostError::failure("This turn has finished."));
                }
                service.take_over(&task.to_string());
                self.engine.stop(task)?;
                service.status()
            }
        };
        let ids = status["activeSessions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str()?.parse().ok());
        let registry = amplefile_core::Registry::load(&self.root)?;
        let turns = ids
            .filter_map(|id| self.engine.get(id).ok())
            .filter(|r| !r.status.is_terminal())
            .map(|r| {
                let name = r
                    .connected_folder_id
                    .as_deref()
                    .and_then(|id| registry.select(id).ok())
                    .map_or_else(
                        || "AmpleFile Agent".to_string(),
                        |f| format!("Worker in {}", f.name),
                    );
                serde_json::json!({"taskId":r.request.id,"name":name})
            })
            .collect::<Vec<_>>();
        status["activeTurns"] = serde_json::json!(turns);
        #[cfg(target_os = "linux")]
        if let Some(turn) = service
            .sharing_owner()
            .and_then(|id| self.engine.get(id).ok())
            && !turn.status.is_terminal()
        {
            status["computerSession"]["owner"] = serde_json::json!({
                "scope": if turn.connected_folder_id.is_some() { "worker" } else { "management" }
            });
        }
        Ok(status)
    }
}
