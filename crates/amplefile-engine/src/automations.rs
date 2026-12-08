//! A declaration grants exactly the digest recorded by enable. Each hop takes a
//! receipt before its effect; interrupted runs can only be started again by a
//! new act. Folder, Chat and History work uses the same domain services as CLI.
use crate::{
    Engine, Harness, ModelChoice, TurnRequest, Uuid,
    automation_declaration::{check_at_horizon, digest, field, normalize, normalize_stored},
    automation_watch::{self, Snapshot},
    invalid, lock, now, store,
};
use amplefile_core::{ConnectedFolder, Registry};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[path = "automation_observation.rs"]
mod observation;
#[path = "automation_schedule.rs"]
mod schedule;

#[path = "automation_receipt.rs"]
mod receipt;

#[path = "automation_queue.rs"]
mod queue;

#[path = "automation_views.rs"]
mod views;

#[path = "automation_provenance.rs"]
pub(crate) mod provenance;

#[path = "automation_recovery.rs"]
mod recovery;

#[path = "automation_snapshot.rs"]
mod saved_snapshot;

#[path = "automation_store.rs"]
mod authority;

#[cfg(test)]
#[path = "automation_watch_contract.rs"]
mod watch_contract;

fn stamp(ms: u64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms as i64)
        .unwrap_or(DateTime::UNIX_EPOCH)
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}
fn at_occurrence(id: &str, sum: &str, slot: &str, run: &str, ms: u64) -> Value {
    use sha2::{Digest, Sha256};
    let hash = format!("{:x}", Sha256::digest(format!("{id}\0{sum}\0{slot}")));
    json!({"occurrenceId":format!("at-{}",&hash[..32]),"slotAt":slot,"consumedAt":stamp(ms),"runId":run})
}
pub(crate) fn millis(v: &Value) -> Option<u64> {
    DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()?
        .timestamp_millis()
        .try_into()
        .ok()
}
fn not_found() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "Automation or run not found.")
}
fn record<'a>(file: &'a Value, id: &str) -> io::Result<&'a Value> {
    file["automations"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["declaration"]["id"] == id))
        .ok_or_else(not_found)
}
fn record_mut<'a>(file: &'a mut Value, id: &str) -> io::Result<&'a mut Value> {
    file["automations"]
        .as_array_mut()
        .and_then(|rows| rows.iter_mut().find(|r| r["declaration"]["id"] == id))
        .ok_or_else(not_found)
}
fn referenced(v: &Value) -> BTreeSet<&str> {
    v["trigger"]["connectedFolder"]
        .as_str()
        .into_iter()
        .chain(v["steps"].as_array().into_iter().flatten().flat_map(|s| {
            [
                "connectedFolder",
                "fromConnectedFolder",
                "toConnectedFolder",
            ]
            .into_iter()
            .filter_map(|k| s[k].as_str())
        }))
        .collect()
}
struct Active {
    automation: String,
    folders: BTreeSet<String>,
    cancel: Arc<AtomicBool>,
    turn: Option<Uuid>,
    interrupted: bool,
    stopped_tasks: BTreeSet<Uuid>,
}
struct ChatCheckpoints {
    folder: ConnectedFolder,
    pair: Option<(String, String)>,
}
#[derive(Default)]
struct Watch {
    baseline: Option<Snapshot>,
    // An in-flight sample keeps this identity even if a watch with the same
    // id is removed and recreated. Admissions leave the baseline intact.
    observation_revision: Arc<()>,
    pending: BTreeSet<String>,
    due: u64,
    last_run: u64,
    working: bool,
    followup: bool,
    owed_followup: bool,
    owed_catchup: Option<String>,
    gap: Option<&'static str>,
    last_observed: Option<u64>,
    last_catch_up: Option<u64>,
    error: Option<String>,
    suppressed: HashSet<provenance::FileId>,
    vacated: HashSet<provenance::FileId>,
}
impl Watch {
    fn begin_gap(&mut self, reason: &'static str, catch_up: bool) {
        self.observation_revision = Arc::default();
        self.gap = Some(reason);
        if !catch_up || self.working {
            self.baseline = None;
        }
        if !catch_up {
            self.pending.clear();
            self.owed_catchup = None;
            self.owed_followup = false;
        }
        self.working = false;
        self.followup = false;
        self.suppressed.clear();
        self.vacated.clear();
    }
}
struct State {
    file: Value,
    active: HashMap<String, Active>,
    queued: VecDeque<queue::Admission>,
    removing: HashSet<String>,
    watch: HashMap<String, Watch>,
    watch_epoch: u64,
    suspended_ms: Option<u64>,
    suspended: bool,
    missed_through: u64,
    quitting: bool,
}
#[path = "automation_history.rs"]
mod history;
const RECENT_RUNS: usize = 500;

#[derive(Default)]
struct RunIndex {
    // Only executing runs and the latest terminal runs. Waiting admissions
    // already belong to State::queued and have a durable receipt.
    records: HashMap<String, Value>,
    recent: VecDeque<String>,
}

impl RunIndex {
    fn record(&mut self, id: &str, row: Value) {
        if row["outcome"] == "queued" {
            return;
        }
        self.recent.retain(|previous| previous != id);
        if row["outcome"] != "accepted" {
            self.recent.push_back(id.into());
            if self.recent.len() > RECENT_RUNS
                && let Some(evicted) = self.recent.pop_front()
            {
                self.records.remove(&evicted);
            }
        }
        self.records.insert(id.into(), row);
    }
}

struct Inner {
    capacity: usize,
    history: Mutex<history::Cache>,
    journal: RwLock<receipt::Journal>,
    root: PathBuf,
    damage_reason: Option<String>,
    engine: Engine,
    state: Mutex<State>,
    drained: Condvar,
    runs: Mutex<RunIndex>,
}
#[derive(Clone)]
pub struct Automations {
    inner: Arc<Inner>,
}
impl Automations {
    pub fn open(root: impl AsRef<Path>, engine: Engine) -> io::Result<Self> {
        Self::open_with_capacity(root, engine, crate::limits::RUNNING_AUTOMATIONS)
    }

