//! Read, publish and compact request journals. Startup repairs saved state without dispatch.
use super::{Graph, Store, invalid, now, rows, safe_id, same_task, stamp, store, string};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
};

const JOURNAL_COMPACT_BYTES: u64 = 8 * 1024 * 1024;

fn private_dir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(dir)
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Changes {
    pub(super) records: Vec<Value>,
    pub(super) questions: Vec<Value>,
    pub(super) results: Vec<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) native_owner: Option<String>,
}

impl Graph {
    pub fn open(store: &Store, provider_budget_usd: Option<f64>) -> io::Result<Self> {
        let mut g = Self {
            provider_budget_usd,
            base: store.base.join("requests"),
            pending: store.root.join("request-transaction.json"),
            owners: store.root.join("request-owners"),
            records: BTreeMap::new(),
            questions: BTreeMap::new(),
            tasks: HashMap::new(),
            compact_after: [JOURNAL_COMPACT_BYTES; 2],
        };
        private_dir(&g.base)?;
        private_dir(&g.owners)?;
        for (journal, key, kind) in [
            ("requests", "requestId", "req"),
            ("questions", "questionId", "q"),
        ] {
            for suffix in [".1.jsonl", ".jsonl"] {
                let path = g.base.join(format!("{journal}{suffix}"));
                let file = match File::open(path) {
                    Ok(f) => f,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(e),
                };
                for line in BufReader::new(file).lines() {
                    let line = line?;
                    if let Ok(v) = serde_json::from_str::<Value>(&line)
                        && v[key].as_str().is_some_and(|s| safe_id(s, kind))
                    {
                        if key == "requestId" {
                            g.index(v)?
                        } else {
                            g.questions.insert(string(&v, key)?, v);
                        }
                    }
                }
            }
        }
        g.recover_pending()?;
        let purge = g.pending.with_file_name("request-purge.json");
        if purge.try_exists()? {
            g.resume_purge(&purge)?;
        }
        g.recover(store)?;
        Ok(g)
    }
    pub(crate) fn recover_pending(&mut self) -> io::Result<()> {
        if self.pending.try_exists()? {
            let change: Changes = serde_json::from_reader(File::open(&self.pending)?)?;
            self.apply(change)?;
        }
        Ok(())
    }
    fn index(&mut self, v: Value) -> io::Result<()> {
        let id = string(&v, "requestId")?;
        for turn in rows(&v, "turns") {
            if let Some(task) = turn["taskId"].as_str() {
                self.tasks.insert(task.to_owned(), id.clone());
            }
        }
        self.records.insert(id, v);
        Ok(())
    }
    fn apply(&mut self, change: Changes) -> io::Result<()> {
        if let Some(id) = change.native_owner.as_deref() {
            if !change
                .records
                .iter()
                .any(|record| record["requestId"] == id)
            {
                return Err(invalid("Invalid native request owner."));
            }
            self.mark_native_owner(id)?;
        }
        for result in &change.results {
            let request = string(result, "requestId")?;
            let id = string(result, "resultId")?;
            if !safe_id(&request, "req") || !safe_id(&id, "res") {
                return Err(invalid("Invalid result identity."));
            }
            let dir = self.base.join("results").join(request);
            private_dir(&dir)?;
            store::atomic(
                &dir.join(format!("{id}.json")),
                &serde_json::to_vec(result)?,
            )?;
        }
        let journals = ["questions.jsonl", "requests.jsonl"];
        let mut sizes = [0; 2];
        for (index, rows) in [&change.questions, &change.records].into_iter().enumerate() {
            if rows.is_empty() {
                continue;
            }
            let mut f = OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .mode(0o600)
                .open(self.base.join(journals[index]))?;
            if f.metadata()?.len() > 0 {
                f.seek(SeekFrom::End(-1))?;
                let mut last = [0];
                f.read_exact(&mut last)?;
                if last[0] != b'\n' {
                    f.write_all(b"\n")?;
                }
            }
            for record in rows {
                serde_json::to_writer(&f, record)?;
                f.write_all(b"\n")?;
            }
            f.sync_all()?;
            sizes[index] = f.metadata()?.len();
        }
        File::open(&self.base)?.sync_all()?;
        fs::remove_file(&self.pending)?;
        File::open(self.pending.parent().ok_or_else(|| invalid("Missing request journal folder."))?)?.sync_all()?;
        for r in change.records {
            self.index(r)?
        }
        for q in change.questions {
            self.questions.insert(string(&q, "questionId")?, q);
        }
        for (index, records) in [&self.questions, &self.records].into_iter().enumerate() {
            if sizes[index] <= self.compact_after[index] {
                continue;
            }
            let path = self.base.join(journals[index]);
            let size = match compact_journal(&path, records) {
                Ok(size) => size,
                Err(error) => {
                    // The appended update is already durable. Shape a later retry
                    // without telling the caller that its accepted action failed.
                    eprintln!("AmpleFile could not compact {}: {error}", journals[index]);
                    sizes[index]
                }
            };
            self.compact_after[index] =
                JOURNAL_COMPACT_BYTES.max(size.saturating_add(JOURNAL_COMPACT_BYTES / 2));
        }
        Ok(())
    }
    pub(super) fn commit(&mut self, c: Changes) -> io::Result<()> {
        if self.pending.exists() {
            return Err(io::Error::other(
                "Restart the Engine to recover the interrupted request update.",
            ));
        }
        store::atomic(&self.pending, &serde_json::to_vec(&c)?)?;
        self.apply(c)
    }

