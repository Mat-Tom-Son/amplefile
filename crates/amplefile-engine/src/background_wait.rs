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
struct Task {
    awaited: bool,
    #[cfg(target_os = "linux")]
    process: Option<ProcessExit>,
}

impl Task {
    fn observe_process(&mut self, provider: u32, event: &Value) {
        #[cfg(target_os = "linux")]
        if self.process.is_none()
            && let Some(pid) = event.as_u64().and_then(|pid| i32::try_from(pid).ok())
        {
            self.process = ProcessExit::pin(provider, pid);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (provider, event);
    }
}

#[derive(Default)]
pub(super) struct Work(BTreeMap<String, Task>);

impl Work {
    fn claude(&mut self, provider: u32, event: &Value) {
        if event["type"] != "system" || event["parent_tool_use_id"].is_string() {
            return;
        }
        match event["subtype"].as_str() {
            Some("background_tasks_changed") => {
                if let Some(tasks) = event["tasks"].as_array() {
                    let mut next = BTreeMap::new();
                    for entry in tasks.iter().filter(|entry| claude_shell(entry)) {
                        if let Some(id) = task_name(&entry["task_id"]) {
                            let mut task = self.0.remove(id).unwrap_or_default();
                            task.observe_process(provider, &entry["pid"]);
                            next.insert(id.to_owned(), task);
                        }
                    }
                    self.0 = next;
                }
            }
            Some("task_started") if claude_shell(event) => {
                if let Some(id) = task_name(&event["task_id"]) {
                    self.0
                        .entry(id.to_owned())
                        .or_default()
                        .observe_process(provider, &event["pid"]);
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

    fn antigravity(&mut self, provider: u32, event: &Value) {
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
            self.0
                .entry(id.to_owned())
                .or_insert_with(|| Task {
                    awaited: true,
                    ..Task::default()
                })
                .observe_process(provider, &event["rawOutput"]["pid"]);
        }
    }
}

fn claude_shell(event: &Value) -> bool {
    matches!(
        event["task_type"].as_str(),
        Some("local_bash" | "local_monitor")
    ) && event["is_backgrounded"] != false
        && event["parent_task_id"].is_null()
}

#[cfg(target_os = "linux")]
struct ProcessExit(std::os::fd::OwnedFd);

#[cfg(target_os = "linux")]
impl ProcessExit {
    // Only pin a process named in a task event from the vendor transport,
    // and only while it belongs to this unreaped vendor's process group.
    fn pin(provider: u32, pid: i32) -> Option<Self> {
        use rustix::process::{Pid, PidfdFlags, pidfd_open};
        if pid <= 1 || pid as u32 == provider {
            return None;
        }
        let stat = |pid| {
            let data = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            let (_, fields) = data.rsplit_once(')')?;
            let mut fields = fields.split_whitespace();
            let parent = fields.nth(1)?.parse::<i32>().ok()?;
            let group = fields.next()?.parse::<u32>().ok()?;
            let start = fields.nth(16)?.parse::<u64>().ok()?;
            Some((parent, group, start))
        };
        let before = stat(pid)?;
        if before.1 != provider {
            return None;
        }
        let fd = pidfd_open(Pid::from_raw(pid)?, PidfdFlags::empty()).ok()?;
        let mut parent = before.0;
        for _ in 0..32 {
            if parent as u32 == provider {
                return (stat(pid)? == before).then_some(Self(fd));
            }
            if parent <= 1 {
                return None;
            }
            parent = stat(parent)?.0;
        }
        None
    }

    fn exited(&self) -> bool {
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // pidfds become readable on exit, including for an unreaped process.
        (unsafe { libc::poll(&mut poll, 1, 0) }) == 1 && poll.revents & libc::POLLIN != 0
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
            && (waiting && !work.is_empty() || !waiting && work.values().any(|task| task.awaited))
        {
            // Antigravity registers the command batch projected by the session,
            // as the IDs its model sees can differ from ACP tool-call IDs.
            for await_task in work.values_mut() {
                await_task.awaited = waiting;
            }
            matched.extend(ids.iter().copied().filter(|id| seen.insert(*id)));
        } else if harness == Harness::ClaudeCode {
            for id in ids.iter().copied().filter(|id| seen.insert(*id)) {
                if let Some(await_task) = work.get_mut(id) {
                    await_task.awaited = waiting;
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
                    turn.background.claude(wire.provider_pid(), event);
                }
            }
            Harness::Antigravity => turn.background.antigravity(wire.provider_pid(), event),
            _ => {}
        }
    }
}

fn waiting(wire: &Wire) -> bool {
    wire.turn.as_ref().is_some_and(|(engine, task)| {
        lock(&engine.inner.state)
            .active
            .get(task)
            .is_some_and(|turn| turn.background.0.values().any(|task| task.awaited))
    })
}

#[cfg(target_os = "linux")]
fn wait_for_pinned_processes(wire: &Wire, until: Instant) -> io::Result<bool> {
    let Some((engine, id)) = &wire.turn else {
        return Ok(false);
    };
    loop {
        if wire.stopped() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "The turn was stopped.",
            ));
        }
        {
            let state = lock(&engine.inner.state);
            let Some(turn) = state.active.get(id) else {
                return Ok(false);
            };
            let mut processes = turn
                .background
                .0
                .values()
                .filter(|task| task.awaited)
                .map(|task| task.process.as_ref());
            if processes.clone().any(|process| process.is_none()) {
                return Ok(false);
            }
            if processes.all(|process| process.is_some_and(ProcessExit::exited)) {
                return Ok(true);
            }
        }
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "The harness did not report that its background work ended.",
            ));
        }
        std::thread::sleep(remaining.min(Duration::from_millis(50)));
    }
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
                    #[cfg(target_os = "linux")]
                    if wait_for_pinned_processes(wire, until)? {
                        return Ok(None);
                    }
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
