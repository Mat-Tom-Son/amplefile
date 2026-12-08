//! CLI lineage uses an explicit running turn. The durable receipt names that
//! turn even for a refused call. Only landed mutations enter its request story.
use super::{Response, Server, Surface};
use serde_json::{Value, json};
use std::io;
use uuid::Uuid;

impl Server {
    pub(super) fn perform_attributed(
        &self,
        id: Uuid,
        name: &str,
        surface: Surface,
        parent: Option<Uuid>,
        effect: impl FnOnce() -> io::Result<Value>,
    ) -> Response {
        let Some(task) = parent else {
            return self.perform(id, name, surface, effect);
        };
        if !self.engine.accepting_parent(task) {
            return match self.ledger.lock().map_err(|_| io::Error::other("Receipt journal unavailable"))
                .and_then(|mut ledger| ledger.reject_parent(id, name, surface.label(), task))
            {
                Ok(()) => Response::Error {
                    code: "AlreadyExists".into(),
                    message: "The turn named by --parent-task is no longer active.".into(),
                    receipt_id: Some(id),
                },
                Err(error) => Response::from_result::<()>(Err(error)),
            };
        }
        self.perform_for(id, name, surface, parent, || {
            let data = effect()?;
            if let Some(action) = landed_action(name, &data)
                && let Err(error) = self.engine.record_parent_action(task, action)
            {
                // An attribution failure must never invite a second effect.
                eprintln!("AmpleFile completed {name} but could not record its request action: {error}");
            }
            Ok(data)
        })
    }
}

/// The portable request schema enumerates its action vocabulary. Other
/// attributed calls (e.g. Automation runs) have a receipt only in 0.4.1.
fn landed_action(name: &str, data: &Value) -> Option<Value> {
    match name {
        "chat.send" | "chat.rename" | "chat.snooze" | "chat.archive" | "chat.resume"
        | "chat.compact" | "chat.report" | "chat.ask" | "chat.answer" | "chat.handoff"
        | "chat.steer" | "chat.copy" | "history.save" | "history.restore"
        | "history.restore-file" | "files.add" | "files.move" | "files.rename"
        | "files.delete" | "files.mkdir" | "files.create" | "connected-folders.create"
        | "connected-folders.register" | "connected-folders.rename" | "connected-folders.unregister"
        | "connected-folders.delete" | "connected-folders.appearance.apply"
        | "connected-folders.appearance.reset" | "connected-folders.appearance.undo"
        | "connected-folders.role.set" | "connected-folders.role.clear"
        | "connected-folders.worker.model" | "connected-folders.worker.instructions"
        | "automations.enable" | "jobs.start" | "jobs.stop" | "recently-deleted.restore" => {}
        _ => return None,
    }
    let folder = if name == "connected-folders.register" { data } else { &data["connectedFolder"] };
    let mut action = json!({"command":name});
    for (key, value) in [
        ("connectedFolderId", &folder["id"]),
        ("connectedFolderName", &folder["name"]),
        ("conversationId", data.get("conversationId").unwrap_or(&data["conversation"]["id"])),
        ("taskId", data.get("taskId").unwrap_or(&data["task"]["taskId"])),
        ("checkpointId", &data["checkpointId"]),
    ] {
        if value.is_string() {
            action[key] = value.clone();
        }
    }
    if matches!(name, "connected-folders.create" | "connected-folders.register")
        && let Some(root) = folder.get("connectedFolderRoot")
    {
        action["connectedFolderRoot"] = root.clone();
    }
    Some(action)
}
