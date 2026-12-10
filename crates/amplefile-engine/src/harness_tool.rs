//! Resident product tools derive their owner from the admitted turn. The MCP
//! subprocess transports arguments and has no independent view of local state.
use crate::{Engine, TurnRecord, Uuid, invalid, lock, requests::missing};
use amplefile_core::RecoverPoison;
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

pub(super) fn call_id(task: Uuid, input: &str) -> crate::EngineResult<Uuid> {
    if input
        .strip_prefix(&call_prefix(task))
        .is_none_or(|tail| tail.len() != 6 || !tail.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(wrong_turn().into());
    }
    input
        .parse()
        .map_err(|_| wrong_turn())
        .map_err(crate::EngineError::from)
}

type CallResult = Result<Value, (io::ErrorKind, String)>;

struct Invocation {
    name: String,
    argument_digest: [u8; 32],
    result: Mutex<Option<CallResult>>,
    settled: Condvar,
}

impl Invocation {
    fn complete(&self, arguments: &Value, result: CallResult) -> crate::EngineResult<Value> {
        let cached = if result
            .as_ref()
            .is_ok_and(|value| self.release_read_result(arguments, value))
        {
            // Keep the call identity so a retry can ask for fresh data
            // without reusing the original call number.
            Err((
                io::ErrorKind::AlreadyExists,
                "This read already completed. Use a new call number for a fresh result.".into(),
            ))
        } else {
            result.clone()
        };
        *lock(&self.result) = Some(cached);
        self.settled.notify_all();
        result
            .map_err(|(kind, message)| io::Error::new(kind, message))
            .map_err(Into::into)
    }

    fn release_read_result(&self, arguments: &Value, result: &Value) -> bool {
        let tool = if self.name == "tool_call" {
            arguments["name"].as_str().unwrap_or_default()
        } else {
            &self.name
        };
        if !matches!(
            tool,
            "observe_ui"
                | "wait_for"
                | "search_ui"
                | "inspect_ui"
                | "expand_ui"
                | "read_text"
                | "recall"
                | "tool_search"
                | "folder_search"
                | "folder_context"
                | "connected_folders"
        ) {
            return false;
        }
        if result["content"]
            .as_array()
            .is_some_and(|content| content.iter().any(|part| part["type"] == "image"))
        {
            return true;
        }
        // Count the wire bytes without materializing a second JSON buffer.
        serde_json::to_writer(ReadBudget(128 * 1024), result).is_err()
    }
}

struct ReadBudget(usize);

impl io::Write for ReadBudget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self.0.checked_sub(bytes.len()).ok_or_else(|| {
            io::Error::other("The read result is too large to retain for replay.")
        })?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Calls(HashMap<Uuid, Arc<Invocation>>);

pub fn session_token_matches(expected: &str, presented: &str) -> bool {
    use hmac::digest::CtOutput;
    use sha2::Sha512;

    let (Ok(expected), Ok(presented)) = (
        <[u8; 64]>::try_from(expected.as_bytes()),
        <[u8; 64]>::try_from(presented.as_bytes()),
    ) else {
        return false;
    };
    CtOutput::<Sha512>::new(expected.into()) == CtOutput::<Sha512>::new(presented.into())
}

