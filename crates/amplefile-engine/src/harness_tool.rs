//! Resident product tools derive their owner from the admitted turn. The MCP
//! subprocess transports arguments and has no independent view of local state.
use crate::{Engine, TurnRecord, Uuid, invalid, lock, requests::missing};
use amplefile_core::{Registry, read_identity};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, hash_map::Entry},
    io,
    sync::{Arc, Condvar, Mutex, atomic::Ordering},
};

pub(super) fn call_prefix(task: Uuid) -> String {
    let mut hash = Sha256::new();
    hash.update(b"amplefile-harness-call\0");
    hash.update(task.as_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash.finalize()[..16]);
    let mut prefix = uuid::Builder::from_random_bytes(bytes)
        .into_uuid()
        .to_string();
    prefix.truncate(prefix.len() - 6);
    prefix
}

pub(super) fn wrong_turn() -> io::Error {
    invalid(
        "This call does not belong to the running turn. Use the call identifier in the current message.",
    )
}

pub(super) fn call_id(task: Uuid, input: &str) -> io::Result<Uuid> {
    if input
        .strip_prefix(&call_prefix(task))
        .is_none_or(|tail| tail.len() != 6 || !tail.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(wrong_turn());
    }
    input.parse().map_err(|_| wrong_turn())
}

type CallResult = Result<Value, (io::ErrorKind, String)>;

struct Invocation {
    name: String,
    arguments: Value,
    result: Mutex<Option<CallResult>>,
    settled: Condvar,
}

#[derive(Default)]
pub(super) struct Calls(HashMap<Uuid, Arc<Invocation>>);

impl Engine {
    pub fn authorize_harness_token(&self, task: Uuid, token: &str) -> bool {
        if token.len() != 64 {
            return false;
        }
        lock(&self.inner.state).active.get(&task).is_some_and(|t| {
            !t.record.picture_child
                && !t.provider_drained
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
                .filter(|t| !t.provider_drained && !t.cancelled.load(Ordering::Acquire))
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
    /// Hold a call's result for its turn, independent of the MCP connection.
    /// Mutating tools still execute through their existing act receipt owner.
    pub fn execute_harness_tool(
        &self,
        task: Uuid,
        id: Uuid,
        name: &str,
        arguments: Value,
        resident: impl FnOnce(&str, &Value) -> io::Result<Value>,
    ) -> io::Result<Value> {
        call_id(task, &id.to_string())?;
        let owner = self.tool_owner(task).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                wrong_turn()
            } else {
                e
            }
        })?;
        let (invocation, first) = {
            let mut state = lock(&self.inner.state);
            let active = state
                .active
                .get_mut(&task)
                .filter(|turn| {
                    !turn.asking
                        && !turn.provider_drained
                        && !turn.cancelled.load(Ordering::Acquire)
                })
                .ok_or_else(wrong_turn)?;
            match active.tool_calls.0.entry(id) {
                Entry::Occupied(existing) => {
                    let previous = existing.get();
                    if previous.name != name || previous.arguments != arguments {
                        return Err(invalid(
                            "That call identifier belongs to a different tool or arguments. Use a new call number.",
                        ));
                    }
                    (previous.clone(), false)
                }
                Entry::Vacant(entry) => {
                    let call = Arc::new(Invocation {
                        name: name.to_owned(),
                        arguments,
                        result: Mutex::default(),
                        settled: Condvar::new(),
                    });
                    (entry.insert(call).clone(), true)
                }
            }
        };
        let mut result = lock(&invocation.result);
        if first {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let context = crate::tool_server::ToolServer::for_owner(self, &owner)?;
                context.execute(name, &invocation.arguments, id, resident)
            }))
            .unwrap_or_else(|_| Err(io::Error::other("The AmpleFile tool did not complete.")));
            *result = Some(outcome.map_err(|err| (err.kind(), err.to_string())));
            invocation.settled.notify_all();
        } else {
            result = invocation
                .settled
                .wait_while(result, |value| value.is_none())
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        match result.as_ref() {
            Some(Ok(value)) => Ok(value.clone()),
            Some(Err((kind, message))) => Err(io::Error::new(*kind, message.clone())),
            None => Err(io::Error::other("The AmpleFile tool did not complete.")),
        }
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
                    .is_none_or(|t| t.provider_drained || t.cancelled.load(Ordering::Acquire))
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
            "job_output" if !data.contains_key("job") => self
                .inner
                .jobs
                .tool_list(owner.connected_folder_id.as_deref(), &owner.request.chat_id),
            "recall" => crate::recall::run(self, &owner, &arguments)?,
            crate::background_wait::NAME => self.background_wait(&owner, &arguments)?,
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
        let text = match name.as_str() {
            "checklist" => {
                let Some(items) = result["items"].as_array() else {
                    return Ok(
                        json!({"content":[{"type":"text","text":"Checklist cleared."}],
                        "structuredContent":{"items":[]},"isError":false}),
                    );
                };
                let done = items.iter().filter(|item| item["status"] == "done").count();
                format!(
                    "Checklist saved ({done} of {} done):\n{}",
                    items.len(),
                    crate::turn_context::describe_checklist(items)
                )
            }
            "generate_image" => crate::generated_image::describe_result(&result),
            tool if tool.starts_with("chat_") => serde_json::to_string_pretty(&result)?,
            _ => serde_json::to_string(&result)?,
        };
        Ok(
            json!({"content":[{"type":"text","text":text}],"structuredContent":result,"isError":false}),
        )
    }
}
