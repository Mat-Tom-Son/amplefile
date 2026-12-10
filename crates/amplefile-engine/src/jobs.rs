//! A job belongs to the accepting turn. The journal is written before spawn and
//! before settling its request. Restart never dispatches a job or a model turn.
use crate::job_pattern::{Pattern, output_pattern};
use crate::{
    Engine, EngineOperation, Uuid, invalid, job_output, lock, now,
    requests::Graph,
    stamp,
    store::{self, Store},
};
use amplefile_core::RecoverPoison;
use serde_json::{Value, json};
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
const MAX_TIMER_SECONDS: f64 = i32::MAX as f64 / 1000.0;
const COMPACT_BYTES: u64 = 8 * 1024 * 1024;
const JOURNAL: &str = "jobs.jsonl";
const PREVIOUS_JOURNAL: &str = "jobs.1.jsonl";

fn open_journal(path: &Path, previous: &Path) -> io::Result<Option<File>> {
    match File::open(path) {
        Ok(file) => return Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut prior = match File::open(previous) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let dir = path
        .parent()
        .ok_or_else(|| invalid("Missing job journal directory."))?;
    let mut recovered = tempfile::NamedTempFile::new_in(dir)?;
    io::copy(&mut prior, &mut recovered)?;
    recovered.as_file().sync_all()?;
    recovered.persist(path)?;
    File::open(dir)?.sync_all()?;
    File::open(path).map(Some)
}

fn read_records(path: &Path, previous: &Path) -> io::Result<HashMap<String, Value>> {
    let Some(file) = open_journal(path, previous)? else {
        return Ok(HashMap::new());
    };
    let mut records = HashMap::new();
    for row in crate::journal::read_rows(file) {
        let row = row?;
        if row["schema"] == "amplefile.job.v1"
            && let Some(id) = row["jobId"].as_str().filter(|id| valid_id(id))
        {
            records.insert(id.to_owned(), row);
        }
    }
    Ok(records)
}

pub(super) struct OutputWait<'a> {
    pub job: &'a str,
    pub offset: Option<u64>,
    pub limit: Option<u64>,
    pub wait: f64,
    pub pattern: Option<&'a Pattern>,
    pub task: Option<Uuid>,
}