    fn open_with_capacity(
        root: impl AsRef<Path>,
        engine: Engine,
        capacity: usize,
    ) -> io::Result<Self> {
        let root = root.as_ref().canonicalize()?;
        let (file, damage_reason) = authority::load(&root.join("automations/automations.json"));
        let svc = Self {
            inner: Arc::new(Inner {
                capacity,
                root,
                damage_reason,
                engine,
                state: Mutex::new(State {
                    file,
                    active: HashMap::new(),
                    queued: VecDeque::new(),
                    removing: HashSet::new(),
                    watch: HashMap::new(),
                    watch_epoch: 0,
                    suspended_ms: suspend_offset(),
                    suspended: false,
                    missed_through: now(),
                    quitting: false,
                }),
                drained: Condvar::new(),
                runs: Mutex::default(),
                history: Mutex::default(),
                journal: RwLock::default(),
            }),
        };
        if svc.inner.damage_reason.is_some() {
            return Ok(svc);
        }
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(svc.inner.root.join("automations/folder-snapshots"))?;
        let mut unfinished = BTreeMap::new();
        let mut missed_once = BTreeMap::new();
        svc.visit_receipts(None, |r| {
            if r["scope"] == "automation"
                && r["outcome"] == "completed"
                && let Some(id) = r["runId"].as_str()
            {
                missed_once.remove(id);
            }
            if r["scope"] == "run"
                && let Some(id) = r["runId"].as_str()
            {
                if matches!(r["outcome"].as_str(), Some("accepted" | "queued")) {
                    unfinished.insert(id.to_owned(), r);
                } else {
                    unfinished.remove(id);
                    if r["outcome"] == "skipped" && r["occurrenceId"].is_string() {
                        missed_once.insert(id.to_owned(), r);
                    }
                }
            }
        })?;
        svc.recover_interrupted_runs(unfinished)?;
        for run in missed_once.into_values() {
            svc.finish_skipped_once(&mut lock(&svc.inner.state), &run)?;
        }
        // Recovery has settled the old admissions in the journal. Status
        // opens with only the runs admitted by this Engine session.
        *lock(&svc.inner.runs) = RunIndex::default();
        svc.attach_observer();
        Ok(svc)
    }
    fn recover_interrupted_runs(&self, unfinished: BTreeMap<String, Value>) -> io::Result<()> {
        let mut state = lock(&self.inner.state);
        for mut run in unfinished.into_values() {
            if run["outcome"] == "queued" {
                run["outcome"] = "skipped".into();
                run["detail"] = "AmpleFile exited before this queued run could start.".into();
                self.append(run)?;
                continue;
            }
            // The accepted receipt is durable before the schedule claim. Consume
            // that slot before recording interruption so it can never be replayed.
            if let Some(id) = run["automationId"].as_str()
                && record(&state.file, id)
                    .is_ok_and(|row| row["health"] == "enabled" && row["digest"] == run["digest"])
            {
                self.claim_slot(&mut state, id, &run)?;
            }
            run["outcome"] = "interrupted".into();
            run["detail"] = "AmpleFile exited before this run settled.".into();
            self.append(run)?;
        }
        let mut changed = false;
        for row in state.file["automations"]
            .as_array_mut()
            .into_iter()
            .flatten()
        {
            if let Some(occurrence) = row.get_mut("atOccurrence")
                && occurrence["finishedAt"].is_null()
                && let Some(id) = occurrence["runId"].as_str()
                && let Ok(run) = self.run_status(id)
                && run["outcome"] != "accepted"
            {
                occurrence["finishedAt"] = run["at"].clone();
                changed = true;
            }
        }
        if changed {
            self.save(&state.file)?;
        }
        Ok(())
    }
    fn ensure_operational(&self) -> io::Result<()> {
        if let Some(reason) = &self.inner.damage_reason {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                format!(
                    "AmpleFile disabled automations: {reason} Nothing is guessed from damaged authority state."
                ),
            ));
        }
        Ok(())
    }
    pub fn declaration(document: Value) -> io::Result<Value> {
        let declaration = normalize(document)?;
        Ok(json!({"digest":digest(&declaration)?,"declaration":declaration}))
    }
    /// Settings previews normalized documents without granting authority.
    pub fn review_declaration(root: &Path, declaration: &Value) -> io::Result<()> {
        check_at_horizon(&declaration["trigger"], now())?;
        let registry = Registry::load(root)?;
        for id in referenced(declaration) {
            if !registry.folders().iter().any(|folder| folder.id == id) {
                return Err(invalid(format!(
                    "The Automation references a Connected Folder that is not registered on this machine ({id})."
                )));
            }
        }
        Ok(())
    }
    fn save(&self, file: &Value) -> io::Result<()> {
        self.ensure_operational()?;
        store::atomic(
            &self.inner.root.join("automations/automations.json"),
            &serde_json::to_vec_pretty(file)?,
        )
    }
    fn append(&self, mut r: Value) -> io::Result<Value> {
        let mut journal = self
            .inner
            .journal
            .write()
            .unwrap_or_else(|error| error.into_inner());
        r["v"] = 1.into();
        r["at"] = stamp(now()).into();
        let path = self.inner.root.join("automations/receipts.jsonl");
        let mut f = journal.prepare(&path)?;
        let mut bytes = serde_json::to_vec(&r)?;
        bytes.push(b'\n');
        f.write_all(&bytes)?;
        f.sync_all()?;
        File::open(self.inner.root.join("automations"))?.sync_all()?;
        journal.appended(&f, &r);
        if r["scope"] == "run"
            && let Some(id) = r["runId"].as_str()
        {
            lock(&self.inner.runs).record(id, r.clone());
        }
        Ok(r)
    }
    fn visit_receipts(&self, id: Option<&str>, mut visit: impl FnMut(Value)) -> io::Result<usize> {
        let _journal = self
            .inner
            .journal
            .read()
            .unwrap_or_else(|error| error.into_inner());
        let mut damaged = 0;
        for name in ["receipts.1.jsonl", "receipts.jsonl"] {
            let file = match File::open(self.inner.root.join("automations").join(name)) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            file.lock_shared()?;
            for line in BufReader::new(file).split(b'\n') {
                let bytes = line?;
                if bytes.iter().all(u8::is_ascii_whitespace) {
                    continue;
                }
                let Ok(row) = serde_json::from_slice::<Value>(&bytes) else {
                    damaged += 1;
                    continue;
                };
                if millis(&row["at"]).is_none()
                    || !matches!(row["scope"].as_str(), Some("automation" | "run" | "hop"))
                    || !["automationId", "outcome"]
                        .iter()
                        .all(|k| receipt::text(&row[k]).is_some())
                {
                    damaged += 1;
                    continue;
                }
                if id.is_none_or(|id| row["automationId"] == id) {
                    visit(row);
                }
            }
        }
        Ok(damaged)
    }
    pub fn receipts(&self, id: Option<&str>) -> io::Result<Vec<Value>> {
        let mut rows = Vec::new();
        self.visit_receipts(id, |row| rows.push(row))?;
        Ok(rows)
    }
    pub fn receipt_projection(&self, id: Option<&str>) -> io::Result<Value> {
        const MAX: usize = 500;
        let mut rows = std::collections::VecDeque::with_capacity(MAX);
        let mut truncated = false;
        let damaged = self.visit_receipts(id, |row| {
            if rows.len() == MAX {
                rows.pop_front();
                truncated = true;
            }
            rows.push_back(receipt::project(&row));
        })?;
        Ok(
            json!({
                "receipts": rows.into_iter().rev().collect::<Vec<_>>(),
                "truncated": truncated,
                "damagedLineCount": damaged
            }),
        )
    }
    pub fn list(&self) -> io::Result<Vec<Value>> {
        self.ensure_operational()?;
        Ok(lock(&self.inner.state).file["automations"]
            .as_array()
            .ok_or_else(|| invalid("Invalid Automation registry."))?
            .clone())
    }
    pub fn show(&self, id: &str) -> io::Result<Value> {
        self.ensure_operational()?;
        Ok(record(&lock(&self.inner.state).file, id)?.clone())
    }
    fn folder(&self, id: &str) -> io::Result<ConnectedFolder> {
        let registry = Registry::load(&self.inner.root)?;
        let f = registry.select(id)?;
        let _ = Registry::repair_identity(&self.inner.root, f);
        if f.id != id || amplefile_core::read_identity(&f.root)?.is_none_or(|m| m.id != f.id) {
            return Err(invalid(
                "The declared Connected Folder identity has changed.",
            ));
        }
        Ok(f.clone())
    }
    fn check_targets(&self, v: &Value) -> io::Result<()> {
        for id in referenced(v) {
            self.folder(id)?;
        }
        let tr = &v["trigger"];
        if tr["kind"] == "files-changed" {
            automation_watch::snapshot(
                &self.inner.root,
                &self.folder(field(tr, "connectedFolder")?)?,
                &tr["watch"],
            )?;
        }
        Ok(())
    }
    pub(super) fn pinned_models(declaration: &Value) -> impl Iterator<Item = (&Value, &Value)> {
        declaration["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|step| step.get("model").map(|model| (step, model)))
    }
    fn preflight_models(&self, declaration: &Value) -> io::Result<()> {
        if Self::pinned_models(declaration).next().is_none() {
            return Ok(());
        }
        Self::check_models(declaration, &self.inner.engine.model_catalog(false))
    }
    pub(super) fn check_models(
        declaration: &Value,
        catalog: &[crate::HarnessModels],
    ) -> io::Result<()> {
        for (step, model) in Self::pinned_models(declaration) {
            let provider = field(model, "provider")?;
            let harness: Harness = provider.parse()?;
            let id = field(model, "id")?;
            let problem = catalog
                .iter()
                .find(|row| row.status.harness == harness)
                .and_then(|row| {
                    row.models
                        .iter()
                        .find(|model| {
                            model.id == id || model.aliases.iter().any(|alias| alias == id)
                        })
                        .map(|model| (row, model))
                });
            let detail = match problem {
                Some((row, _)) if row.ready() => continue,
                Some((_, model)) => format!(
                    "{} needs {} ready in Settings → AI Providers first.",
                    model.name,
                    harness.label()
                ),
                None => format!(
                    "AmpleFile does not know the model {id} from {provider}. Choose one Settings → AI Models lists."
                ),
            };
            return Err(invalid(format!(
                "Choose a Model. Step \"{}\": {detail}",
                field(step, "id")?
            )));
        }
        Ok(())
    }
    pub fn enable(
        &self,
        receipt: Uuid,
        surface: &str,
        document: Value,
        expected_digest: &str,
    ) -> io::Result<Value> {
        self.ensure_operational()?;
        let v = normalize(document)?;
        let sum = digest(&v)?;
        if sum != expected_digest {
            return Err(invalid("Automation declaration digest changed."));
        }
        self.check_targets(&v)?;
        self.preflight_models(&v)?;
        let id = field(&v, "id")?;
        let mut state = lock(&self.inner.state);
        Self::check_removing(&state, &v)?;
        let admitted_at = now();
        check_at_horizon(&v["trigger"], admitted_at)?;
        let at = stamp(admitted_at);
        if let Ok(existing) = record(&state.file, id)
            && existing["health"] == "enabled"
            && existing["digest"] == sum
        {
            return Ok(existing.clone());
        }
        let same_watch = |old: &Value| {
            let prev = &old["declaration"]["trigger"];
            prev["kind"] == "files-changed"
                && v["trigger"]["kind"] == "files-changed"
                && prev["connectedFolder"] == v["trigger"]["connectedFolder"]
                && prev["watch"] == v["trigger"]["watch"]
        };
        let retain_watch =
            record(&state.file, id).is_ok_and(|old| old["health"] == "enabled" && same_watch(old));
        let was_off =
            record(&state.file, id).is_ok_and(|old| old["health"] == "disabled" && same_watch(old));
        let prior = state
            .active
            .iter()
            .find(|(_, a)| a.automation == id)
            .map(|(key, _)| key.clone());
        let mut next = state.file.clone();
        let mut grants = record(&next, id)
            .ok()
            .and_then(|r| r["grants"].as_array().cloned())
            .unwrap_or_default();
        grants.push(json!({"digest":sum,"requestId":receipt,"surface":surface,"enabledAt":at}));
        if grants.len() > 32 {
            grants.drain(..grants.len() - 32);
        }
        let mut row = json!({"declaration":v,"digest":sum,"health":"enabled","grants":grants});
        if v["trigger"]["kind"] == "interval" {
            row["lastScheduledAt"] = at.into();
        }
        let rows = next["automations"].as_array_mut().ok_or_else(|| invalid("Invalid Automation registry."))?;
        rows.retain(|r| r["declaration"]["id"] != id);
        rows.push(row.clone());
        self.append(json!({
            "scope": "automation",
            "outcome": "enabled",
            "automationId": id,
            "digest": sum,
            "requestId": receipt,
            "surface": surface,
            "title": v["title"]
        }))?;
        self.save(&next)?;
        state.file = next;
        self.cancel_queued(&mut state, |admission| admission.automation == id,
            "This automation's declaration changed before the run could start; an edited automation never coasts on a stale enablement.");
        if v["trigger"]["ifMissed"] != "run" {
            saved_snapshot::Saved::new(&self.inner.root, id, &v["trigger"])?.remove()?;
        }
        state.watch_epoch = state.watch_epoch.wrapping_add(1);
        if !retain_watch {
            state.watch.remove(id);
            if was_off && v["trigger"]["ifMissed"] == "run" {
                state.watch.entry(id.to_owned()).or_default().gap = Some("off");
            }
        }
        // The new durable grant revokes the old one. The run keeps its original
        // folder leases until its children and any in-progress hop have drained.
        if let Some(prior) = prior
            && let Some(active) = state.active.get_mut(&prior)
        {
            active.cancel.store(true, Ordering::Release);
            state = self
                .inner
                .drained
                .wait_while(state, |s| s.active.contains_key(&prior))
                .unwrap_or_else(|e| e.into_inner());
        }
        drop(state);
        if !retain_watch && v["trigger"]["kind"] == "files-changed" {
            self.tick_one(&row, now())?;
        }
        Ok(row)
    }
    pub fn disable(&self, receipt: Uuid, surface: &str, id: &str) -> io::Result<Value> {
        self.ensure_operational()?;
        let mut state = lock(&self.inner.state);
        let mut next = state.file.clone();
        let row = record_mut(&mut next, id)?;
        row["health"] = "disabled".into();
        row["disabledAt"] = stamp(now()).into();
        let result = row.clone();
        self.append(json!({
            "scope": "automation",
            "outcome": "disabled",
            "automationId": id,
            "digest": row["digest"],
            "requestId": receipt,
            "surface": surface
        }))?;
        self.save(&next)?;
        state.file = next;
        self.cancel_queued(
            &mut state,
            |admission| admission.automation == id,
            "Automation was disabled before this run could start.",
        );
        state.watch_epoch = state.watch_epoch.wrapping_add(1);
        state.watch.remove(id);
        for active in state.active.values_mut().filter(|a| a.automation == id) {
            active.cancel.store(true, Ordering::Release);
        }
        Ok(result)
    }
    fn exact(&self, row: &Value) -> io::Result<()> {
        match row["health"].as_str() {
            Some("enabled") => {}
            Some("suspended") => {
                return Err(invalid(
                    "This automation is suspended because a referenced Connected Folder was removed; enable it again to resume.",
                ));
            }
            Some("completed") => {
                return Err(invalid(
                    "This one-time automation is completed; its scheduled occurrence has already been consumed.",
                ));
            }
            _ => {
                return Err(invalid(
                    "This automation is off; enable it again to run it.",
                ));
            }
        }
        let d = normalize_stored(row["declaration"].clone())?;
        let sum = digest(&d)?;
        if row["digest"] != sum
            || row["grants"]
                .as_array()
                .and_then(|g| g.last())
                .is_none_or(|g| g["digest"] != sum)
        {
            return Err(invalid(
                "Automation declaration no longer matches its enabled digest.",
            ));
        }
        for id in referenced(&d) {
            self.folder(id)?;
        }
        Ok(())
    }
    pub fn run(&self, receipt: Uuid, surface: &str, id: &str) -> io::Result<Value> {
        self.ensure_operational()?;
        self.observe_resume(suspend_offset());
        let mut cause = json!({"kind":"run-now","requestId":receipt});
        if surface != "cli" {
            cause["surface"] = surface.into();
        }
        self.admit(receipt, id, cause)
    }
    fn admit(&self, key: Uuid, id: &str, cause: Value) -> io::Result<Value> {
        self.admit_locked(key, id, cause, lock(&self.inner.state))
    }
    fn claim_slot(&self, state: &mut State, id: &str, run: &Value) -> io::Result<()> {
        let Some(slot) = run["cause"]["slotAt"].as_str() else {
            return Ok(());
        };
        let mut next = state.file.clone();
        let row = record_mut(&mut next, id)?;
        if row["digest"] != run["digest"] {
            return Err(invalid("The scheduled Automation changed."));
        }
        match row["declaration"]["trigger"]["kind"].as_str() {
            Some("at") => {
                if row["atOccurrence"]["runId"] == run["runId"] {
                    return Ok(());
                }
                row["atOccurrence"] =
                    at_occurrence(id, field(row, "digest")?, slot, field(run, "runId")?, now());
                row["health"] = "completed".into();
                if run["outcome"] != "accepted" {
                    row["atOccurrence"]["finishedAt"] = run["at"].clone();
                }
            }
            Some("interval") => {
                if row["lastScheduledAt"].as_str().is_some_and(|at| at >= slot) {
                    return Ok(());
                }
                row["lastScheduledAt"] = slot.into();
            }
            _ => return Ok(()),
        }
        self.save(&next)?;
        state.file = next;
        Ok(())
    }
    fn skip_one_time(&self, state: &mut State, mut run: Value) -> io::Result<()> {
        if let Some(existing) = self.run_record(field(&run, "runId")?)?
            && existing["outcome"] == "skipped"
            && existing["occurrenceId"].is_string()
        {
            return self.finish_skipped_once(state, &existing);
        }
        let occurrence = at_occurrence(
            field(&run, "automationId")?,
            field(&run, "digest")?,
            field(&run["cause"], "slotAt")?,
            field(&run, "runId")?,
            now(),
        );
        run["occurrenceId"] = occurrence["occurrenceId"].clone();
        let run = self.append(run)?;
        self.finish_skipped_once(state, &run)
    }
    fn finish_skipped_once(&self, state: &mut State, run: &Value) -> io::Result<()> {
        let id = field(run, "automationId")?;
        let Ok(row) = record(&state.file, id) else {
            return Ok(());
        };
        let trigger = &row["declaration"]["trigger"];
        if row["digest"] != run["digest"]
            || trigger["kind"] != "at"
            || trigger["ifMissed"] != "skip"
            || trigger["at"] != run["cause"]["slotAt"]
        {
            return Ok(());
        }
        if row["health"] == "enabled" {
            self.claim_slot(state, id, run)?;
        } else if row["atOccurrence"]["runId"] != run["runId"] {
            return Ok(());
        }
        self.append(json!({
            "scope":"automation","outcome":"completed","automationId":id,
            "digest":run["digest"],"runId":run["runId"],
        }))?;
        Ok(())
    }
    fn admit_locked<'a>(
        &'a self,
        key: Uuid,
        id: &str,
        cause: Value,
        mut state: std::sync::MutexGuard<'a, State>,
    ) -> io::Result<Value> {
        let run_id = format!("run-{key}");
        let mut previous = self.run_record(&run_id)?;
        if state.queued.is_empty()
            && state.active.len() < self.inner.capacity
            && record(&state.file, id).is_ok_and(|row| row["health"] == "enabled")
            && previous.is_none()
        {
            state = self.take_first_looks(state);
            previous = self.run_record(&run_id)?;
        }
        if let Some(result) = previous {
            if result["automationId"] == id {
                if result["outcome"] != "queued" {
                    self.claim_slot(&mut state, id, &result)?;
                }
                return Ok(result);
            }
            return Err(invalid("This run id belongs to another Automation."));
        }
        let row = record(&state.file, id)?.clone();
        Self::check_removing(&state, &row["declaration"])?;
        self.exact(&row)?;
        self.preflight_models(&row["declaration"])?;
        let overlaps = Self::pending_or_active(&state, id);
        let suspended = "Automation scheduling is suspended.";
        let refusal = if state.suspended {
            Some(suspended)
        } else if overlaps && !state.quitting {
            Some("Another run of this automation is already pending or active.")
        } else {
            None
        };
        if cause["kind"] == "run-now"
            && let Some(detail) = refusal
        {
            return self.append(json!({
                "scope":"run","outcome":"skipped","automationId":id,"runId":run_id,
                "digest":row["digest"],"cause":cause,"title":row["declaration"]["title"],
                "detail":detail
            }));
        }
        if state.suspended {
            return Err(io::Error::new(io::ErrorKind::WouldBlock, suspended));
        }
        if state.quitting || overlaps {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "This Automation is busy.",
            ));
        }
        if state.active.len() >= self.inner.capacity || !state.queued.is_empty() {
            let admission = queue::Admission::new(run_id, id, cause, &row);
            let result = self.append(admission.receipt("queued"))?;
            state.queued.push_back(admission);
            return Ok(result);
        }
        self.launch_locked(state, run_id, id, cause, row)
    }

    fn launch_locked(
        &self,
        mut state: std::sync::MutexGuard<'_, State>,
        run_id: String,
        id: &str,
        cause: Value,
        row: Value,
    ) -> io::Result<Value> {
        for watcher in state.file["automations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| {
                r["health"] == "enabled"
                    && r["declaration"]["trigger"]["kind"] == "files-changed"
                    && r["declaration"]["trigger"]["ifMissed"] == "run"
            })
        {
            let id = field(&watcher["declaration"], "id")?;
            if !crate::automation_declaration::valid_id(id) {
                return Err(invalid("Invalid stored Automation id."));
            }
            let path = self
                .inner
                .root
                .join("automations/folder-snapshots")
                .join(format!("{id}.running"));
            if !path.exists() {
                store::atomic(&path, b"")?;
            }
        }
        let accepted=self.append(json!({
            "scope": "run",
            "outcome": "accepted",
            "automationId": id,
            "runId": run_id,
            "digest": row["digest"],
            "cause": cause,
            "title": row["declaration"]["title"]
        }))?;
        if let Err(error) = self.claim_slot(&mut state, id, &accepted) {
            lock(&self.inner.runs).records.remove(&run_id);
            return Err(error);
        }
        if cause["kind"] == "files-changed"
            && let Some(w) = state.watch.get_mut(id)
        {
            if !cause["catchUp"].is_null() {
                w.last_catch_up = Some(now());
            }
            w.pending.clear();
            w.owed_catchup = None;
            w.owed_followup = false;
            w.last_run = now();
        }
        let cancel = Arc::new(AtomicBool::new(false));
        state.watch_epoch = state.watch_epoch.wrapping_add(1);
        state.active.insert(
            run_id.clone(),
            Active {
                automation: id.into(),
                folders: referenced(&row["declaration"])
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                cancel: cancel.clone(),
                turn: None,
                interrupted: false,
                stopped_tasks: BTreeSet::new(),
            },
        );
        for w in state.watch.values_mut() {
            w.working = true;
            w.followup |= cause.get("followUp").is_some();
        }
        drop(state);
        let service = self.clone();
        let run = run_id.clone();
        let ctx = accepted.clone();
        if let Err(e) = self
            .inner
            .engine
            .spawn_work("amplefile-automation".into(), move || {
                let success = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    service.execute(&ctx, &row, &cancel)
                }))
                .unwrap_or_else(|_| {
                    Err(io::Error::other("Automation executor exited unexpectedly."))
                });
                service.finish(&run, ctx, success);
                service.drain_queue();
            })
        {
            self.finish(&run_id, accepted.clone(), Err(e));
            return self.run_status(&run_id);
        }
        Ok(accepted)
    }
    fn execute(&self, ctx: &Value, row: &Value, cancel: &AtomicBool) -> io::Result<bool> {
        let run = field(ctx, "runId")?;
        let id = field(ctx, "automationId")?;
        let mut created = BTreeMap::new();
        let mut failure: Option<(String, io::Error)> = None;
        let mut partial = false;
        for step in row["declaration"]["steps"].as_array().ok_or_else(|| invalid("Invalid Automation steps."))? {
            let mut hop = json!({
                "scope": "hop",
                "outcome": "accepted",
                "automationId": id,
                "runId": run,
                "hopId": step["id"],
                "hopKind": step["kind"],
                "digest": row["digest"]
            });
            if cancel.load(Ordering::Acquire) || failure.is_some() {
                hop["outcome"] = "skipped".into();
                hop["detail"] = if cancel.load(Ordering::Acquire) {
                    let state = lock(&self.inner.state);
                    if state.quitting
                        || state
                            .active
                            .get(run)
                            .is_some_and(|active| active.interrupted)
                    {
                        "The run was interrupted before this hop.".into()
                    } else {
                        "The run was stopped before this hop.".into()
                    }
                } else if let Some((failed_hop, _)) = &failure {
                    hop["failedHopId"] = json!(failed_hop);
                    format!("Hop \"{failed_hop}\" failed, so this hop did not run.").into()
                } else {
                    Value::Null
                };
                self.append(hop)?;
                continue;
            }
            let mut current = self.show(id)?;
            if current["health"] == "completed" && current["atOccurrence"]["runId"] == run {
                current["health"] = "enabled".into();
            }
            self.exact(&current)?;
            self.append(hop.clone())?;
            let result = self.step(ctx, step, &mut created, cancel, &mut hop);
            if let Some(active) = lock(&self.inner.state).active.get_mut(run) {
                active.turn = None;
            }
            match &result {
                Ok(()) => {
                    hop["outcome"] = "succeeded".into();
                    partial |= hop["partial"] == true;
                }
                Err(e) => {
                    hop["outcome"] = if cancel.load(Ordering::Acquire) {
                        "stopped"
                    } else {
                        "failed"
                    }
                    .into();
                    hop["detail"] = e.to_string().into();
                }
            }
            self.append(hop)?;
            if let Err(error) = result {
                failure = Some((field(step, "id")?.to_owned(), error));
            }
        }
        failure.map_or(Ok(partial), |(_, error)| Err(error))
    }
    fn step(
        &self,
        ctx: &Value,
        s: &Value,
        created: &mut BTreeMap<String, ChatCheckpoints>,
        cancel: &AtomicBool,
        hop: &mut Value,
    ) -> io::Result<()> {
        match field(s, "kind")? {
            "files" => {
                let source = self.folder(field(s, "fromConnectedFolder")?)?;
                let dest = self.folder(field(s, "toConnectedFolder")?)?;
                let selector = &s["from"];
                let to = Path::new(s["to"].as_str().unwrap_or(""));
                let added = if selector["kind"] == "step-created-files" {
                    let handoff =
                        self.handoff(created, field(selector, "step")?, &selector["extensions"])?;
                    let paths = handoff.files().map(|(path, _)| path).collect::<Vec<_>>();
                    let bytes = handoff
                        .files()
                        .fold(0u64, |total, (_, bytes)| total.saturating_add(bytes));
                    let max_files = selector["maxFiles"].as_u64().unwrap_or(0);
                    let max_bytes = selector["maxTotalBytes"].as_u64().unwrap_or(0);
                    if paths.len() as u64 > max_files {
                        return Err(invalid(format!(
                            "The turn created or changed {} matching files, more than this handoff's bound of {max_files}.",
                            paths.len()
                        )));
                    }
                    if bytes > max_bytes {
                        return Err(invalid(format!(
                            "The turn's matching files total {bytes} bytes, more than this handoff's bound of {max_bytes}."
                        )));
                    }
                    hop["sourcePaths"] = json!(paths);
                    if paths.is_empty() {
                        None
                    } else {
                        Some(amplefile_core::copy_from_checkpoint(
                            &self.inner.root,
                            &handoff,
                            &dest,
                            to,
                        )?)
                    }
                } else {
                    let paths =
                        automation_watch::source_paths(&self.inner.root, &source, selector)?;
                    if selector["kind"] != "tree" {
                        hop["sourcePaths"] = json!(paths);
                    }
                    if paths.is_empty() {
                        None
                    } else {
                        Some(amplefile_core::copy_from_connected_folder(
                            &self.inner.root,
                            &source,
                            &paths,
                            &dest,
                            to,
                        )?)
                    }
                };
                let (copied, files, bytes) = if let Some(added) = added {
                    hop["restorePointId"] = json!(added.checkpoint_id);
                    (added.copied, added.counts.files, added.counts.bytes)
                } else {
                    (vec![], 0, 0)
                };
                hop["fileCount"] = files.into();
                hop["totalBytes"] = bytes.into();
                let mut st = lock(&self.inner.state);
                Self::placed_direct(&mut st, &dest.root, &copied);
                hop["fromConnectedFolderId"] = json!(source.id);
                hop["toConnectedFolderId"] = json!(dest.id);
                hop["copiedPaths"] = json!(copied);
            }
            _ => {
                let worker = s["kind"] == "chat";
                let folder = if worker {
                    Some(self.folder(field(s, "connectedFolder")?)?)
                } else {
                    None
                };
                let scope = folder.as_ref().map_or("amplefile-agent", |f| f.id.as_str());
                let chat = Uuid::new_v4().to_string();
                let choice = if let Some(m) = s.get("model") {
                    let c = ModelChoice {
                        id: field(m, "provider")?.parse()?,
                        model: field(m, "id")?.into(),
                        thinking: None,
                    };
                    self.inner
                        .engine
                        .choose_model(Some(scope), Some(&chat), Some(c.clone()))?;
                    c
                } else {
                    self.inner.engine.resolve_model(Some(scope), Some(&chat))?
                };
                let mut prompt = field(s, "message")?.to_owned();
                let definition = self.show(field(ctx, "automationId")?)?;
                let declaration = &definition["declaration"];
                if declaration["version"].as_u64().unwrap_or(1) >= 4 {
                    let (resolved, values) = crate::automation_message::resolve(
                        &prompt,
                        declaration,
                        &ctx["cause"],
                        |step| {
                            Ok(self
                                .handoff(created, step, &Value::Null)?
                                .files()
                                .map(|(path, _)| path.to_owned())
                                .collect())
                        },
                    )?;
                    if !values.is_empty() {
                        hop["messageBytes"] = json!(resolved.len());
                        hop["placeholders"] = json!(values);
                    }
                    prompt = resolved;
                }
                let task = Uuid::new_v4();
                let req = TurnRequest {
                    id: task,
                    chat_id: chat.clone(),
                    cwd: folder.as_ref().map(|f| f.root.clone()).unwrap_or_default(),
                    harness: choice.id,
                    model: Some(choice.model),
                    prompt,
                };
                {
                    let mut st = lock(&self.inner.state);
                    let active = st
                        .active
                        .get_mut(field(ctx, "runId")?)
                        .ok_or_else(not_found)?;
                    if active.cancel.load(Ordering::Acquire) {
                        return Err(io::Error::new(
                            io::ErrorKind::Interrupted,
                            "Automation stopped.",
                        ));
                    }
                    self.inner.engine.start_with_identity(
                        req,
                        folder.as_ref().map(|f| f.id.as_str()),
                        !worker,
                        crate::Admission::Root {
                            picture: false,
                            surface: "system",
                            parent: None,
                            automation_title: Some(field(ctx, "title")?),
                        },
                    )?;
                    active.turn = Some(task);
                }
                hop["taskId"] = json!(task);
                hop["conversationId"] = json!(chat);
                let run = field(ctx, "runId")?;
                let mut stopped = false;
                let checkpoints = loop {
                    // Stop is a signal from other threads. Only this executor
                    // calls Engine Stop for the hop, outside the Automation lock.
                    if cancel.load(Ordering::Acquire)
                        && !stopped
                        && let Ok(tasks) = self.inner.engine.stop_tasks(task)
                    {
                        if let Some(active) = lock(&self.inner.state).active.get_mut(run) {
                            active.stopped_tasks.extend(tasks);
                        }
                        stopped = true;
                    }
                    let turn = self.inner.engine.get(task)?;
                    if turn.status.is_terminal() {
                        let request = {
                            let engine = &self.inner.engine.inner;
                            let active = lock(&engine.state);
                            let graph = lock(&engine.graph);
                            if active
                                .active
                                .keys()
                                .any(|other| graph.in_lineage(task, None, Some(*other)))
                            {
                                None
                            } else {
                                Some(graph.show(turn.request_id.as_deref().ok_or_else(
                                    || io::Error::other("AmpleFile lost track of this request."),
                                )?)?)
                            }
                        };
                        let Some(state) = request else {
                            std::thread::sleep(Duration::from_millis(80));
                            continue;
                        };
                        match state["record"]["state"].as_str() {
                            Some("waiting") => {
                                return Err(io::Error::other(
                                    "The Worker request needs an answer in its Chat. This Automation ended here. Answering does not replay later steps.",
                                ));
                            }
                            Some("working" | "handed_off") => {
                                std::thread::sleep(Duration::from_millis(80));
                                continue;
                            }
                            _ => {}
                        }
                        let latest = state["record"]["turns"]
                            .as_array()
                            .and_then(|turns| turns.last())
                            .ok_or_else(|| {
                                io::Error::other("AmpleFile lost track of this request.")
                            })?;
                        let outcome = match state["record"]["state"].as_str() {
                            Some("done") => "succeeded",
                            Some("partial") => "partial",
                            _ => "failed",
                        };
                        let summary = state["results"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .rfind(|report| report["taskId"] == latest["taskId"])
                            .filter(|report| report["envelope"]["outcome"] == outcome)
                            .and_then(|report| report["envelope"]["summary"].as_str())
                            .map(receipt::scrub_detail);
                        if outcome == "failed" {
                            let detail =
                                summary.or_else(|| latest["error"].as_str().map(str::to_owned));
                            return Err(io::Error::other(detail.unwrap_or_else(|| {
                                format!(
                                    "The Worker request ended {}.",
                                    state["record"]["state"].as_str().unwrap_or("failed")
                                )
                            })));
                        }
                        if let Some(summary) = summary {
                            hop["detail"] = summary.into();
                        }
                        if outcome == "partial" {
                            hop["partial"] = true.into();
                        }
                        let first = turn.file_changes;
                        let latest = latest["taskId"]
                            .as_str()
                            .and_then(|task| task.parse::<Uuid>().ok())
                            .filter(|latest| *latest != task);
                        let last = if let Some(latest) = latest {
                            self.inner.engine.get(latest)?.file_changes
                        } else {
                            first.clone()
                        };
                        break first.zip(last).map(|(before, after)| {
                            (before.before_checkpoint_id, after.after_checkpoint_id)
                        });
                    }
                    std::thread::sleep(Duration::from_millis(40));
                };
                if let Some(folder) = folder {
                    hop["connectedFolderId"] = json!(folder.id);
                    if let Some((before, after)) = &checkpoints {
                        hop["checkpointIds"] = json!([before, after]);
                    }
                    created.insert(
                        field(s, "id")?.into(),
                        ChatCheckpoints {
                            folder,
                            pair: checkpoints,
                        },
                    );
                }
            }
        }
        Ok(())
    }
    fn handoff(
        &self,
        created: &BTreeMap<String, ChatCheckpoints>,
        step: &str,
        extensions: &Value,
    ) -> io::Result<amplefile_core::CheckpointHandoff> {
        let chat = created.get(step).ok_or_else(|| {
            invalid(format!(
                "The created-files handoff needs chat hop \"{step}\" to have succeeded in this run."
            ))
        })?;
        let (before, after) = chat.pair.as_ref().ok_or_else(|| invalid(format!(
            "Chat hop \"{step}\" did not record its pre/post-turn checkpoint pair, so the created files cannot be resolved."
        )))?;
        amplefile_core::checkpoint_handoff(&self.inner.root, &chat.folder, before, after, |path| {
            automation_watch::matches_ext(path, extensions)
        })
    }
    fn finish(&self, run: &str, mut r: Value, result: io::Result<bool>) {
        let mut state = lock(&self.inner.state);
        let stop = state
            .active
            .get(run)
            .is_some_and(|a| a.cancel.load(Ordering::Acquire));
        r["startedAt"] = r["at"].clone();
        r["outcome"] = if state.quitting
            || state
                .active
                .get(run)
                .is_some_and(|active| active.interrupted)
        {
            "interrupted"
        } else if stop {
            "stopped"
        } else if result.is_err() {
            "failed"
        } else {
            "succeeded"
        }
        .into();
        match result {
            Err(e) => r["detail"] = e.to_string().into(),
            Ok(true) if r["outcome"] == "succeeded" => r["partial"] = true.into(),
            Ok(_) => {}
        }
        if r["outcome"] == "stopped"
            && let Some(active) = state.active.get(run)
            && !active.stopped_tasks.is_empty()
        {
            r["stoppedHopTaskIds"] = json!(active.stopped_tasks);
        }
        let id = r["automationId"].as_str().unwrap_or_default().to_owned();
        if self.append(r).is_err() {
            // Leave the durable admission for recovery. It is no longer live.
            lock(&self.inner.runs).records.remove(run);
        }
        if let Ok(row) = record_mut(&mut state.file, &id)
            && row["atOccurrence"]["runId"] == run
        {
            row["atOccurrence"]["finishedAt"] = stamp(now()).into();
            row["health"] = "completed".into();
            let _ = self.save(&state.file);
        }
        if stop && let Some(w) = state.watch.get_mut(&id) {
            w.followup = true;
        }
        state.active.remove(run);
        self.inner.drained.notify_all();
    }
    fn run_record(&self, run: &str) -> io::Result<Option<Value>> {
        if let Some(row) = lock(&self.inner.runs).records.get(run).cloned() {
            return Ok(Some(row));
        }
        // Older results still protect replay while retained by the journal.
        // Release the run cache lock before opening the journal.
        let mut result = None;
        self.visit_receipts(None, |row| {
            if row["scope"] == "run" && row["runId"] == run {
                result = Some(row);
            }
        })?;
        Ok(result)
    }

    pub fn run_status(&self, run: &str) -> io::Result<Value> {
        self.run_record(run)?.ok_or_else(not_found)
    }
    pub fn stop(&self, _receipt: Uuid, _surface: &str, run: &str) -> io::Result<Value> {
        let mut state = lock(&self.inner.state);
        if let Some(active) = state.active.get_mut(run) {
            active.cancel.store(true, Ordering::Release);
        }
        drop(state);
        self.run_status(run)
    }
    pub fn shutdown(&self) {
        let mut state = lock(&self.inner.state);
        state.quitting = true;
        self.cancel_queued(
            &mut state,
            |_| true,
            "Automation service closed before this run could start.",
        );
        for active in state.active.values_mut() {
            active.cancel.store(true, Ordering::Release);
        }
        drop(
            self.inner
                .drained
                .wait_while(state, |s| !s.active.is_empty())
                .unwrap_or_else(|e| e.into_inner()),
        );
    }
}

