//! Read, publish and compact request journals. Startup repairs saved state without dispatch.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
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
    #[serde(serialize_with = "serialize_rows")]
    pub(super) records: Vec<RequestRecord>,
    #[serde(serialize_with = "serialize_rows")]
    pub(super) questions: Vec<Question>,
    #[serde(serialize_with = "serialize_rows")]
    pub(super) results: Vec<ResultRecord>,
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
        for suffix in [".1.jsonl", ".jsonl"] {
            let path = g.base.join(format!("requests{suffix}"));
            for row in crate::journal::open_typed_rows::<RequestRecord>(&path)? {
                let row = row?;
                if row
                    .request_id
                    .as_deref()
                    .is_some_and(|id| safe_id(id, "req"))
                {
                    g.index(row)?;
                }
            }
            let path = g.base.join(format!("questions{suffix}"));
            for row in crate::journal::open_typed_rows::<Question>(&path)? {
                let row = row?;
                if let Some(id) = row.question_id.as_deref().filter(|id| safe_id(id, "q")) {
                    g.questions.insert(id.to_owned(), row);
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
    fn index(&mut self, v: RequestRecord) -> io::Result<()> {
        let id = required(&v.request_id, "requestId")?.to_owned();
        for turn in v.turns.iter() {
            if let Some(task) = turn.task_id.as_deref() {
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
                .any(|record| record.request_id.as_deref() == Some(id))
            {
                return Err(invalid("Invalid native request owner."));
            }
            self.mark_native_owner(id)?;
        }
        for result in &change.results {
            let request = required(&result.request_id, "requestId")?;
            let id = required(&result.result_id, "resultId")?;
            if !safe_id(request, "req") || !safe_id(id, "res") {
                return Err(invalid("Invalid result identity."));
            }
            let dir = self.base.join("results").join(request);
            private_dir(&dir)?;
            store::atomic(&dir.join(format!("{id}.json")), &canonical_bytes(result)?)?;
        }
        let journals = ["questions.jsonl", "requests.jsonl"];
        let sizes = [
            append_journal(&self.base.join(journals[0]), &change.questions)?,
            append_journal(&self.base.join(journals[1]), &change.records)?,
        ];
        File::open(&self.base)?.sync_all()?;
        fs::remove_file(&self.pending)?;
        File::open(
            self.pending
                .parent()
                .ok_or_else(|| invalid("Missing request journal folder."))?,
        )?
        .sync_all()?;
        for r in change.records {
            self.index(r)?
        }
        for q in change.questions {
            self.questions
                .insert(required(&q.question_id, "questionId")?.to_owned(), q);
        }
        if sizes[0] > self.compact_after[0] {
            self.compact_after[0] = next_compaction(
                &self.base.join(journals[0]),
                &self.questions,
                sizes[0],
                |q| q.updated_at.as_deref(),
            );
        }
        if sizes[1] > self.compact_after[1] {
            self.compact_after[1] =
                next_compaction(&self.base.join(journals[1]), &self.records, sizes[1], |r| {
                    r.updated_at.as_deref()
                });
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
            v.request_id
                .as_deref()
                .is_some_and(|s| self.owners.join(s).is_file())
        }) {
            for turn in r
                .turns
                .iter()
                .filter(|t| matches!(t.state.as_deref(), Some("accepted" | "running")))
            {
                if let Some(task) = turn.task_id.as_deref().and_then(|s| s.parse().ok()) {
                    tasks.push((required(&r.request_id, "requestId")?.to_owned(), task))
                }
            }
        }
        for (req, task) in tasks {
            match store.get(task) {
                Ok(turn) => self.settle(&turn)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    let mut r = self.records[&req].clone();
                    let at = stamp(now());
                    if let Some(turn) = r
                        .turns
                        .as_mut()
                        .and_then(|ts| ts.iter_mut().find(|t| same_task(t, task)))
                    {
                        turn.state = "interrupted".into();
                        turn.settled_at = at.clone().into();
                        turn.error = "The host exited before dispatch.".into();
                    }
                    r.reconciled_at = at.into();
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
                r.request_id
                    .as_deref()
                    .is_some_and(|s| self.owners.join(s).is_file())
                    && matches!(
                        r.state.as_deref(),
                        Some("working" | "handed_off" | "waiting")
                    )
            })
            .filter_map(|r| r.request_id.as_deref().map(str::to_owned))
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
                row.state.as_deref(),
                Some("working" | "handed_off" | "waiting")
            )
        }) {
            let id = required(&row.request_id, "requestId")?;
            if self.owners.join(id).is_file() {
                continue;
            }
            let continued_here = row
                .turns
                .iter()
                .filter(|turn| turn.role.as_deref() == Some("continuation"))
                .filter_map(|turn| turn.task_id.as_deref()?.parse().ok())
                .any(|task| {
                    store.get(task).is_ok_and(|turn| {
                        turn.request_id.as_deref() == Some(id)
                            && row.owner().conversation_id.as_deref()
                                == Some(turn.request.chat_id.as_str())
                            && row.owner().connected_folder_id.as_deref()
                                == turn.connected_folder_id.as_deref()
                    })
                });
            if continued_here {
                self.mark_native_owner(id)?;
            }
        }
        Ok(())
    }

    fn recover_released(&mut self, store: &Store) -> io::Result<()> {
        let mut requests: Vec<_> = self
            .records
            .values()
            .filter(|row| {
                row.schema.as_deref() == Some("amplefile.request.v1")
                    && row
                        .request_id
                        .as_deref()
                        .is_some_and(|id| !self.owners.join(id).is_file())
                    && matches!(
                        row.state.as_deref(),
                        Some("working" | "handed_off" | "waiting")
                    )
            })
            .collect();
        requests.sort_unstable_by_key(|row| {
            (
                std::cmp::Reverse(row.depth.as_ref()),
                row.created_at.as_deref(),
                row.request_id.as_deref(),
            )
        });
        let wanted = requests
            .iter()
            .flat_map(|row| row.turns.iter())
            .filter(|turn| matches!(turn.state.as_deref(), Some("running" | "accepted")))
            .filter_map(|turn| turn.task_id.as_deref())
            .collect();
        let journal = store.journal.latest_for(&wanted)?;
        let requests: Vec<_> = requests
            .iter()
            .filter_map(|row| row.request_id.as_deref().map(str::to_owned))
            .collect();
        let at = stamp(now());
        for request in requests {
            let mut row = self.records[&request].clone();
            if !matches!(
                row.state.as_deref(),
                Some("working" | "handed_off" | "waiting")
            ) || row.reconciled_at.as_deref().is_some()
                && !row
                    .turns
                    .iter()
                    .any(|turn| matches!(turn.state.as_deref(), Some("running" | "accepted")))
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
    row: &mut RequestRecord,
    journal: &HashMap<String, crate::turn_journal::ReleasedTurn>,
    at: &str,
) -> io::Result<()> {
    const INTERRUPTED: &str = "AmpleFile closed before this turn finished.";
    let scope = row
        .owner()
        .connected_folder_id
        .as_deref()
        .unwrap_or("amplefile-agent")
        .to_owned();
    let chat = required(&row.owner().conversation_id, "conversationId")?.to_owned();
    if let Some(turns) = row.turns.as_mut() {
        for turn in turns
            .iter_mut()
            .filter(|turn| matches!(turn.state.as_deref(), Some("running" | "accepted")))
        {
            let recovered = turn
                .task_id
                .as_deref()
                .and_then(|task| journal.get(task))
                .filter(|turn| {
                    turn.connected_folder_id.as_deref() == Some(scope.as_str())
                        && turn.conversation_id.as_deref() == Some(chat.as_str())
                        && matches!(
                            turn.status.as_deref(),
                            Some("succeeded" | "failed" | "aborted" | "interrupted")
                        )
                });
            if let Some(recovered) = recovered {
                turn.state = recovered.status.clone().into();
                turn.settled_at = recovered.updated_at.as_deref().unwrap_or(at).into();
                if let Some(message) = &recovered.message_id {
                    turn.message_id = message.clone().into();
                }
                if let Some(error) = &recovered.error {
                    turn.error = error.clone().into();
                }
                if let Some(meter) = &recovered.usage {
                    row.usage.get_or_insert_default().accumulate(meter);
                }
            } else {
                turn.state = "interrupted".into();
                turn.settled_at = at.into();
                turn.error = INTERRUPTED.into();
            }
        }
    }
    if row.usage.is_missing() {
        row.usage = Field::Null;
    }
    if let Some(jobs) = row.jobs.as_mut() {
        for job in jobs
            .iter_mut()
            .filter(|job| job.state.as_deref() == Some("running"))
        {
            job.state = "interrupted".into();
            job.settled_at = at.into();
        }
    }
    if row
        .turns
        .iter()
        .next()
        .and_then(|turn| turn.state.as_deref())
        == Some("interrupted")
        && let Some(child) = row.engine_child.as_mut()
    {
        child.status = "interrupted".into();
        child.summary = INTERRUPTED.into();
    }
    if row.continuation_state.as_deref() == Some("pending") {
        row.continuation_state = "failed".into();
    }
    row.reconciled_at = at.into();
    row.updated_at = at.into();
    Ok(())
}

/// Keep the native record encoding, even when another crate enables
/// serde_json's insertion-order support through Cargo feature unification.
fn canonical_row(record: &impl Serialize) -> serde_json::Result<Value> {
    let mut row = serde_json::to_value(record)?;
    row.sort_all_objects();
    Ok(row)
}

fn canonical_bytes(record: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&canonical_row(record)?)
}

