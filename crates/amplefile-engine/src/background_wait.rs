//! Wait registration belongs to the active provider turn. Vendor task ids
//! never resolve to another Chat or to AmpleFile's delegated requests.
use crate::{Engine, Harness, TurnRecord, invalid, lock, process::Wire};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    time::{Duration, Instant},
};

pub(super) const NAME: &str = "amplefile_engine_background_wait";
const MAX_WAIT: Duration = Duration::from_secs(30 * 60);

pub(super) fn supported(harness: Harness) -> bool {
    matches!(harness, Harness::ClaudeCode | Harness::Antigravity)
}

#[derive(Default)]
pub(super) struct Work(BTreeMap<String, bool>);

impl Work {
    fn claude(&mut self, event: &Value) {
        if event["type"] != "system" || event["parent_tool_use_id"].is_string() {
            return;
        }
        match event["subtype"].as_str() {
            Some("background_tasks_changed") => {
                if let Some(tasks) = event["tasks"].as_array() {
                    let next = tasks
                        .iter()
                        .filter(|entry| {
                            entry["task_type"] == "local_bash" && entry["parent_task_id"].is_null()
                        })
                        .filter_map(|entry| task_name(&entry["task_id"]))
                        .map(|id| (id.to_owned(), self.0.get(id).copied().unwrap_or(false)))
                        .collect();
                    self.0 = next;
                }
            }
            Some("task_started")
                if event["task_type"] == "local_bash"
                    && event["is_backgrounded"] != false
                    && event["parent_task_id"].is_null() =>
            {
                if let Some(id) = task_name(&event["task_id"]) {
                    self.0.entry(id.to_owned()).or_insert(false);
                }
            }
            Some("task_notification") => {
                if let Some(id) = task_name(&event["task_id"]) {
                    self.0.remove(id);
                }
            }
            _ => {}
        }
    }

    fn antigravity(&mut self, event: &Value) {
        let Some(id) = task_name(&event["toolCallId"]) else {
            return;
        };
        if matches!(event["status"].as_str(), Some("completed" | "failed"))
            || event["rawInput"]["IsDaemon"] == true
        {
            self.0.remove(id);
        } else if event["kind"] == "execute"
            && matches!(event["status"].as_str(), Some("pending" | "in_progress"))
        {
            self.0.entry(id.to_owned()).or_insert(true);
        }
    }
}

fn task_name(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 4096)
}

impl Engine {
    pub(super) fn background_wait(&self, owner: &TurnRecord, input: &Value) -> io::Result<Value> {
        let harness = owner.request.harness;
        if !supported(harness) {
            return Err(invalid(
                "This provider cannot mark background work as awaited.",
            ));
        }
        let waiting = input["waiting"].as_bool().unwrap_or(true);
        let ids = input["taskIds"]
            .as_array()
            .ok_or_else(|| invalid("Provide background task IDs."))?;
        let ids = ids
            .iter()
            .map(|id| task_name(id).ok_or_else(|| invalid("Provide background task IDs.")))
            .collect::<io::Result<Vec<_>>>()?;
        let mut state = lock(&self.inner.state);
        let work = &mut state
            .active
            .get_mut(&owner.request.id)
            .ok_or_else(crate::harness_tool::wrong_turn)?
            .background
            .0;
        let mut seen = BTreeSet::new();
        let mut matched = Vec::new();
        if harness == Harness::Antigravity
            && (waiting && !work.is_empty() || !waiting && work.values().any(|wait| *wait))
        {
            // Antigravity registers the command batch projected by the session,
            // as the IDs its model sees can differ from ACP tool-call IDs.
            for await_task in work.values_mut() {
                *await_task = waiting;
            }
            matched.extend(ids.iter().copied().filter(|id| seen.insert(*id)));
        } else if harness == Harness::ClaudeCode {
            for id in ids.iter().copied().filter(|id| seen.insert(*id)) {
                if let Some(await_task) = work.get_mut(id) {
                    *await_task = waiting;
                    matched.push(id);
                }
            }
        }
        if waiting && matched.is_empty() {
            return Err(invalid(
                "None of these IDs is running background work on this thread, so this request registers no wait for them. If the task already finished, read its output now. Otherwise pass the task ID of a background command or Monitor you started. Subagent, Agent tool, and Workflow runs already keep the thread working until they finish, and delegate_task IDs don't go here either.",
            ));
        }
        Ok(json!({
            "matched": matched,
            "unmatched": ids.iter().filter(|id| !matched.contains(id)).collect::<Vec<_>>(),
        }))
    }
}

pub(super) fn observe(wire: &Wire, harness: Harness, event: &Value) {
    if let Some((engine, task)) = &wire.turn
        && let Some(turn) = lock(&engine.inner.state).active.get_mut(task)
    {
        match harness {
            Harness::ClaudeCode => {
                if event["session_id"].as_str().is_none_or(|session| {
                    turn.record
                        .session_id
                        .as_deref()
                        .is_none_or(|active| session == active)
                }) {
                    turn.background.claude(event);
                }
            }
            Harness::Antigravity => turn.background.antigravity(event),
            _ => {}
        }
    }
}

fn waiting(wire: &Wire) -> bool {
    wire.turn.as_ref().is_some_and(|(engine, task)| {
        lock(&engine.inner.state)
            .active
            .get(task)
            .is_some_and(|turn| turn.background.0.values().any(|held| *held))
    })
}

/// The application has a prompt result but the vendor still owns registered
/// work. Keep reading that process until it delivers the completion or Stop.
#[derive(Default)]
pub(super) struct Drain(Option<Instant>);

impl Drain {
    pub(super) fn hold(&mut self, wire: &Wire) -> bool {
        if waiting(wire) {
            self.0.get_or_insert_with(|| Instant::now() + MAX_WAIT);
            true
        } else {
            false
        }
    }

    pub(super) fn next(
        &self,
        wire: &mut Wire,
        other: Option<Instant>,
    ) -> io::Result<Option<Value>> {
        let Some(until) = self.0 else {
            return wire.next(other).map(Some);
        };
        while waiting(wire) {
            let deadline = until.min(Instant::now() + Duration::from_millis(250));
            match wire.next(Some(deadline)) {
                Ok(event) => return Ok(Some(event)),
                Err(error) if error.kind() == io::ErrorKind::TimedOut && Instant::now() < until => {
                }
                Err(error) if error.kind() == io::ErrorKind::TimedOut => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "The harness did not report that its background work ended.",
                    ));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe
                    ) =>
                {
                    return Err(io::Error::new(
                        error.kind(),
                        "The harness disconnected before confirming that its background work ended.",
                    ));
                }
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }
}