impl Automations {
    fn observe_resume(&self, offset: Option<u64>) {
        let Some(offset) = offset else { return };
        let mut st = lock(&self.inner.state);
        let old = st.suspended_ms.replace(offset);
        // Suspend-inclusive time advances during sleep. Monotonic time and a
        // wall-clock adjustment do not make an observer miss its baseline.
        if old.is_none_or(|old| offset.saturating_sub(old) < 20) {
            return;
        }
        self.suspend_locked(&mut st);
        self.resume_locked(&mut st, now());
    }

    fn suspend_locked(&self, st: &mut State) {
        if st.suspended || st.quitting {
            return;
        }
        st.suspended = true;
        st.watch_epoch = st.watch_epoch.wrapping_add(1);
        self.cancel_queued(
            st,
            |_| true,
            "Automation scheduling was suspended before this run could start.",
        );
        let State {
            file,
            watch,
            active,
            ..
        } = st;
        for run in active.values_mut() {
            run.interrupted = true;
            run.cancel.store(true, Ordering::Release);
        }
        for row in file["automations"].as_array().into_iter().flatten() {
            let declaration = &row["declaration"];
            let trigger = &declaration["trigger"];
            if row["health"] == "enabled"
                && trigger["kind"] == "files-changed"
                && let Some(id) = declaration["id"].as_str()
            {
                watch
                    .entry(id.to_owned())
                    .or_default()
                    .begin_gap("asleep", trigger["ifMissed"] == "run");
            }
        }
    }