    fn recover(&mut self, store: &Store) -> io::Result<()> {
        self.repair_native_owners(store)?;
        let mut tasks = vec![];
        for r in self.records.values().filter(|v| {
            v["requestId"]
                .as_str()
                .is_some_and(|s| self.owners.join(s).is_file())
        }) {
            for turn in rows(r, "turns")
                .filter(|t| matches!(t["state"].as_str(), Some("accepted" | "running")))
            {
                if let Some(task) = turn["taskId"].as_str().and_then(|s| s.parse().ok()) {
                    tasks.push((string(r, "requestId")?, task))
                }
            }
        }
        for (req, task) in tasks {
            match store.get(task) {
                Ok(turn) => self.settle(&turn)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    let mut r = self.records[&req].clone();
                    let at = stamp(now());
                    if let Some(turn) = r["turns"]
                        .as_array_mut()
                        .and_then(|ts| ts.iter_mut().find(|t| same_task(t, task)))
                    {
                        turn["state"] = "interrupted".into();
                        turn["settledAt"] = json!(at);
                        turn["error"] = "The host exited before dispatch.".into();
                    }
                    r["reconciledAt"] = json!(at);
                    self.commit(Changes {
                        records: vec![r],
                        ..Default::default()
                    })?;
                    self.refresh(&req)?;
                }
                Err(e) => return Err(e),
            }
        }
        let ids = self
            .records
            .values()
            .filter(|r| {
                r["requestId"]
                    .as_str()
                    .is_some_and(|s| self.owners.join(s).is_file())
                    && matches!(
                        r["state"].as_str(),
                        Some("working" | "handed_off" | "waiting")
                    )
            })
            .filter_map(|r| r["requestId"].as_str().map(str::to_owned))
            .collect::<Vec<_>>();
        for id in ids {
            self.refresh(&id)?
        }
        self.recover_released(store)
    }

    pub(super) fn mark_native_owner(&self, id: &str) -> io::Result<()> {
        if !safe_id(id, "req") {
            return Err(invalid("Invalid native request owner."));
        }
        let path = self.owners.join(id);
        if !path.is_file() {
            store::atomic(&path, b"")?;
        }
        Ok(())
    }

    fn repair_native_owners(&self, store: &Store) -> io::Result<()> {
        // An earlier preview could continue an imported request without
        // claiming it. A matching saved native turn proves the continuation.
        for row in self.records.values().filter(|row| {
            matches!(
                row["state"].as_str(),
                Some("working" | "handed_off" | "waiting")
            )
        }) {
            let id = string(row, "requestId")?;
            if self.owners.join(&id).is_file() {
                continue;
            }
            let continued_here = rows(row, "turns")
                .filter(|turn| turn["role"] == "continuation")
                .filter_map(|turn| turn["taskId"].as_str()?.parse().ok())
                .any(|task| {
                    store.get(task).is_ok_and(|turn| {
                        turn.request_id.as_deref() == Some(id.as_str())
                            && row["owner"]["conversationId"] == turn.request.chat_id
                            && row["owner"]["connectedFolderId"].as_str()
                                == turn.connected_folder_id.as_deref()
                    })
                });
            if continued_here {
                self.mark_native_owner(&id)?;
            }
        }
        Ok(())
    }

    fn recover_released(&mut self, store: &Store) -> io::Result<()> {
        let mut requests: Vec<_> = self
            .records
            .values()
            .filter(|row| {
                row["schema"] == "amplefile.request.v1"
                    && row["requestId"]
                        .as_str()
                        .is_some_and(|id| !self.owners.join(id).is_file())
                    && matches!(
                        row["state"].as_str(),
                        Some("working" | "handed_off" | "waiting")
                    )
            })
            .collect();
        requests.sort_unstable_by_key(|row| {
            (
                std::cmp::Reverse(row["depth"].as_u64()),
                row["createdAt"].as_str(),
                row["requestId"].as_str(),
            )
        });
        let wanted = requests
            .iter()
            .flat_map(|row| rows(row, "turns"))
            .filter(|turn| matches!(turn["state"].as_str(), Some("running" | "accepted")))
            .filter_map(|turn| turn["taskId"].as_str())
            .collect();
        let journal = store.journal.latest_for(&wanted)?;
        let requests: Vec<_> = requests
            .iter()
            .filter_map(|row| row["requestId"].as_str().map(str::to_owned))
            .collect();
        let at = stamp(now());
        for request in requests {
            let mut row = self.records[&request].clone();
            if !matches!(
                row["state"].as_str(),
                Some("working" | "handed_off" | "waiting")
            ) || row["reconciledAt"].as_str().is_some()
                && !rows(&row, "turns")
                    .any(|turn| matches!(turn["state"].as_str(), Some("running" | "accepted")))
            {
                continue;
            }
            reconcile_released_request(&mut row, &journal, &at)?;
            self.commit(Changes {
                records: vec![row],
                ..Default::default()
            })?;
            self.refresh(&request)?;
        }
        Ok(())
    }
}

