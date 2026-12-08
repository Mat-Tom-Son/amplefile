//! CLI lineage uses an explicit running turn. The durable receipt names that
//! turn even for a refused call. Only landed mutations enter its request story.
use super::{Response, Server, ledger::Admission};
use serde_json::{Value, json};
use std::io;
use uuid::Uuid;

impl Server {
    pub(super) fn perform_attributed(
        &self,
        id: Uuid,
        name: &str,
        admission: Admission,
        parent: Option<&str>,
        effect: impl FnOnce(Option<Uuid>) -> io::Result<Value>,
    ) -> Response {
        crate::ledger::perform(
            &self.ledger,
            id,
            name,
            admission,
            parent,
            |task| self.engine.accepting_parent(task),
            |task| {
                let mut data = effect(task)?;
                if let Some(task) = task
                    && let Some(action) = landed_action(name, &data)
                    && let Err(error) = self.engine.record_parent_action(task, action)
                {
                    eprintln!(
                        "AmpleFile completed {name} but could not record its request action: {error}"
                    );
                }
                if name == "files.add"
                    && let Some(object) = data.as_object_mut()
                {
                    object.remove("sources");
                }
                Ok(data)
            },
        )
    }
}

/// The portable request schema enumerates its action vocabulary. Other
/// attributed calls (e.g. Automation runs) have a receipt only in 0.4.1.
fn landed_action(name: &str, data: &Value) -> Option<Value> {
    match name {
        "chat.send"
        | "agent.ask"
        | "agent.answer"
        | "chat.rename"
        | "chat.snooze"
        | "chat.archive"
        | "chat.resume"
        | "chat.compact"
        | "chat.report"
        | "chat.ask"
        | "chat.answer"
        | "chat.handoff"
        | "chat.steer"
        | "chat.copy"
        | "history.save"
        | "history.restore"
        | "history.restore-file"
        | "files.add"
        | "files.move"
        | "files.rename"
        | "files.delete"
        | "files.mkdir"
        | "files.create"
        | "connected-folders.create"
        | "connected-folders.register"
        | "connected-folders.rename"
        | "connected-folders.unregister"
        | "connected-folders.delete"
        | "connected-folders.appearance.apply"
        | "connected-folders.appearance.reset"
        | "connected-folders.appearance.undo"
        | "connected-folders.role.set"
        | "connected-folders.role.clear"
        | "connected-folders.worker.model"
        | "connected-folders.worker.instructions"
        | "automations.enable"
        | "jobs.start"
        | "jobs.stop"
        | "recently-deleted.restore" => {}
        _ => return None,
    }
    let folder = if name == "connected-folders.register" {
        data
    } else {
        &data["connectedFolder"]
    };
    let job = &data["job"];
    let mut action = json!({"command":name});
    for (key, value) in [
        (
            "connectedFolderId",
            folder.get("id").unwrap_or(&job["connectedFolderId"]),
        ),
        (
            "connectedFolderName",
            folder.get("name").unwrap_or(&job["connectedFolderName"]),
        ),
        (
            "conversationId",
            data.get("conversationId")
                .unwrap_or(&data["conversation"]["id"]),
        ),
        (
            "taskId",
            data.get("taskId")
                .or_else(|| data["task"].get("taskId"))
                .unwrap_or(&job["taskId"]),
        ),
        (
            "checkpointId",
            data.get("checkpointId")
                .unwrap_or(&data["safetyCheckpointId"]),
        ),
    ] {
        if value.is_string() {
            action[key] = value.clone();
        }
    }
    if name == "files.add" {
        action["sources"] = data["sources"].clone();
        action["copied"] = data["copied"].clone();
    }
    if matches!(
        name,
        "connected-folders.create" | "connected-folders.register"
    ) && let Some(root) = folder.get("connectedFolderRoot")
    {
        action["connectedFolderRoot"] = root.clone();
    }
    Some(action)
}
