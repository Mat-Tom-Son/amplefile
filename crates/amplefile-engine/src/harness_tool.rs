//! Resident product tools derive their owner from the admitted turn. The MCP
//! subprocess transports arguments and has no independent view of local state.
use crate::{Engine, TurnRecord, Uuid, invalid, lock, requests::missing};
use amplefile_core::{Registry, read_identity};
use serde_json::{Value, json};
use std::{io, sync::atomic::Ordering};

impl Engine {
    pub fn authorize_harness_token(&self, task: Uuid, token: &str) -> bool {
        if token.len() != 64 {
            return false;
        }
        lock(&self.inner.state).active.get(&task).is_some_and(|t| {
            !t.record.picture_child
                && !t.cancelled.load(Ordering::Acquire)
                && t.harness_token
                    .as_bytes()
                    .iter()
                    .zip(token.as_bytes())
                    .fold(0u8, |diff, (a, b)| diff | (a ^ b))
                    == 0
        })
    }
    pub(super) fn tool_owner(&self, task: Uuid) -> io::Result<TurnRecord> {
        let record = {
            let state = lock(&self.inner.state);
            state
                .active
                .get(&task)
                .filter(|t| !t.cancelled.load(Ordering::Acquire))
                .map(|t| t.record.clone())
                .ok_or_else(missing)?
        };
        if record.picture_child {
            return Err(invalid("This picture task uses its own image tool."));
        }
        if let Some(id) = &record.connected_folder_id {
            let registry = Registry::load(&self.inner.store.base)?;
            let folder = registry.select(id)?;
            if folder.root != record.request.cwd
                || read_identity(&folder.root)?.is_none_or(|m| m.id != *id)
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "The Connected Folder identity changed.",
                ));
            }
        } else if !record.is_agent {
            return Err(missing());
        }
        Ok(record)
    }
    pub fn direct_children(&self, task: Uuid, scope: Option<&str>) -> io::Result<Value> {
        lock(&self.inner.graph).direct_children(task, scope)
    }
    pub fn harness_tool(
        &self,
        task: Uuid,
        id: Uuid,
        name: String,
        arguments: Value,
    ) -> io::Result<Value> {
        let owner = self.tool_owner(task)?;
        let spec = crate::tool_server::ToolServer::resident_spec(!owner.is_agent, &name)
            .ok_or_else(|| invalid("Unknown product tool."))?;
        crate::tool_catalog::validate(&spec["inputSchema"], &arguments)?;
        let data = arguments
            .as_object()
            .ok_or_else(|| invalid("Provide tool arguments as an object."))?;
        if amplefile_computer::catalog()
            .iter()
            .any(|t| t["name"] == name)
        {
            let key = task.to_string();
            {
                let state = lock(&self.inner.state);
                if state
                    .active
                    .get(&task)
                    .is_none_or(|t| t.cancelled.load(Ordering::Acquire))
                {
                    return Err(missing());
                }
                self.computer_controls().begin(&key)?;
            }
            return self.computer_controls().call(&key, &name, arguments);
        }
        let result = match name.as_str() {
            "orchestrator_capabilities" => self.capabilities(&owner, &arguments),
            "delegate_task" => self.delegate(&owner, id, &arguments)?,
            "task_status" => self.child_status(
                &owner,
                crate::child_tools::field(&arguments, "taskId")?,
                std::time::Duration::ZERO,
                true,
            )?,
            "task_cancel" => {
                self.cancel_child(&owner, crate::child_tools::field(&arguments, "taskId")?)?
            }
            "generate_image" => self.make_picture(&owner, id, &arguments)?,
            "recall" => crate::recall::run(self, &owner, &arguments)?,
            "chat_children" if data.is_empty() => {
                self.direct_children(task, owner.connected_folder_id.as_deref())?
            }
            "checklist" if data.len() == 1 && data.contains_key("items") => self.set_checklist(
                task,
                owner.connected_folder_id.as_deref(),
                data["items"].clone(),
            )?,
            tool if tool.starts_with("amplefile_engine_") => {
                self.thread_tool(&owner, id, tool, &arguments)?
            }
            tool if tool.starts_with("chat_") => self.chat_tool(&owner, id, tool, &arguments)?,
            _ => return Err(invalid("Unknown tool or invalid arguments for this task.")),
        };
        Ok(
            json!({"content":[{"type":"text","text":serde_json::to_string(&result)?}],"structuredContent":result,"isError":false}),
        )
    }
}