fn reconcile_released_request(
    row: &mut Value,
    journal: &HashMap<String, Value>,
    at: &str,
) -> io::Result<()> {
    const INTERRUPTED: &str = "AmpleFile closed before this turn finished.";
    let scope = row["owner"]["connectedFolderId"]
        .as_str()
        .unwrap_or("amplefile-agent")
        .to_owned();
    let chat = string(&row["owner"], "conversationId")?;
    let mut usage = row["usage"].clone();
    if let Some(turns) = row["turns"].as_array_mut() {
        for turn in turns
            .iter_mut()
            .filter(|turn| matches!(turn["state"].as_str(), Some("running" | "accepted")))
        {
            let recovered = turn["taskId"]
                .as_str()
                .and_then(|task| journal.get(task))
                .filter(|turn| {
                    turn["connectedFolderId"] == scope
                        && turn["conversationId"] == chat
                        && matches!(
                            turn["status"].as_str(),
                            Some("succeeded" | "failed" | "aborted" | "interrupted")
                        )
                });
            if let Some(recovered) = recovered {
                turn["state"] = recovered["status"].clone();
                turn["settledAt"] = recovered["updatedAt"].as_str().unwrap_or(at).into();
                for field in ["messageId", "error"] {
                    if recovered[field].is_string() {
                        turn[field] = recovered[field].clone();
                    }
                }
                if let Ok(meter) = serde_json::from_value(recovered["usage"].clone()) {
                    crate::usage::accumulate(&mut usage, &meter);
                }
            } else {
                turn["state"] = "interrupted".into();
                turn["settledAt"] = at.into();
                turn["error"] = INTERRUPTED.into();
            }
        }
    }
    row["usage"] = usage;
    if let Some(jobs) = row["jobs"].as_array_mut() {
        for job in jobs.iter_mut().filter(|job| job["state"] == "running") {
            job["state"] = "interrupted".into();
            job["settledAt"] = at.into();
        }
    }
    if row["engineChild"].is_object() && row["turns"][0]["state"] == "interrupted" {
        row["engineChild"]["status"] = "interrupted".into();
        row["engineChild"]["summary"] = INTERRUPTED.into();
    }
    if row["continuationState"] == "pending" {
        row["continuationState"] = "failed".into();
    }
    row["reconciledAt"] = at.into();
    row["updatedAt"] = at.into();
    Ok(())
}