impl Engine {
    pub fn authorize_harness_token(&self, task: Uuid, token: &str) -> bool {
        if token.len() != 64 {
            return false;
        }
        lock(&self.inner.state).active.get(&task).is_some_and(|t| {
            !t.record.picture_child
                && !t.cancelled.load(Ordering::Acquire)
                && session_token_matches(&t.harness_token, token)
        })
    }
    pub(super) fn tool_owner(&self, task: Uuid) -> crate::EngineResult<TurnRecord> {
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
            return Err(invalid("This picture task uses its own image tool.").into());
        }
        if let Some(id) = &record.connected_folder_id {
            if self.inner.store.folder_id(&record.request.cwd)?.as_deref() != Some(id) {
                return Err(crate::EngineError::with_kind(
                    io::ErrorKind::PermissionDenied,
                    "The Connected Folder identity changed.",
                ));
            }
        } else if !record.is_agent {
            return Err(missing().into());
        }
        Ok(record)
    }
    pub fn direct_children(
        &self,
        task: Uuid,
        scope: Option<&str>,
    ) -> crate::EngineResult<crate::ChildRequests> {
        lock(&self.inner.graph).direct_children(task, scope)
    }
    /// Hold a call's result for its turn, independent of the MCP connection.
    /// Mutating tools still execute through their existing act receipt owner.
    pub fn execute_harness_tool(
        &self,
        task: Uuid,
        id: Uuid,
        name: &str,
        mut arguments: Value,
        resident: impl FnOnce(&str, &Value) -> io::Result<Value>,
    ) -> crate::EngineResult<Value> {
        call_id(task, &id.to_string())?;
        let owner = self.tool_owner(task).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                wrong_turn().into()
            } else {
                e
            }
        })?;
        arguments.sort_all_objects();
        let mut digest = Sha256::new();
        serde_json::to_writer(&mut digest, &arguments)?;
        let argument_digest = digest.finalize().into();
        let (invocation, first) = {
            let mut state = lock(&self.inner.state);
            let active = state
                .active
                .get_mut(&task)
                .filter(|turn| !turn.asking && !turn.cancelled.load(Ordering::Acquire))
                .ok_or_else(wrong_turn)?;
            match active.tool_calls.0.entry(id) {
                Entry::Occupied(existing) => {
                    let previous = existing.get();
                    if previous.name != name || previous.argument_digest != argument_digest {
                        return Err(invalid(
                            "That call identifier belongs to a different tool or arguments. Use a new call number.",
                        ).into());
                    }
                    (previous.clone(), false)
                }
                Entry::Vacant(entry) => {
                    let call = Arc::new(Invocation {
                        name: name.to_owned(),
                        argument_digest,
                        result: Mutex::default(),
                        settled: Condvar::new(),
                    });
                    (entry.insert(call).clone(), true)
                }
            }
        };
        if first {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let context = crate::tool_server::ToolServer::for_owner(self, &owner)?;
                context.execute(name, &arguments, id, resident)
            }))
            .unwrap_or_else(|_| {
                Err(crate::EngineError::failure(
                    "The AmpleFile tool did not complete.",
                ))
            });
            return invocation.complete(
                &arguments,
                outcome.map_err(|err| (err.kind(), err.to_string())),
            );
        }
        let result = invocation
            .settled
            .wait_while(lock(&invocation.result), |value| value.is_none())
            .recover_poison();
        match result.as_ref() {
            Some(Ok(value)) => Ok(value.clone()),
            Some(Err((kind, message))) => {
                Err(crate::EngineError::with_kind(*kind, message.clone()))
            }
            None => Err(crate::EngineError::failure(
                "The AmpleFile tool did not complete.",
            )),
        }
    }
    pub fn harness_tool(
        &self,
        task: Uuid,
        id: Uuid,
        name: String,
        arguments: Value,
    ) -> crate::EngineResult<Value> {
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
                    return Err(missing().into());
                }
                self.computer_controls().begin(&key)?;
            }
            return self
                .computer_controls()
                .call(&key, &name, arguments)
                .map_err(Into::into);
        }
        if name == "job_start" {
            use crate::{
                EngineOperation as Op,
                job_pattern::output_pattern,
                jobs::{JobSurface, OutputWait},
            };
            let until = arguments["until"].as_str();
            let pattern = output_pattern(until)?;
            let scope = owner.connected_folder_id.as_deref();
            let start = Op::JobStart {
                task,
                command: crate::child_tools::field(&arguments, "command")?.into(),
                name: arguments["name"].as_str().map(str::to_owned),
                cwd: arguments["cwd"].as_str().map(std::path::PathBuf::from),
                timeout: arguments["timeout"].as_u64(),
                interactive: arguments["interactive"] == true,
                service: arguments["service"] == true,
            };
            let fractional_timeout = arguments["timeout"]
                .as_f64()
                .filter(|_| !arguments["timeout"].is_u64());
            let accepted = self.inner.jobs.start(
                self,
                id,
                scope,
                &start,
                JobSurface::Tool { fractional_timeout },
            )?;
            let job = crate::child_tools::field(&accepted["job"], "jobId")?.to_owned();
            let (output, matched) = self.inner.jobs.wait_output(
                self,
                scope,
                OutputWait {
                    job: &job,
                    offset: None,
                    limit: None,
                    wait: arguments["wait"].as_f64().unwrap_or(3.0),
                    pattern: pattern.as_ref(),
                    task: Some(task),
                },
            )?;
            return Ok(crate::job_tool_reply::started(
                &output,
                &arguments["wait"],
                until.is_some_and(|pattern| !pattern.is_empty()),
                matched.as_ref().map(|(line, text)| (*line, text.as_str())),
            ));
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
            "chat_children" if data.is_empty() => serde_json::to_value(
                self.direct_children(task, owner.connected_folder_id.as_deref())?,
            )?,
            "checklist" if data.len() == 1 && data.contains_key("items") => self.set_checklist(
                task,
                owner.connected_folder_id.as_deref(),
                data["items"].clone(),
            )?,
            tool if tool.starts_with("amplefile_engine_") => {
                self.thread_tool(&owner, id, tool, &arguments)?
            }
            tool if tool.starts_with("chat_") => self.chat_tool(&owner, id, tool, &arguments)?,
            _ => return Err(invalid("Unknown tool or invalid arguments for this task.").into()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_releases_large_reads_and_preserves_acknowledged_actions() {
        let image = json!({
            "content":[{"type":"image","data":"a".repeat(1024 * 1024)}],
            "structuredContent":{"stateId":"fixture-screen"},
        });
        let large_text = json!({"content":[{"type":"text","text":"a".repeat(256 * 1024)}]});
        let small_text = json!({"content":[{"type":"text","text":"No matches."}]});
        for (name, arguments, result, released) in [
            ("observe_ui", json!({}), &image, true),
            ("tool_call", json!({"name":"wait_for"}), &image, true),
            ("recall", json!({}), &large_text, true),
            ("search_ui", json!({}), &small_text, false),
            ("act_ui", json!({}), &image, false),
            ("tool_call", json!({"name":"act_ui"}), &image, false),
        ] {
            let call = Invocation {
                name: name.into(),
                argument_digest: Default::default(),
                result: Mutex::default(),
                settled: Condvar::new(),
            };
            assert_eq!(
                &call.complete(&arguments, Ok(result.clone())).unwrap(),
                result
            );
            let cached = lock(&call.result);
            if released {
                let (kind, message) = cached.as_ref().unwrap().as_ref().unwrap_err();
                assert_eq!(*kind, io::ErrorKind::AlreadyExists, "{name}");
                assert!(message.contains("Use a new call number"), "{name}");
            } else {
                assert_eq!(cached.as_ref().unwrap().as_ref().unwrap(), result, "{name}");
            }
        }
    }
}