// The pending transaction has a fixed outer field order and canonical rows.
fn serialize_rows<T: Serialize, S: serde::Serializer>(
    rows: &[T],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let rows = rows
        .iter()
        .map(canonical_row)
        .collect::<serde_json::Result<Vec<_>>>()
        .map_err(serde::ser::Error::custom)?;
    rows.serialize(serializer)
}

fn append_journal(path: &Path, rows: &[impl Serialize]) -> io::Result<u64> {
    if rows.is_empty() {
        return Ok(0);
    }
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)?;
    if file.metadata()?.len() > 0 {
        file.seek(SeekFrom::End(-1))?;
        let mut last = [0];
        file.read_exact(&mut last)?;
        if last[0] != b'\n' {
            file.write_all(b"\n")?;
        }
    }
    for row in rows {
        file.write_all(&canonical_bytes(row)?)?;
        file.write_all(b"\n")?;
    }
    file.sync_all()?;
    Ok(file.metadata()?.len())
}

fn next_compaction<T: Serialize>(
    path: &Path,
    records: &BTreeMap<String, T>,
    size: u64,
    updated_at: impl Fn(&T) -> Option<&str>,
) -> u64 {
    let size = match compact_journal(path, records, updated_at) {
        Ok(size) => size,
        Err(error) => {
            // Appends are already durable. Schedule a later retry without
            // reporting an accepted action as failed.
            eprintln!("AmpleFile could not compact {}: {error}", path.display());
            size
        }
    };
    JOURNAL_COMPACT_BYTES.max(size.saturating_add(JOURNAL_COMPACT_BYTES / 2))
}