fn compact_journal(path: &Path, records: &BTreeMap<String, Value>) -> io::Result<u64> {
    // Only readable, validated records enter the maps. Compaction drops
    // unparseable lines from the active generation.
    let directory = path
        .parent()
        .ok_or_else(|| invalid("Missing request journal directory."))?;
    let mut snapshot = tempfile::NamedTempFile::new_in(directory)?;
    let mut rows: Vec<_> = records.iter().collect();
    rows.sort_unstable_by_key(|(id, row)| (row["updatedAt"].as_str(), *id));
    for (_, row) in rows {
        serde_json::to_writer(&mut snapshot, row)?;
        snapshot.write_all(b"\n")?;
    }
    snapshot.as_file().sync_all()?;
    let size = snapshot.as_file().metadata()?.len();
    snapshot.persist(path)?;
    File::open(directory)?.sync_all()?;
    Ok(size)
}

impl Graph {
    fn resume_purge(&mut self, path: &Path) -> io::Result<usize> {
        use crate::retention::{discard, remove};
        use std::collections::BTreeSet;
        let ids: BTreeSet<String> = serde_json::from_reader(File::open(path)?)?;
        if ids.iter().any(|id| !safe_id(id, "req")) {
            return Err(invalid("Invalid retained request identity."));
        }
        for suffix in [".1.jsonl", ".jsonl"] {
            discard(
                &self.base.join(format!("questions{suffix}")),
                &ids,
                "requestId",
            )?;
            discard(
                &self.base.join(format!("requests{suffix}")),
                &ids,
                "requestId",
            )?;
        }
        for id in &ids {
            remove(&self.base.join("results").join(id), true)?;
            remove(&self.owners.join(id), false)?;
            self.records.remove(id);
        }
        self.tasks.retain(|_, rid| !ids.contains(rid));
        self.questions
            .retain(|_, q| q["requestId"].as_str().is_none_or(|id| !ids.contains(id)));
        remove(path, false)?;
        File::open(path.parent().ok_or_else(|| invalid("Missing request retention folder."))?)?.sync_all()?;
        Ok(ids.len())
    }
    pub fn purge(&mut self, cutoff: u64) -> io::Result<usize> {
        use crate::retention::time;
        let path = self.pending.with_file_name("request-purge.json");
        if path.try_exists()? {
            return self.resume_purge(&path);
        }
        if self.pending.try_exists()? {
            return Err(invalid("A request transaction needs recovery."));
        }
        let mut families = BTreeMap::<&str, Vec<&Value>>::new();
        for r in self.records.values() {
            if let Some(root) = r["rootId"].as_str() {
                families.entry(root).or_default().push(r);
            }
        }
        let eligible = |r: &&Value| {
            matches!(
                r["state"].as_str(),
                Some("done" | "partial" | "failed" | "stopped" | "expired")
            ) && time(&r["settledAt"]).is_some_and(|t| t <= cutoff)
                && rows(r, "turns")
                    .all(|t| !matches!(t["state"].as_str(), Some("accepted" | "running")))
                && rows(r, "jobs").all(|j| {
                    j["state"] != "running" && time(&j["settledAt"]).is_some_and(|t| t <= cutoff)
                })
                && rows(r, "questionIds").all(|id| {
                    id.as_str()
                        .and_then(|s| self.questions.get(s))
                        .is_none_or(|q| q["state"] != "open")
                })
        };
        let ids = families
            .values()
            .filter(|group| group.iter().all(eligible))
            .flat_map(|group| group.iter().filter_map(|r| r["requestId"].as_str()))
            .collect::<Vec<_>>();
        if ids.is_empty() {
            return Ok(0);
        }
        store::atomic(&path, &serde_json::to_vec(&ids)?)?;
        self.resume_purge(&path)
    }
}

#[cfg(test)]
mod journal_tests {
    use super::*;
    use crate::{TurnRecord, TurnStatus, Uuid, requests::Admission};

