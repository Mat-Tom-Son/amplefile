//! A declaration grants exactly the digest recorded by enable. Each hop takes a
//! receipt before its effect; interrupted runs can only be started again by a
//! new act. Folder, Chat and History work uses the same domain services as CLI.
use crate::{
    Engine, Harness, Uuid,
    automation_declaration::{check_at_horizon, digest, field, normalize, normalize_stored},
    automation_watch::{self, Snapshot},
    invalid, lock, now, stamp, store,
};
use amplefile_core::RecoverPoison;
use amplefile_core::{ConnectedFolder, Registry};
use chrono::DateTime;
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

mod execution;
mod folder_access;
mod triggers;
use triggers::suspend_offset;

mod observation;
mod schedule;

mod receipt;

mod queue;

mod views;

pub(crate) mod provenance;

mod recovery;
#[cfg(target_os = "macos")]
pub(crate) mod restart;

mod saved_snapshot;

mod authority;

#[cfg(test)]
mod watch_contract;

fn occurrence_id(id: &str, sum: &str, slot: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = format!("{:x}", Sha256::digest(format!("{id}\0{sum}\0{slot}")));
    format!("at-{}", &hash[..32])
}
fn at_occurrence(id: &str, sum: &str, slot: &str, run: &str, ms: u64) -> Value {
    json!({"occurrenceId":occurrence_id(id,sum,slot),"slotAt":slot,"consumedAt":stamp(ms),"runId":run})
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
fn record<'a>(file: &'a Value, id: &str) -> crate::EngineResult<&'a Value> {
    file["automations"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["declaration"]["id"] == id))
        .ok_or_else(not_found)
        .map_err(Into::into)
}
fn record_mut<'a>(file: &'a mut Value, id: &str) -> crate::EngineResult<&'a mut Value> {
    file["automations"]
        .as_array_mut()
        .and_then(|rows| rows.iter_mut().find(|r| r["declaration"]["id"] == id))
        .ok_or_else(not_found)
        .map_err(Into::into)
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
    digest: String,
    folders: BTreeSet<String>,
    cancel: Arc<AtomicBool>,
    turn: Option<Uuid>,
    interrupted: bool,
    stopped_tasks: BTreeSet<Uuid>,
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
    pub fn open(root: impl AsRef<Path>, engine: Engine) -> crate::EngineResult<Self> {
        Self::open_with_capacity(root, engine, crate::limits::RUNNING_AUTOMATIONS)
    }

    fn open_with_capacity(
        root: impl AsRef<Path>,
        engine: Engine,
        capacity: usize,
    ) -> crate::EngineResult<Self> {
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
                && let Some(id) = r["scheduledRunId"].as_str().or_else(|| r["runId"].as_str())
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
                    // A crash can separate the terminal run and its lifecycle
                    // receipt. Reconcile the receipt without dispatching work.
                    if r["occurrenceId"].is_string() {
                        missed_once.insert(id.to_owned(), r);
                    }
                }
            }
        })?;
        svc.recover_interrupted_runs(unfinished)?;
        for run in missed_once.into_values() {
            svc.finish_once(&mut lock(&svc.inner.state), &run)?;
        }
        // Recovery has settled the old admissions in the journal. Status
        // opens with only the runs admitted by this Engine session.
        *lock(&svc.inner.runs) = RunIndex::default();
        svc.attach_observer();
        Ok(svc)
    }
    fn recover_interrupted_runs(
        &self,
        unfinished: BTreeMap<String, Value>,
    ) -> crate::EngineResult<()> {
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
            let run = self.append(run)?;
            if run["occurrenceId"].is_string() {
                self.finish_once(&mut state, &run)?;
            }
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
    fn ensure_operational(&self) -> crate::EngineResult<()> {
        if let Some(reason) = &self.inner.damage_reason {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::NotConnected,
                format!(
                    "AmpleFile disabled automations: {reason} Nothing is guessed from damaged authority state."
                ),
            ));
        }
        Ok(())
    }
    pub fn declaration(document: Value) -> crate::EngineResult<Value> {
        let declaration = normalize(document)?;
        Ok(json!({"digest":digest(&declaration)?,"declaration":declaration}))
    }
    /// Settings previews normalized documents without granting authority.
    pub fn review_declaration(root: &Path, declaration: &Value) -> crate::EngineResult<()> {
        check_at_horizon(&declaration["trigger"], now())?;
        let registry = Registry::load(root)?;
        for id in referenced(declaration) {
            if !registry.folders().iter().any(|folder| folder.id == id) {
                return Err(invalid(format!(
                    "The Automation references a Connected Folder that is not registered on this machine ({id})."
                )).into());
            }
        }
        Ok(())
    }
    fn save(&self, file: &Value) -> crate::EngineResult<()> {
        self.ensure_operational()?;
        store::atomic(
            &self.inner.root.join("automations/automations.json"),
            &serde_json::to_vec_pretty(file)?,
        )
        .map_err(Into::into)
    }
    fn append(&self, mut r: Value) -> crate::EngineResult<Value> {
        let mut journal = self.inner.journal.write().recover_poison();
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
    fn visit_receipts(
        &self,
        id: Option<&str>,
        mut visit: impl FnMut(Value),
    ) -> crate::EngineResult<usize> {
        let _journal = self.inner.journal.read().recover_poison();
        let mut damaged = 0;
        for name in ["receipts.1.jsonl", "receipts.jsonl"] {
            let file = match File::open(self.inner.root.join("automations").join(name)) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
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
    pub fn receipts(&self, id: Option<&str>) -> crate::EngineResult<Vec<Value>> {
        let mut rows = Vec::new();
        self.visit_receipts(id, |row| rows.push(row))?;
        Ok(rows)
    }
    pub fn receipt_projection(&self, id: Option<&str>) -> crate::EngineResult<Value> {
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
        Ok(json!({
            "receipts": rows.into_iter().rev().collect::<Vec<_>>(),
            "truncated": truncated,
            "damagedLineCount": damaged
        }))
    }
    pub fn list(&self) -> crate::EngineResult<Vec<Value>> {
        self.ensure_operational()?;
        Ok(lock(&self.inner.state).file["automations"]
            .as_array()
            .ok_or_else(|| invalid("Invalid Automation registry."))?
            .clone())
    }
    pub fn show(&self, id: &str) -> crate::EngineResult<Value> {
        self.ensure_operational()?;
        Ok(record(&lock(&self.inner.state).file, id)?.clone())
    }
    fn folder(&self, id: &str) -> crate::EngineResult<ConnectedFolder> {
        let registry = Registry::load(&self.inner.root)?;
        let f = registry.select(id)?;
        let _ = Registry::repair_identity(&self.inner.root, f);
        if f.id != id || amplefile_core::read_identity(&f.root)?.is_none_or(|m| m.id != f.id) {
            return Err(invalid("The declared Connected Folder identity has changed.").into());
        }
        Ok(f.clone())
    }
    fn check_targets(&self, v: &Value) -> crate::EngineResult<()> {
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
    fn preflight_models(&self, declaration: &Value) -> crate::EngineResult<()> {
        if Self::pinned_models(declaration).next().is_none() {
            return Ok(());
        }
        Self::check_models(declaration, &self.inner.engine.model_catalog(false))
    }
    pub(super) fn check_models(
        declaration: &Value,
        catalog: &[crate::HarnessModels],
    ) -> crate::EngineResult<()> {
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
            ))
            .into());
        }
        Ok(())
    }
    pub fn enable(
        &self,
        receipt: Uuid,
        surface: &str,
        document: Value,
        expected_digest: &str,
    ) -> crate::EngineResult<Value> {
        self.ensure_operational()?;
        let v = normalize(document)?;
        let sum = digest(&v)?;
        if sum != expected_digest {
            return Err(invalid("Automation declaration digest changed.").into());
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
        let rows = next["automations"]
            .as_array_mut()
            .ok_or_else(|| invalid("Invalid Automation registry."))?;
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
                .recover_poison();
        }
        drop(state);
        if !retain_watch && v["trigger"]["kind"] == "files-changed" {
            self.tick_one(&row, now())?;
        }
        Ok(row)
    }
    pub fn disable(&self, receipt: Uuid, surface: &str, id: &str) -> crate::EngineResult<Value> {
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
    fn exact(&self, row: &Value) -> crate::EngineResult<()> {
        match row["health"].as_str() {
            Some("enabled") => {}
            Some("suspended") => {
                return Err(invalid(
                    "This automation is suspended because a referenced Connected Folder was removed; enable it again to resume.",
                ).into());
            }
            Some("completed") => {
                return Err(invalid(
                    "This one-time automation is completed; its scheduled occurrence has already been consumed.",
                ).into());
            }
            _ => {
                return Err(invalid("This automation is off; enable it again to run it.").into());
            }
        }
        let d = crate::automation_declaration::normalize_for_run(row["declaration"].clone())?;
        let sum = digest(&d)?;
        if row["digest"] != sum
            || row["grants"]
                .as_array()
                .and_then(|g| g.last())
                .is_none_or(|g| g["digest"] != sum)
        {
            return Err(
                invalid("Automation declaration no longer matches its enabled digest.").into(),
            );
        }
        for id in referenced(&d) {
            self.folder(id)?;
        }
        Ok(())
    }
    pub fn run(&self, receipt: Uuid, surface: &str, id: &str) -> crate::EngineResult<Value> {
        self.ensure_operational()?;
        self.observe_resume(suspend_offset());
        let mut cause = json!({"kind":"run-now","requestId":receipt});
        if surface != "cli" {
            cause["surface"] = surface.into();
        }
        self.admit(receipt, id, cause)
    }
    fn admit(&self, key: Uuid, id: &str, cause: Value) -> crate::EngineResult<Value> {
        self.admit_locked(key, id, cause, lock(&self.inner.state))
    }
    fn claim_slot(&self, state: &mut State, id: &str, run: &Value) -> crate::EngineResult<()> {
        let Some(slot) = run["cause"]["slotAt"].as_str() else {
            return Ok(());
        };
        let mut next = state.file.clone();
        let row = record_mut(&mut next, id)?;
        if row["digest"] != run["digest"] {
            return Err(invalid("The scheduled Automation changed.").into());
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
    fn skip_one_time(&self, state: &mut State, mut run: Value) -> crate::EngineResult<()> {
        if let Some(existing) = self.run_record(field(&run, "runId")?)?
            && existing["outcome"] == "skipped"
            && existing["occurrenceId"].is_string()
        {
            return self.finish_once(state, &existing);
        }
        run["occurrenceId"] = occurrence_id(
            field(&run, "automationId")?,
            field(&run, "digest")?,
            field(&run["cause"], "slotAt")?,
        )
        .into();
        let run = self.append(run)?;
        self.finish_once(state, &run)
    }
    fn finish_once(&self, state: &mut State, run: &Value) -> crate::EngineResult<()> {
        let id = field(run, "automationId")?;
        let Ok(row) = record(&state.file, id) else {
            return Ok(());
        };
        let trigger = &row["declaration"]["trigger"];
        if row["digest"] != run["digest"]
            || trigger["kind"] != "at"
            || trigger["at"] != run["cause"]["slotAt"]
        {
            return Ok(());
        }
        if row["health"] == "enabled"
            && run["outcome"] == "skipped"
            && trigger["ifMissed"] == "skip"
        {
            self.claim_slot(state, id, run)?;
        }
        let occurrence = &mut record_mut(&mut state.file, id)?["atOccurrence"];
        if occurrence["runId"] != run["runId"] || occurrence["occurrenceId"] != run["occurrenceId"]
        {
            return Ok(());
        }
        if occurrence["finishedAt"].is_null() {
            occurrence["finishedAt"] = run["at"].clone();
            self.save(&state.file)?;
        }
        self.append(json!({
            "scope":"automation","outcome":"completed","automationId":id,
            "digest":run["digest"],"runId":run["runId"],
            "scheduledRunId":run["runId"],"occurrenceId":run["occurrenceId"],
            "detail":"The one-time scheduled occurrence was consumed and reached a terminal outcome.",
        }))?;
        Ok(())
    }
    fn admit_locked<'a>(
        &'a self,
        key: Uuid,
        id: &str,
        cause: Value,
        mut state: std::sync::MutexGuard<'a, State>,
    ) -> crate::EngineResult<Value> {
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
            return Err(invalid("This run id belongs to another Automation.").into());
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
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::WouldBlock,
                suspended,
            ));
        }
        if state.quitting || overlaps {
            return Err(crate::EngineError::with_kind(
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
    ) -> crate::EngineResult<Value> {
        let digest = field(&row, "digest")?.to_owned();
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
                return Err(invalid("Invalid stored Automation id.").into());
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
        let mut admission = json!({
            "scope": "run",
            "outcome": "accepted",
            "automationId": id,
            "runId": run_id,
            "digest": row["digest"],
            "cause": cause,
            "title": row["declaration"]["title"]
        });
        if row["declaration"]["trigger"]["kind"] == "at"
            && let Some(slot) = cause["slotAt"].as_str()
        {
            admission["occurrenceId"] = occurrence_id(id, &digest, slot).into();
        }
        let accepted = self.append(admission)?;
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
                digest,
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
                    Err(crate::EngineError::failure(
                        "Automation executor exited unexpectedly.",
                    ))
                });
                service.finish(&run, ctx, success.map_err(std::io::Error::from));
                service.drain_queue();
            })
        {
            self.finish(&run_id, accepted.clone(), Err(e.into()));
            return self.run_status(&run_id);
        }
        Ok(accepted)
    }
    fn run_record(&self, run: &str) -> crate::EngineResult<Option<Value>> {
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

    pub fn run_status(&self, run: &str) -> crate::EngineResult<Value> {
        self.run_record(run)?
            .ok_or_else(not_found)
            .map_err(Into::into)
    }
    pub fn stop(&self, _receipt: Uuid, _surface: &str, run: &str) -> crate::EngineResult<Value> {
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
                .recover_poison(),
        );
    }
}

impl Automations {
    pub fn has_active_triggers(&self) -> bool {
        lock(&self.inner.state).file["automations"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|r| r["health"] == "enabled" && r["declaration"]["trigger"]["kind"] != "manual")
    }
}