fn compact_journal<T: Serialize>(
    path: &Path,
    records: &BTreeMap<String, T>,
    updated_at: impl Fn(&T) -> Option<&str>,
) -> io::Result<u64> {
    // Only readable, validated records enter the maps. Compaction drops
    // unparseable lines from the active generation.
    let mut rows: Vec<_> = records.iter().collect();
    rows.sort_unstable_by_key(|(id, row)| (updated_at(row), *id));
    amplefile_core::write_atomic_with(path, |snapshot| {
        for (_, row) in rows {
            snapshot.write_all(&canonical_bytes(row)?)?;
            snapshot.write_all(b"\n")?;
        }
        Ok(snapshot.metadata()?.len())
    })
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
            .retain(|_, q| q.request_id.as_deref().is_none_or(|id| !ids.contains(id)));
        remove(path, false)?;
        File::open(
            path.parent()
                .ok_or_else(|| invalid("Missing request retention folder."))?,
        )?
        .sync_all()?;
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
        let mut families = BTreeMap::<&str, Vec<&RequestRecord>>::new();
        for r in self.records.values() {
            if let Some(root) = r.root_id.as_deref() {
                families.entry(root).or_default().push(r);
            }
        }
        let eligible = |r: &&RequestRecord| {
            matches!(
                r.state.as_deref(),
                Some("done" | "partial" | "failed" | "stopped" | "expired")
            ) && r
                .settled_at
                .as_deref()
                .and_then(time)
                .is_some_and(|t| t <= cutoff)
                && r.turns
                    .iter()
                    .all(|t| !matches!(t.state.as_deref(), Some("accepted" | "running")))
                && r.jobs.iter().all(|j| {
                    j.state.as_deref() != Some("running")
                        && j.settled_at
                            .as_deref()
                            .and_then(time)
                            .is_some_and(|t| t <= cutoff)
                })
                && r.question_ids.iter().all(|id| {
                    self.questions
                        .get(id)
                        .is_none_or(|q| q.state.as_deref() != Some("open"))
                })
        };
        let ids = families
            .values()
            .filter(|group| group.iter().all(eligible))
            .flat_map(|group| group.iter().filter_map(|r| r.request_id.as_deref()))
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
        assert_eq!(
            graph.questions[qid].continuation_task_id.as_deref(),
            Some(task.to_string().as_str())
        );

        let mut request = graph.records[rid].clone();
        request.turns.as_mut().expect("request turns")[1].state = "succeeded".into();
        request.continuation_state = "pending".into();
        request.reconciled_at = Field::Null;
        graph.commit(Changes {
            records: vec![request],
            ..Default::default()
        })?;
        drop(graph);
        let reopened = Graph::open(&store, None)?;
        assert_eq!(
            reopened.records[rid].continuation_state.as_deref(),
            Some("pending")
        );
        assert_eq!(reopened.records[rid].state.as_deref(), Some("working"));
        assert_eq!(reopened.records[rid].turns.iter().len(), 2);
        record.request_id = Some(rid.into());
        record.status = TurnStatus::Succeeded;
        store.save(&record)?;
        fs::remove_file(reopened.owners.join(rid))?;
        drop(reopened);
        let repaired = Graph::open(&store, None)?;
        assert!(repaired.owners.join(rid).is_file());
        assert_eq!(
            repaired.records[rid].continuation_state.as_deref(),
            Some("pending")
        );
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
                records: vec![serde_json::from_value(json!({
                    "schema":"amplefile.request.v1","requestId":updated,"state":"done","updatedAt":stamp,
                    "owner":{"conversationId":"live"},"content":format!("{revision}: {large_content}")
                }))?],
                questions: vec![serde_json::from_value(json!({
                    "schema":"amplefile.question.v1","questionId":question,"requestId":updated,
                    "updatedAt":stamp,"state":"answered","answer":format!("{revision}: {large_content}")
                }))?],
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
        assert_eq!(
            reopened.records[old].owner().conversation_id.as_deref(),
            Some("retained")
        );
        let content = format!("24: {large_content}");
        assert_eq!(
            reopened.records[updated].content.as_deref(),
            Some(content.as_str())
        );
        assert_eq!(
            reopened.questions[question].answer.as_deref(),
            Some(content.as_str())
        );
        Ok(())
    }
}