    #[test]
    fn a_release_request_continued_natively_keeps_its_pending_work_after_restart() -> io::Result<()>
    {
        let fixture = tempfile::tempdir()?;
        let store = Store::open(fixture.path())?;
        let journal = fixture.path().join("requests");
        fs::create_dir(&journal)?;
        let rid = "req-20260101000000-11111111";
        let qid = "q-20260101000000-22222222";
        let old = Uuid::new_v4();
        let task = Uuid::new_v4();
        let at = stamp(now());
        let chat = "chat-imported";
        fs::write(
            journal.join("requests.jsonl"),
            format!(
                "{}\n",
                json!({
                    "schema":"amplefile.request.v1","requestId":rid,"rootId":rid,
                    "owner":{"conversationId":chat},"state":"waiting","createdAt":at,
                    "turns":[{"taskId":old,"state":"succeeded","role":"origin"}],
                    "questionIds":[qid],"continuationCount":0
                })
            ),
        )?;
        fs::write(
            journal.join("questions.jsonl"),
            format!(
                "{}\n",
                json!({
                    "schema":"amplefile.request-question.v1","questionId":qid,"requestId":rid,
                    "taskId":old,"state":"open","respondent":"person","text":"Continue?"
                })
            ),
        )?;
        let mut graph = Graph::open(&store, None)?;
        assert!(!graph.owners.join(rid).exists());
        let mut record: TurnRecord = serde_json::from_value(json!({
            "request":{"id":task,"chatId":chat,"cwd":fixture.path(),"harness":"codex",
                "prompt":"Yes, continue."},"status":"running","reply":"","startedAtMs":now(),"isAgent":true
        }))?;
        assert_eq!(
            graph.begin(
                &record,
                &Admission::Root {
                    picture: false,
                    surface: "main-window",
                    parent: None,
                    automation_title: None,
                }
            )?,
            rid
        );
        assert!(graph.owners.join(rid).is_file());
        assert_eq!(graph.questions[qid]["continuationTaskId"], json!(task));

        let mut request = graph.records[rid].clone();
        request["turns"][1]["state"] = "succeeded".into();
        request["continuationState"] = "pending".into();
        request["reconciledAt"] = Value::Null;
        graph.commit(Changes {
            records: vec![request],
            ..Default::default()
        })?;
        drop(graph);
        let reopened = Graph::open(&store, None)?;
        assert_eq!(reopened.records[rid]["continuationState"], "pending");
        assert_eq!(reopened.records[rid]["state"], "working");
        assert_eq!(reopened.records[rid]["turns"].as_array().unwrap().len(), 2);
        record.request_id = Some(rid.into());
        record.status = TurnStatus::Succeeded;
        store.save(&record)?;
        fs::remove_file(reopened.owners.join(rid))?;
        drop(reopened);
        let repaired = Graph::open(&store, None)?;
        assert!(repaired.owners.join(rid).is_file());
        assert_eq!(repaired.records[rid]["continuationState"], "pending");
        Ok(())
    }

    #[test]
    fn compaction_keeps_latest_requests_questions_and_rotated_release_history() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let store = Store::open(scratch.path())?;
        let base = scratch.path().join("requests");
        fs::create_dir(&base)?;
        let old = "req-20260101000000-44444444";
        let updated = "req-20260101000000-55555555";
        let question = "q-20260101000000-22222222";
        let stamp = "2026-01-01T00:00:00.000Z";
        fs::write(
            base.join("requests.1.jsonl"),
            format!(
                "{}\n",
                json!({
                    "schema":"amplefile.request.v1","requestId":old,"state":"done","updatedAt":stamp,
                    "owner":{"conversationId":"retained"}
                })
            ),
        )?;
        let mut graph = Graph::open(&store, None)?;
        fs::write(base.join("requests.jsonl"), b"unparseable request line\n")?;
        let large_content = "a".repeat(350_000);
        for revision in 0..25 {
            graph.commit(Changes {
                records: vec![json!({
                    "schema":"amplefile.request.v1","requestId":updated,"state":"done","updatedAt":stamp,
                    "owner":{"conversationId":"live"},"content":format!("{revision}: {large_content}")
                })],
                questions: vec![json!({
                    "schema":"amplefile.question.v1","questionId":question,"requestId":updated,
                    "updatedAt":stamp,"state":"answered","answer":format!("{revision}: {large_content}")
                })],
                ..Default::default()
            })?;
        }
        for name in ["requests.jsonl", "questions.jsonl"] {
            assert!(fs::metadata(base.join(name))?.len() < 1_000_000);
        }
        assert!(
            !fs::read_to_string(base.join("requests.jsonl"))?.contains("unparseable request line")
        );
        drop(graph);
        let reopened = Graph::open(&store, None)?;
        assert_eq!(reopened.records.len(), 2);
        assert_eq!(reopened.records[old]["owner"]["conversationId"], "retained");
        let content = format!("24: {large_content}");
        assert_eq!(reopened.records[updated]["content"], content);
        assert_eq!(reopened.questions[question]["answer"], content);
        Ok(())
    }
}