    fn resume_locked(&self, st: &mut State, ms: u64) {
        if st.suspended && !st.quitting {
            st.suspended = false;
            st.missed_through = ms;
        }
    }

    #[cfg(target_os = "linux")]
    pub fn power_watch(
        &self,
        on_resume: impl Fn() + Send + 'static,
    ) -> io::Result<crate::automation_power::PowerWatch> {
        let service = self.clone();
        crate::automation_power::PowerWatch::start(move |sleeping| {
            let mut state = lock(&service.inner.state);
            state.suspended_ms = suspend_offset().or(state.suspended_ms);
            if sleeping {
                service.suspend_locked(&mut state);
            } else {
                service.resume_locked(&mut state, now());
                drop(state);
                on_resume();
            }
        })
    }

    /// Poll from the app-lifetime host. One call takes at most one due slot
    /// per automation. Files are observed only for enabled, pinned watches.
    pub fn tick(&self) -> io::Result<()> {
        self.observe_resume(suspend_offset());
        self.tick_at(now())
    }

    fn tick_at(&self, ms: u64) -> io::Result<()> {
        self.drain_queue();
        let mut rows = self.list()?;
        let missed_through = lock(&self.inner.state).missed_through;
        rows.sort_by_cached_key(|row| {
            let ready =
                schedule::due_slot(row, ms, missed_through).map_or(u64::MAX, |slot| slot.ready_at);
            (
                ready,
                row["declaration"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        });
        let mut problem = None;
        for row in rows {
            if row["health"] != "enabled" {
                continue;
            }
            if let Err(e) = self.tick_one(&row, ms) {
                problem = Some(e);
            }
        }
        problem.map_or(Ok(()), Err)
    }
    fn tick_one(&self, row: &Value, ms: u64) -> io::Result<()> {
        let v = &row["declaration"];
        let id = field(v, "id")?;
        let trigger = &v["trigger"];
        if self.exact(row).is_err() {
            let missing = referenced(v)
                .into_iter()
                .filter(|id| self.folder(id).is_err())
                .collect::<Vec<_>>();
            let still_enabled = record(&lock(&self.inner.state).file, id).is_ok_and(|current| {
                current["health"] == "enabled" && current["digest"] == row["digest"]
            });
            if still_enabled {
                for folder in missing {
                    // An external removal uses the same drain and suspension
                    // sequence. There is no registration left to remove here.
                    match self.with_folder_removal(folder, || Ok(())) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            return Ok(());
        }
        let occurrence = |slot: &str| {
            use sha2::{Digest, Sha256};
            let grant = row["grants"]
                .as_array()
                .and_then(|g| g.last())
                .and_then(|v| v["requestId"].as_str())
                .unwrap_or("");
            let bytes = Sha256::digest(format!("{id}\0{}\0{grant}\0{slot}", row["digest"]));
            Uuid::from_bytes(bytes[..16].try_into().expect("A SHA-256 digest has 32 bytes, and this slices exactly 16"))
        };
        match field(trigger, "kind")? {
            "manual" => {}
            "interval" | "at" => {
                let mut state = lock(&self.inner.state);
                if state.quitting || state.suspended {
                    return Ok(());
                }
                let current = record(&state.file, id)?;
                if current["health"] != "enabled" || current["digest"] != row["digest"] {
                    return Ok(());
                }
                let Some(due) = schedule::due_slot(current, ms, state.missed_through) else {
                    return Ok(());
                };
                if due.ready_at > ms {
                    return Ok(());
                }
                let slot = stamp(due.at);
                if due.skip {
                    let missed = format!("missed-{id}-{}", due.at);
                    return self.skip_one_time(
                        &mut state,
                        json!({
                            "scope":"run","outcome":"skipped","automationId":id,"runId":missed,
                            "digest":row["digest"],"cause":{"kind":"resume","slotAt":slot}
                        }),
                    );
                }
                let kind = if due.resume { "resume" } else { "scheduled" };
                let key = if due.resume {
                    occurrence(&format!("{slot}:{}", state.missed_through))
                } else {
                    occurrence(&slot)
                };
                let cause = json!({"kind":kind,"slotAt":slot});
                if Self::pending_or_active(&state, id) {
                    // Rechecking an occurrence that already has a place in the
                    // FIFO must leave its admission intact.
                    if self.run_status(&format!("run-{key}")).is_ok_and(|result| {
                        result["outcome"] == "queued" && result["automationId"] == id
                    }) {
                        return Ok(());
                    }
                    let one_time = trigger["kind"] == "at";
                    let overlap = if one_time {
                        occurrence(&format!("{slot}:overlap"))
                    } else {
                        key
                    };
                    let current = current.clone();
                    self.record_scheduled_overlap(&mut state, &current, overlap, cause, one_time)?;
                    return Ok(());
                }
                return self.admit_locked(key, id, cause, state).map(|_| ());
            }
            "files-changed" => {
                let folder = self.folder(field(trigger, "connectedFolder")?)?;
                let epoch = {
                    let mut st = lock(&self.inner.state);
                    if st.quitting || st.suspended {
                        return Ok(());
                    }
                    if !st.active.is_empty() {
                        st.watch.entry(id.into()).or_default().working = true;
                        return Ok(());
                    }
                    st.watch_epoch
                };
                let current =
                    automation_watch::snapshot(&self.inner.root, &folder, &trigger["watch"]);
                self.observe_resume(suspend_offset());
                let mut st = lock(&self.inner.state);
                if st.watch_epoch != epoch || !st.active.is_empty() {
                    return Ok(());
                }
                if !record(&st.file, id).is_ok_and(|current| {
                    current["digest"] == row["digest"] && current["health"] == "enabled"
                }) {
                    return Ok(());
                }
                let w = st.watch.entry(id.into()).or_default();
                w.refresh(&self.inner.root, id, trigger, current, ms)?;
                let followed = w.owed_followup;
                let mut cause = None;
                if !w.pending.is_empty()
                    && ms >= w.due
                    && ms
                        >= w.last_run.saturating_add(
                            trigger["cooldownMinutes"].as_u64().unwrap_or(0) * 60000,
                        )
                {
                    let changed = w.pending.iter().cloned().collect::<Vec<_>>();
                    let sum = digest(&json!(w.baseline))?;
                    let mut c = json!({
                        "kind": "files-changed",
                        "connectedFolderId": folder.id,
                        "snapshotDigest": sum,
                        "changedCount": changed.len(),
                        "changedPaths": changed.iter().take(crate::limits::PLACEHOLDER_ITEMS).collect::<Vec<_>>()
                    });
                    if followed {
                        c["followUp"] = json!({"count":changed.len()})
                    }
                    if let Some(reason) = &w.owed_catchup {
                        c["catchUp"] = json!({"reason":reason,"count":changed.len()});
                    }
                    cause = Some(c);
                }
                if let Some(c) = cause {
                    let key = occurrence(&format!("{}:{}", w.last_run, c["snapshotDigest"]));
                    return self.admit_locked(key, id, c, st).map(|_| ());
                }
            }
            _ => return Err(invalid("Unsupported Automation trigger.")),
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn suspend_offset() -> Option<u64> {
    fn milliseconds(clock: libc::clockid_t) -> Option<u64> {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime writes the supplied, initialized timespec.
        if unsafe { libc::clock_gettime(clock, &mut time) } != 0 {
            return None;
        }
        Some((time.tv_sec as u64) * 1_000 + (time.tv_nsec as u64) / 1_000_000)
    }
    let before = milliseconds(libc::CLOCK_MONOTONIC)?;
    let uptime = milliseconds(libc::CLOCK_BOOTTIME)?;
    let after = milliseconds(libc::CLOCK_MONOTONIC)?;
    // Ignore a sample taken across scheduling delay or suspension.
    (after.saturating_sub(before) <= 2).then(|| uptime.saturating_sub(before))
}

#[cfg(not(target_os = "linux"))]
fn suspend_offset() -> Option<u64> {
    None
}

impl Automations {
    pub fn has_active_triggers(&self) -> bool {
        lock(&self.inner.state).file["automations"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|r| r["health"] == "enabled" && r["declaration"]["trigger"]["kind"] != "manual")
    }
    fn busy_folder(state: &State, folder: &str) -> bool {
        state.removing.contains(folder) || state.active.values().any(|a| a.folders.contains(folder))
    }
    fn check_removing(state: &State, declaration: &Value) -> io::Result<()> {
        if referenced(declaration)
            .into_iter()
            .any(|id| state.removing.contains(id))
        {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "A referenced Connected Folder is being removed.",
            ));
        }
        Ok(())
    }
    pub fn has_unsettled_work(&self, folder: &str) -> bool {
        Self::busy_folder(&lock(&self.inner.state), folder)
    }
    /// Fence an external destructive act through its effect. An Automation
    /// cannot reserve the affected folder in the middle of the operation.
    pub fn while_folder_idle<T>(
        &self,
        folder: &str,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        self.while_folders_idle(&[folder.to_owned()], effect)
    }
    /// Reserve the registration through drain, removal, and suspension.
    /// The host takes its work fence only after the Automation runs settle.
    pub fn with_folder_removal<T>(
        &self,
        id: &str,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let _reservation;
        {
            let mut state = lock(&self.inner.state);
            if !state.removing.insert(id.to_owned()) {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "This Connected Folder is already being removed.",
                ));
            }
            _reservation = FolderRemoval { service: self, id };
            state.watch_epoch = state.watch_epoch.wrapping_add(1);
            for run in state.active.values().filter(|run| run.folders.contains(id)) {
                // The hop executor owns its turn and drains it after seeing Stop.
                run.cancel.store(true, Ordering::Release);
            }
            drop(
                self.inner
                    .drained
                    .wait_while(state, |state| {
                        state.active.values().any(|run| run.folders.contains(id))
                    })
                    .unwrap_or_else(|error| error.into_inner()),
            );
        }
        let name = Registry::load(&self.inner.root)
            .ok()
            .and_then(|registry| registry.select(id).ok().map(|folder| folder.name.clone()));
        let outcome = effect()?;
        let mut st = lock(&self.inner.state);
        self.cancel_queued(
            &mut st,
            |run| run.folders.iter().any(|folder| folder == id),
            "Automation registration changed before this run could start.",
        );
        let mut next = st.file.clone();
        let mut missing = vec![];
        for r in next["automations"]
            .as_array_mut()
            .ok_or_else(|| invalid("Invalid Automation registry."))?
            .iter_mut()
            .filter(|r| r["health"] == "enabled" && referenced(&r["declaration"]).contains(id))
        {
            let automation = field(&r["declaration"], "id")?.to_owned();
            r["health"] = "suspended".into();
            r["suspension"] = json!({
                "at": stamp(now()),
                "missingConnectedFolderIds": [id],
                "reRegisteredConnectedFolderIds": []
            });
            if let Some(name) = &name {
                r["suspension"]["reason"] = format!("{name} is no longer available. Review the automation before turning it on again.").into();
            }
            self.append(json!({
                "scope": "automation",
                "outcome": "suspended",
                "automationId": automation,
                "digest": r["digest"]
            }))?;
            missing.push(automation);
        }
        if !missing.is_empty() {
            self.save(&next)?;
            st.file = next;
            for k in missing {
                st.watch.remove(&k);
                let trigger = &record(&st.file, &k)?["declaration"]["trigger"];
                if trigger["kind"] == "files-changed" && trigger["connectedFolder"] == id {
                    self.retire_folder_snapshot(&k, trigger);
                }
            }
        }
        Ok(outcome)
    }
    fn retire_folder_snapshot(&self, id: &str, trigger: &Value) {
        if let Err(error) = saved_snapshot::Saved::new(&self.inner.root, id, trigger)
            .and_then(|saved| saved.remove())
        {
            eprintln!(
                "AmpleFile could not remove the Automation folder snapshot for {id}: {error}"
            );
        }
    }

    pub fn note_folder_registered(&self, folder: &str) -> io::Result<()> {
        self.ensure_operational()?;
        let mut state = lock(&self.inner.state);
        let mut next = state.file.clone();
        let mut notes = Vec::new();
        for row in next["automations"].as_array_mut().into_iter().flatten() {
            if row["health"] != "suspended"
                || !row["suspension"]["missingConnectedFolderIds"]
                    .as_array()
                    .is_some_and(|missing| missing.iter().any(|value| value == folder))
            {
                continue;
            }
            let returned = &mut row["suspension"]["reRegisteredConnectedFolderIds"];
            let mut ids: BTreeSet<String> = returned
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            if ids.insert(folder.into()) {
                *returned = json!(ids);
                notes.push(json!({
                    "scope":"automation","outcome":"re-registered",
                    "automationId":row["declaration"]["id"],"digest":row["digest"],
                    "missingConnectedFolderIds":[folder],
                    "detail":"The missing Connected Folder was re-registered with preserved identity. The automation stays suspended; turning it on again is a fresh enablement."
                }));
            }
        }
        if !notes.is_empty() {
            self.save(&next)?;
            state.file = next;
            for note in notes {
                let _ = self.append(note);
            }
        }
        Ok(())
    }

    pub fn while_folders_idle<T>(
        &self,
        folder_ids: &[String],
        effect: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        self.with_idle_folders(
            folder_ids,
            |_, _| {
                io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "An Automation is using an affected Connected Folder.",
                )
            },
            effect,
        )
    }

    /// Supply a refusal for the first folder reserved for removal or an Automation.
    pub fn with_idle_folders<T>(
        &self,
        folder_ids: &[String],
        refusal: impl FnOnce(&str, bool) -> io::Error,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let state = lock(&self.inner.state);
        if let Some(folder) = folder_ids
            .iter()
            .find(|folder| Self::busy_folder(&state, folder))
        {
            return Err(refusal(folder, state.removing.contains(folder)));
        }
        let result = effect();
        drop(state);
        result
    }
}

struct FolderRemoval<'a> {
    service: &'a Automations,
    id: &'a str,
}
impl Drop for FolderRemoval<'_> {
    fn drop(&mut self) {
        lock(&self.service.inner.state).removing.remove(self.id);
        self.service.drain_queue();
    }
}