#[cfg(test)]
mod codec_tests {
    use super::*;

    #[test]
    fn recorded_release_rows_round_trip_in_the_existing_native_encoding() -> io::Result<()> {
        fn check<T: serde::de::DeserializeOwned + Serialize>(source: &str) -> io::Result<()> {
            for line in source.lines() {
                let mut before: Value = serde_json::from_str(line)?;
                before.sort_all_objects();
                let typed: T = serde_json::from_str(line)?;
                assert_eq!(canonical_bytes(&typed)?, serde_json::to_vec(&before)?);
            }
            Ok(())
        }

        check::<RequestRecord>(include_str!(
            "../../tests/fixtures/request-journal-0.4.1/requests.jsonl"
        ))?;
        check::<Question>(include_str!(
            "../../tests/fixtures/request-journal-0.4.1/questions.jsonl"
        ))?;
        let source = include_str!("../../tests/fixtures/request-journal-0.4.1/result.json");
        let result: ResultRecord = serde_json::from_str(source)?;
        let mut before: Value = serde_json::from_str(source)?;
        before.sort_all_objects();
        assert_eq!(canonical_bytes(&result)?, serde_json::to_vec(&before)?);
        Ok(())
    }

    #[test]
    fn preserved_fields_survive_the_request_transaction_and_compaction_codec() -> io::Result<()> {
        let canonical = br#"{"records":[{"jobs":[{"exitCode":null,"jobId":"job-20260101000000-22222222","state":"running"}],"owner":{"conversationId":"sample"},"parentRequestId":null,"requestId":"req-20260101000000-11111111","state":"waiting","usage":{"amountUsd":0}}],"questions":[{"answer":null,"continuationTaskId":null,"questionId":"q-20260101000000-11111111","releaseDetail":{"a":1,"z":2},"state":"open"}],"results":[{"envelope":{"data":{"source":["sample",null]},"outcome":"partial","summary":"Saved work."},"resultId":"res-20260101000000-11111111"}]}"#;
        let transaction: Changes = serde_json::from_slice(canonical)?;
        assert!(transaction.records[0].parent_request_id.is_null());
        assert!(transaction.records[0].parent_task_id.is_missing());
        assert_eq!(serde_json::to_vec(&transaction)?, canonical);
        Ok(())
    }
}
