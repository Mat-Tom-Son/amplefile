//! A job belongs to the accepting turn. The journal is written before spawn and
//! before settling its request. Restart never dispatches a job or a model turn.
use crate::{
    Engine, EngineOperation, Uuid, invalid, job_output, lock, now,
    requests::Graph,
    stamp,
    store::{self, Store},
};
use serde_json::{Value, json};
pub(super) fn output_pattern(until: Option<&str>) -> io::Result<Option<regex::Regex>> {
    until
        .filter(|pattern| !pattern.is_empty())
        .map(|pattern| {
            if pattern.len() > 4096 {
                return Err(invalid("The output pattern exceeds 4 KiB."));
            }
            regex::Regex::new(pattern)
                .map_err(|error| invalid(format!("until is not a usable pattern: {error}")))
        })
        .transpose()
}
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};
#[path = "job_process.rs"]
mod process;
fn alive(v: &Value) -> bool {
    matches!(v["state"].as_str(), Some("running" | "accepted"))
}
pub(crate) fn valid_id(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 27
        && &b[..4] == b"job-"
        && b[4..18].iter().all(u8::is_ascii_digit)
        && b[18] == b'-'
        && b[19..].iter().all(u8::is_ascii_hexdigit)
}
struct Live {
    stop: Option<(&'static str, Instant)>,
    input: Option<File>,
}
#[derive(Default)]
struct State {
    records: HashMap<String, Value>,
    live: HashMap<String, Live>,
    closing: bool,
    revision: u64,
}
pub(crate) struct Jobs {
    dir: PathBuf,
    acts: PathBuf,
    state: Mutex<State>,
    changed: Condvar,
}
impl Jobs {
    pub fn open(store: &Store, graph: &mut Graph) -> io::Result<Self> {
        let dir = store.base.join("jobs");
        let acts = store.root.join("job-acts");
        for d in [&dir, &acts] {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(d)?;
        }
        let mut state = State::default();
        let path = dir.join("jobs.jsonl");
        if path.exists() {
            for row in crate::journal::read_rows(File::open(path)?) {
                let v = row?;
                if v["schema"] == "amplefile.job.v1"
                    && let Some(id) = v["jobId"].as_str().filter(|id| valid_id(id))
                {
                    state.records.insert(id.to_owned(), v);
                }
            }
        }
        let s = Self {
            dir,
            acts,
            state: Mutex::new(state),
            changed: Condvar::new(),
        };
        let mut state = lock(&s.state);
        for mut v in state
            .records
            .values()
            .filter(|r| alive(r))
            .cloned()
            .collect::<Vec<_>>()
        {
            process::recover(&v);
            let at = stamp(now());
            v["state"] = "interrupted".into();
            v["updatedAt"] = json!(at);
            v["endedAt"] = json!(at);
            v["settledAt"] = json!(at);
            v["error"] = "AmpleFile exited before the job settled.".into();
            s.save(&mut state, &v)?;
        }
        for v in state.records.values() {
            graph.job(v, true)?;
        }
        drop(state);
        Ok(s)
    }
    fn save(&self, st: &mut State, v: &Value) -> io::Result<()> {
        let id = v["jobId"]
            .as_str()
            .ok_or_else(|| invalid("Missing job id."))?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(self.dir.join("jobs.jsonl"))?;
        serde_json::to_writer(&f, v)?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        st.records.insert(id.into(), v.clone());
        self.signal(st);
        Ok(())
    }
    fn signal(&self, st: &mut State) {
        st.revision = st.revision.wrapping_add(1);
        self.changed.notify_all();
    }
    fn scoped<'a>(&self, st: &'a State, id: &str, owner: Option<&str>) -> io::Result<&'a Value> {
        st.records
            .get(id)
            .filter(|r| r["connectedFolderId"].as_str() == owner)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "This job is not on record in this scope.",
                )
            })
    }
    fn record(&self, id: &str, owner: Option<&str>) -> io::Result<Value> {
        Ok(self.scoped(&lock(&self.state), id, owner)?.clone())
    }
    pub(crate) fn tool_list(&self, owner: Option<&str>, chat: &str) -> Value {
        let state = lock(&self.state);
        let mut jobs: Vec<_> = state
            .records
            .values()
            .filter(|job| {
                job["connectedFolderId"].as_str() == owner
                    && (job["conversationId"] == chat || owner.is_some() && alive(job))
            })
            .collect();
        jobs.sort_by(|a, b| b["createdAt"].as_str().cmp(&a["createdAt"].as_str()));
        json!({"jobs":jobs})
    }
    pub fn operate(
        &self,
        e: &Engine,
        receipt: Uuid,
        owner: Option<&str>,
        op: EngineOperation,
    ) -> io::Result<Value> {
        match op {
            EngineOperation::JobStart { .. } => self.start(e, receipt, owner, &op),
            EngineOperation::Jobs {
                conversation,
                running,
            } => {
                let st = lock(&self.state);
                let mut rows = st
                    .records
                    .values()
                    .filter(|r| {
                        r["connectedFolderId"].as_str() == owner
                            && conversation
                                .as_ref()
                                .is_none_or(|c| r["conversationId"] == c.as_str())
                            && (!running || alive(r))
                    })
                    .collect::<Vec<_>>();
                rows.sort_by(|a, b| b["createdAt"].as_str().cmp(&a["createdAt"].as_str()));
                Ok(json!({"jobs":rows}))
            }
            EngineOperation::JobShow { job } => Ok(json!({"job":self.record(&job,owner)?})),
            EngineOperation::JobOutput {
                job,
                offset,
                limit,
                wait,
                until,
                task,
            } => {
                if let Some(actor) = task {
                    let turn = e.tool_owner(actor)?;
                    if turn.connected_folder_id.as_deref() != owner
                        || self.record(&job, owner)?["conversationId"] != turn.request.chat_id
                    {
                        return Err(crate::requests::missing());
                    }
                }
                let pattern = output_pattern(until.as_deref())?;
                let deadline = Instant::now() + Duration::from_secs(wait.unwrap_or(0).min(600));
                loop {
                    let (r, revision) = {
                        let st = lock(&self.state);
                        (self.scoped(&st, &job, owner)?.clone(), st.revision)
                    };
                    let view = job_output::read(&self.dir.join(&job), &r["output"], offset, limit)?;
                    if !alive(&r)
                        || Instant::now() >= deadline
                        || pattern.as_ref().is_some_and(|p| {
                            view["content"]
                                .as_str()
                                .unwrap_or("")
                                .lines()
                                .any(|line| p.is_match(line))
                        })
                    {
                        if !alive(&r)
                            && let Some(task) = task
                        {
                            e.job_delivery(&job, &r, task, owner)?;
                        }
                        return Ok(json!({"job":self.record(&job,owner)?,"output":view}));
                    }
                    let _guard = self
                        .changed
                        .wait_timeout_while(
                            lock(&self.state),
                            deadline.saturating_duration_since(Instant::now()),
                            |s| s.revision == revision,
                        )
                        .unwrap_or_else(|p| p.into_inner());
                }
            }
            EngineOperation::JobStop { job, parent } => {
                if let Some(task) = parent {
                    let turn = lock(&e.inner.graph).own(task, owner)?;
                    if self.record(&job, owner)?["conversationId"]
                        != turn["owner"]["conversationId"]
                    {
                        return Err(invalid("The job belongs to another Chat."));
                    }
                }

                let mut st = lock(&self.state);
                self.scoped(&st, &job, owner)?;
                if let Some(l) = st.live.get_mut(&job) {
                    l.stop.get_or_insert(("cli", Instant::now()));
                }
                let st = self
                    .changed
                    .wait_while(st, |s| s.live.contains_key(&job))
                    .unwrap_or_else(|p| p.into_inner());
                Ok(json!({"job":self.scoped(&st,&job,owner)?}))
            }
            EngineOperation::JobInput {
                job,
                text,
                eof,
                task,
            } => {
                if text.len() > 64 * 1024 {
                    return Err(invalid("Interactive input cannot exceed 64 KiB."));
                }
                let own = lock(&e.inner.graph).own(task, owner)?;
                let mut st = lock(&self.state);
                if self.scoped(&st, &job, owner)?["conversationId"]
                    != own["owner"]["conversationId"]
                {
                    return Err(invalid("Only this job's Chat can send terminal input."));
                }
                let input = st
                    .live
                    .get_mut(&job)
                    .and_then(|l| l.input.as_mut())
                    .ok_or_else(|| invalid("This job has no interactive terminal."))?;
                input.write_all(text.as_bytes())?;
                if eof {
                    input.write_all(&[4])?;
                }
                Ok(json!({"job":st.records[&job]}))
            }
            _ => Err(invalid("Unknown job operation.")),
        }
    }
    fn start(
        &self,
        e: &Engine,
        receipt: Uuid,
        owner: Option<&str>,
        op: &EngineOperation,
    ) -> io::Result<Value> {
        let EngineOperation::JobStart {
            task,
            command,
            name,
            cwd,
            timeout,
            interactive,
            service,
        } = op
        else {
            unreachable!()
        };
        let actor = lock(&e.inner.state);
        let mut st = lock(&self.state);
        let identity = self.acts.join(receipt.to_string());
        let claim = json!([owner, op]);
        if identity.exists() {
            let pin: Value = serde_json::from_reader(File::open(identity)?)?;
            if pin["claim"] != claim {
                return Err(invalid("This receipt names another job."));
            }
            return Ok(json!({"job":self.scoped(&st,pin["jobId"].as_str().unwrap_or(""),owner)?}));
        }
        let source = actor
            .active
            .get(task)
            .filter(|active| {
                !active.cancelled.load(std::sync::atomic::Ordering::Acquire)
                    && active.record.connected_folder_id.as_deref() == owner
            })
            .ok_or_else(|| invalid("A job needs its owner's active task."))?;
        use crate::limits::{COMMAND_BYTES, RUNNING_JOBS, refusal};
        if source.record.request_id.is_none() || actor.shutting_down || st.closing {
            return Err(invalid("A background job cannot be started now."));
        }
        if st.live.len() >= RUNNING_JOBS {
            return Err(refusal(format!(
                "{RUNNING_JOBS} background jobs are already running on this computer, the most AmpleFile runs at once. Stop one or wait for one to finish."
            )));
        }
        if command.len() > COMMAND_BYTES {
            return Err(refusal(format!(
                "A background job's command can be at most {} KiB; this one is {} KiB.",
                COMMAND_BYTES / 1024,
                command.len().div_ceil(1024)
            )));
        }
        if command.trim().is_empty() || command.contains('\0') || timeout == &Some(0) {
            return Err(invalid("Invalid background job command or timeout."));
        }
        let name = name.clone().unwrap_or_else(|| {
            command
                .split_whitespace()
                .take(8)
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(80)
                .collect()
        });
        if name.trim().is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
            return Err(invalid("Invalid background job name."));
        }
        let root = &source.record.request.cwd;
        let cwd = root
            .join(cwd.as_deref().unwrap_or(Path::new(".")))
            .canonicalize()?;
        if !cwd.is_dir() {
            return Err(invalid("The job working folder does not exist."));
        }
        if let Some(pin) = owner
            && (e.inner.store.folder_id(root)?.as_deref() != Some(pin)
                || amplefile_core::Registry::load(&e.inner.store.base)?
                    .context(&cwd)
                    .is_none_or(|c| c.id != pin))
        {
            return Err(invalid(
                "The job working folder belongs to another Connected Folder.",
            ));
        }
        let at = stamp(now());
        let suffix = Uuid::new_v4().simple().to_string();
        let id = format!(
            "job-{}-{}",
            at.chars()
                .filter(char::is_ascii_digit)
                .take(14)
                .collect::<String>(),
            &suffix[..8]
        );
        let mut r = json!({
            "schema": "amplefile.job.v1",
            "jobId": id,
            "taskId": task,
            "requestId": source.record.request_id,
            "conversationId": source.record.request.chat_id,
            "name": name,
            "command": command,
            "cwd": cwd,
            "surface": "cli",
            "state": "accepted",
            "createdAt": at,
            "updatedAt": at,
            "startedAt": null,
            "endedAt": null,
            "settledAt": null,
            "pid": null,
            "processStartedAt": null,
            "timeoutSeconds": timeout,
            "exitCode": null,
            "signal": null,
            "stoppedBy": null,
            "error": null,
            "output": {
                "bytes": 0,
                "lines": 0,
                "droppedBytes": 0,
                "droppedLines": 0
            },
            "history": null,
            "delivery": null
        });
        if let Some(owner) = owner {
            r["connectedFolderId"] = json!(owner);
        }
        if *interactive {
            r["interactive"] = true.into();
        }
        if *service {
            r["service"] = true.into();
        }
        store::atomic(
            &identity,
            &serde_json::to_vec(&json!({"claim":claim,"jobId":id}))?,
        )?;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(self.dir.join(&id))?;
        self.save(&mut st, &r)?;
        lock(&e.inner.graph).job(&r, false)?;
        st.live.insert(
            id.clone(),
            Live {
                stop: None,
                input: None,
            },
        );
        drop(st);
        drop(actor);
        let engine = e.clone();
        let accepted = r.clone();
        let running_id = id.clone();
        let result = e.spawn_work("amplefile-job".into(), move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                process::run(&engine, &accepted)
            }))
            .unwrap_or_else(|_| Err(io::Error::other("The job supervisor exited unexpectedly.")));
            engine.inner.jobs.finish(&engine, &running_id, outcome);
        });
        if let Err(e2) = result {
            self.finish(e, &id, Err(e2));
        }
        Ok(json!({"job":self.record(&id,owner)?}))
    }
    pub fn cancel_tasks(&self, tasks: &[Uuid], cause: &'static str) {
        let mut st = lock(&self.state);
        let ids = st
            .records
            .iter()
            .filter(|(_, r)| tasks.iter().any(|task| r["taskId"] == task.to_string()))
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            if let Some(l) = st.live.get_mut(&id) {
                l.stop.get_or_insert((cause, Instant::now()));
            }
        }
    }
    pub fn busy_folder(&self, folder: &str) -> bool {
        let st = lock(&self.state);
        st.live.keys().any(|id| {
            st.records
                .get(id)
                .is_some_and(|v| v["connectedFolderId"] == folder)
        })
    }
    pub fn close(&self) {
        let mut st = lock(&self.state);
        st.closing = true;
        for l in st.live.values_mut() {
            l.stop.get_or_insert(("quit", Instant::now()));
        }
        drop(
            self.changed
                .wait_while(st, |s| !s.live.is_empty())
                .unwrap_or_else(|p| p.into_inner()),
        );
    }
    fn finish(&self, e: &Engine, id: &str, outcome: io::Result<(std::process::ExitStatus, Value)>) {
        use std::os::unix::process::ExitStatusExt;
        let mut r = {
            let st = lock(&self.state);
            let mut r = st.records[id].clone();
            let stop = st.live.get(id).and_then(|l| l.stop).map(|s| s.0);
            r["stoppedBy"] = json!(stop);
            r["endedAt"] = stamp(now()).into();
            match outcome {
                Ok((status, counts)) => {
                    r["output"] = counts;
                    r["exitCode"] = json!(status.code());
                    r["signal"] = json!(status.signal().map(process::signal_name));
                    r["state"] = json!(match stop {
                        Some("timeout") => "timed_out",
                        Some(_) => "stopped",
                        None => "exited",
                    });
                }
                Err(err) => {
                    r["state"] = "failed".into();
                    r["error"] = err
                        .to_string()
                        .chars()
                        .take(2048)
                        .collect::<String>()
                        .into();
                }
            }
            r
        };
        r["history"] = self.history(e, &r);
        let at = stamp(now());
        r["settledAt"] = json!(at);
        r["updatedAt"] = json!(at);
        {
            let mut st = lock(&self.state);
            if let Err(err) = self.save(&mut st, &r) {
                r["state"] = "failed".into();
                r["error"] = json!(err.to_string());
                st.records.insert(id.into(), r.clone());
            }
        }
        let settled = lock(&e.inner.graph).job(&r, false).is_ok();
        {
            let mut st = lock(&self.state);
            st.live.remove(id);
            self.signal(&mut st);
        }
        if settled
            && r["service"] != true
            && let Some(task) = r["taskId"].as_str().and_then(|t| t.parse().ok())
        {
            e.follow(task);
        }
    }
    fn history(&self, e: &Engine, r: &Value) -> Value {
        let Some(owner) = r["connectedFolderId"].as_str() else {
            return json!({"status":"not_applicable","reason":"The AmpleFile Agent has no Connected Folder History."});
        };
        if r["startedAt"].is_null() {
            return json!({"status":"not_applicable","reason":"The command did not start."});
        }
        let result = (|| -> io::Result<_> {
            let reg = amplefile_core::Registry::load(&e.inner.store.base)?;
            let f = reg.select(owner)?;
            let snap = amplefile_core::save_checkpoint(
                &e.inner.store.base,
                f,
                Some("After background job"),
            )?;
            let skipped = amplefile_core::checkpoint_skipped_reasons(
                &e.inner.store.base,
                f,
                &snap.checkpoint.checkpoint_id,
            )?;
            Ok(json!({
                "status": "captured",
                "checkpointId": snap.checkpoint.checkpoint_id,
                "fileCount": snap.checkpoint.file_count,
                "skippedFileCount": skipped.values().sum::<usize>(),
                "skippedByReason": skipped
            }))
        })();
        result.unwrap_or_else(|err| json!({"status":"unavailable","reason":err.to_string()}))
    }
    pub fn delivered(&self, id: &str, task: Uuid, by: &str) -> io::Result<()> {
        let mut s = lock(&self.state);
        let Some(mut r) = s.records.get(id).cloned() else {
            return Ok(());
        };
        if r["delivery"].is_null() {
            r["delivery"] = json!({"at":stamp(now()),"by":by,"taskId":task});
            self.save(&mut s, &r)?;
        }
        Ok(())
    }
}
impl Jobs {
    pub fn purge(&self, cutoff: u64) -> io::Result<usize> {
        use crate::retention::{discard, remove, time};
        use std::collections::BTreeSet;
        let mut state = lock(&self.state);
        let path = self.acts.with_file_name("job-purge.json");
        let ids: BTreeSet<String> = if path.try_exists()? {
            serde_json::from_reader(File::open(&path)?)?
        } else {
            let ids = state
                .records
                .iter()
                .filter(|(id, r)| {
                    !state.live.contains_key(*id)
                        && matches!(
                            r["state"].as_str(),
                            Some("exited" | "failed" | "interrupted" | "stopped" | "timed_out")
                        )
                        && time(&r["settledAt"]).is_some_and(|t| t <= cutoff)
                })
                .map(|(id, _)| id.clone())
                .collect::<BTreeSet<_>>();
            if ids.is_empty() {
                return Ok(0);
            }
            store::atomic(&path, &serde_json::to_vec(&ids)?)?;
            ids
        };
        if ids.iter().any(|id| !valid_id(id)) {
            return Err(invalid("Invalid retained job identity."));
        }
        for id in &ids {
            remove(&self.dir.join(id), true)?;
        }
        discard(&self.dir.join("jobs.jsonl"), &ids, "jobId")?;
        for id in &ids {
            state.records.remove(id);
        }
        remove(&path, false)?;
        File::open(&self.dir)?.sync_all()?;
        Ok(ids.len())
    }
}