#[derive(Clone, Copy)]
pub(super) enum JobSurface {
    Cli,
    Tool { fractional_timeout: Option<f64> },
}
impl JobSurface {
    fn label(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Tool { .. } => "tool",
        }
    }
}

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
    next_compaction_at: u64,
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
        let state = State {
            records: read_records(&dir.join(JOURNAL), &dir.join(PREVIOUS_JOURNAL))?,
            ..Default::default()
        };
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
            .open(self.dir.join(JOURNAL))?;
        serde_json::to_writer(&f, v)?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        st.records.insert(id.into(), v.clone());
        self.signal(st);
        if f.metadata()
            .is_ok_and(|info| info.len() > COMPACT_BYTES.max(st.next_compaction_at))
        {
            match self.compact(st) {
                Ok(size) => {
                    // If the latest records alone exceed 8 MiB, wait for another
                    // 8 MiB of append churn before rewriting them again.
                    st.next_compaction_at = if size > COMPACT_BYTES {
                        size.saturating_add(COMPACT_BYTES)
                    } else {
                        COMPACT_BYTES
                    };
                }
                Err(error) => eprintln!("Could not compact the background job journal: {error}"),
            }
        }
        Ok(())
    }

    fn compact(&self, st: &State) -> io::Result<u64> {
        let mut rows = st.records.values().collect::<Vec<_>>();
        rows.sort_unstable_by(|a, b| {
            a["updatedAt"]
                .as_str()
                .cmp(&b["updatedAt"].as_str())
                .then_with(|| a["jobId"].as_str().cmp(&b["jobId"].as_str()))
        });
        let mut replacement = tempfile::NamedTempFile::new_in(&self.dir)?;
        {
            let mut writer = io::BufWriter::new(replacement.as_file_mut());
            for row in rows {
                serde_json::to_writer(&mut writer, row)?;
                writer.write_all(b"\n")?;
            }
            writer.flush()?;
        }
        replacement.as_file().sync_all()?;
        let size = replacement.as_file().metadata()?.len();
        let path = self.dir.join(JOURNAL);
        // Keep the live name available across both publication steps.
        let staging = tempfile::tempdir_in(&self.dir)?;
        let previous = staging.path().join(PREVIOUS_JOURNAL);
        fs::hard_link(&path, &previous)?;
        fs::rename(previous, self.dir.join(PREVIOUS_JOURNAL))?;
        replacement.persist(&path)?;
        File::open(&self.dir)?.sync_all()?;
        Ok(size)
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
    pub(super) fn wait_output(
        &self,
        engine: &Engine,
        owner: Option<&str>,
        options: OutputWait<'_>,
    ) -> io::Result<(Value, Option<(u64, String)>)> {
        let OutputWait {
            job,
            offset,
            limit,
            wait,
            pattern,
            task,
        } = options;
        if !wait.is_finite() || wait < 0.0 {
            return Err(invalid("--wait must be a number of seconds, 0 or more."));
        }
        let cancelled = task.and_then(|id| {
            lock(&engine.inner.state)
                .active
                .get(&id)
                .map(|turn| turn.cancelled.clone())
        });
        let stopped = || {
            cancelled
                .as_ref()
                .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire))
        };
        let deadline = Instant::now() + Duration::from_secs_f64(wait.min(MAX_TIMER_SECONDS));
        let dir = self.dir.join(job);
        let mut scan = job_output::Scan::default();
        loop {
            let (record, revision, parts) = {
                let state = lock(&self.state);
                let record = self.scoped(&state, job, owner)?.clone();
                let parts = pattern.map(|_| job_output::segments(&dir)).transpose()?;
                (record, state.revision, parts)
            };
            let matched = match (pattern, parts) {
                (Some(pattern), Some(parts)) => {
                    scan.find(parts, &record["output"], offset, pattern, stopped)?
                }
                _ => None,
            };
            if stopped() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "The wait was interrupted.",
                ));
            }
            if matched.is_some() || !alive(&record) || Instant::now() >= deadline {
                let view = job_output::read(&dir, &record["output"], offset, limit)?;
                if !alive(&record)
                    && let Some(task) = task
                {
                    engine.job_delivery(job, &record, task, owner)?;
                }
                return Ok((
                    json!({"job":self.record(job,owner)?,"output":view}),
                    matched,
                ));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let interval = if cancelled.is_some() {
                remaining.min(Duration::from_millis(250))
            } else {
                remaining
            };
            drop(
                self.changed
                    .wait_timeout_while(lock(&self.state), interval, |state| {
                        state.revision == revision
                    })
                    .recover_poison(),
            );
        }
    }

    pub fn operate(
        &self,
        e: &Engine,
        receipt: Uuid,
        owner: Option<&str>,
        op: EngineOperation,
    ) -> io::Result<Value> {
        match op {
            EngineOperation::JobStart { .. } => self.start(e, receipt, owner, &op, JobSurface::Cli),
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
                let seconds = wait.unwrap_or(0.0);
                let wait = if seconds.is_finite() {
                    seconds.min(600.0)
                } else {
                    seconds
                };
                let (result, _) = self.wait_output(
                    e,
                    owner,
                    OutputWait {
                        job: &job,
                        offset,
                        limit,
                        wait,
                        pattern: pattern.as_ref(),
                        task,
                    },
                )?;
                Ok(result)
            }
            EngineOperation::JobStop { job, parent } => {
                if let Some(task) = parent {
                    let turn = lock(&e.inner.graph).own(task, owner)?;
                    if self.record(&job, owner)?["conversationId"].as_str()
                        != turn.owner().conversation_id.as_deref()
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
                    .recover_poison();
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
                if self.scoped(&st, &job, owner)?["conversationId"].as_str()
                    != own.owner().conversation_id.as_deref()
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
    pub(super) fn start(
        &self,
        e: &Engine,
        receipt: Uuid,
        owner: Option<&str>,
        op: &EngineOperation,
        surface: JobSurface,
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
        let writer = lock(&e.inner.turn_writer);
        let (source, shutting_down) = {
            let actor = lock(&e.inner.state);
            let source = actor
                .active
                .get(task)
                .filter(|active| {
                    !active.cancelled.load(std::sync::atomic::Ordering::Acquire)
                        && active.record.connected_folder_id.as_deref() == owner
                })
                .map(|active| {
                    (
                        active.record.request_id.clone(),
                        active.record.request.cwd.clone(),
                        active.record.request.chat_id.clone(),
                    )
                });
            (source, actor.shutting_down)
        };
        let mut st = lock(&self.state);
        let identity = self.acts.join(receipt.to_string());
        let (claim, timeout) = match surface {
            JobSurface::Tool {
                fractional_timeout: Some(seconds),
            } => (json!([owner, op, seconds]), json!(seconds)),
            _ => (json!([owner, op]), json!(timeout)),
        };
        if identity.exists() {
            let pin: Value = serde_json::from_reader(File::open(identity)?)?;
            if pin["claim"] != claim {
                return Err(invalid("This receipt names another job."));
            }
            return Ok(json!({"job":self.scoped(&st,pin["jobId"].as_str().unwrap_or(""),owner)?}));
        }
        let (request_id, root, chat) =
            source.ok_or_else(|| invalid("A job needs its owner's active task."))?;
        use crate::limits::{COMMAND_BYTES, RUNNING_JOBS, refusal};
        if request_id.is_none() || shutting_down || st.closing {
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
        if timeout
            .as_f64()
            .is_some_and(|value| value <= 0.0 || value > MAX_TIMER_SECONDS)
        {
            return Err(invalid(
                "A background job's timeout must be a positive number of seconds.",
            ));
        }
        if command.trim().is_empty() || command.contains('\0') {
            return Err(invalid("Invalid background job command."));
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
        let cwd = root
            .join(cwd.as_deref().unwrap_or(Path::new(".")))
            .canonicalize()?;
        if !cwd.is_dir() {
            return Err(invalid("The job working folder does not exist."));
        }
        if let Some(pin) = owner
            && (e.inner.store.folder_id(&root)?.as_deref() != Some(pin)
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
            "requestId": request_id,
            "conversationId": chat,
            "name": name,
            "command": command,
            "cwd": cwd,
            "surface": surface.label(),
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
        drop(writer);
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
    pub fn writing_blocker(&self, folder: &str) -> Option<String> {
        let state = lock(&self.state);
        let (id, record) = state
            .live
            .keys()
            .filter_map(|id| state.records.get(id).map(|record| (id, record)))
            .filter(|(_, record)| record["connectedFolderId"] == folder)
            .min_by_key(|(id, _)| *id)?;
        let name = record["name"].as_str().unwrap_or("Background Job");
        Some(format!(
            "Stop or wait for the background job \"{name}\" ({id}) running in this Connected Folder first: it may still be writing here."
        ))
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
                .recover_poison(),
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
                        && r["settledAt"]
                            .as_str()
                            .and_then(time)
                            .is_some_and(|t| t <= cutoff)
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
        // A fallback to the previous generation must not resurrect expired
        // jobs. Retire its records before the live journal under the same intent.
        discard(&self.dir.join(PREVIOUS_JOURNAL), &ids, "jobId")?;
        discard(&self.dir.join(JOURNAL), &ids, "jobId")?;
        for id in &ids {
            state.records.remove(id);
        }
        remove(&path, false)?;
        File::open(&self.dir)?.sync_all()?;
        Ok(ids.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn compaction_keeps_latest_records_and_can_read_previous_generation() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let dir = fixture.path().to_owned();
        let job = "job-20261208000000-12345678";
        let mut prior = json!({
            "schema": "amplefile.job.v1",
            "jobId": job,
            "state": "running",
            "surface": "tool",
            "command": "x".repeat(512 * 1024),
        });
        let mut journal = File::create(dir.join(JOURNAL))?;
        for _ in 0..17 {
            serde_json::to_writer(&mut journal, &prior)?;
            journal.write_all(b"\n")?;
        }
        journal.sync_all()?;
        drop(journal);

        let jobs = Jobs {
            dir: dir.clone(),
            acts: dir.join("acts"),
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        };
        prior["state"] = "exited".into();
        prior["settledAt"] = "2026-12-08T00:00:00.000Z".into();
        jobs.save(&mut lock(&jobs.state), &prior)?;
        let live = dir.join(JOURNAL);
        let previous = dir.join(PREVIOUS_JOURNAL);
        assert!(fs::metadata(&live)?.len() < COMPACT_BYTES);
        assert!(fs::metadata(&previous)?.len() > COMPACT_BYTES);
        assert_eq!(read_records(&live, &previous)?[job], prior);
        fs::remove_file(&live)?;
        assert_eq!(read_records(&live, &previous)?[job], prior);
        assert!(live.is_file());
        assert_ne!(fs::metadata(&live)?.ino(), fs::metadata(&previous)?.ino());
        assert_eq!(jobs.purge(u64::MAX)?, 1);
        assert!(!read_records(&live, &previous)?.contains_key(job));
        fs::remove_file(&live)?;
        assert!(!read_records(&live, &previous)?.contains_key(job));
        Ok(())
    }
}
