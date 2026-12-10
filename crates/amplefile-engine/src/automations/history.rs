//! The window follows durable run and step receipts. Reopening Settings also reads older runs.
use super::{Automations, receipt};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs, io,
    os::unix::fs::MetadataExt,
};

type JournalStamps = [Option<(u64, u64, i64, i64)>; 2];

#[derive(Default)]
pub(super) struct Cache {
    key: Option<(String, JournalStamps)>,
    history: Value,
    latest: Option<(JournalStamps, HashSet<String>, HashMap<String, Value>)>,
}

impl Automations {
    fn journal_stamps(&self) -> crate::EngineResult<JournalStamps> {
        let mut stamps = [None; 2];
        for (index, name) in ["receipts.1.jsonl", "receipts.jsonl"].iter().enumerate() {
            match fs::metadata(self.inner.root.join("automations").join(name)) {
                Ok(m) => stamps[index] = Some((m.ino(), m.len(), m.mtime(), m.mtime_nsec())),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(stamps)
    }

    pub(super) fn last_settled_runs(
        &self,
        automations: &[Value],
    ) -> crate::EngineResult<HashMap<String, Value>> {
        let stamps = self.journal_stamps()?;
        let ids: HashSet<_> = automations
            .iter()
            .filter_map(|row| row["declaration"]["id"].as_str().map(str::to_owned))
            .collect();
        let mut cache = crate::lock(&self.inner.history);
        if let Some((cached, cached_ids, summaries)) = &cache.latest
            && *cached == stamps
            && *cached_ids == ids
        {
            return Ok(summaries.clone());
        }
        let mut latest = HashMap::new();
        self.visit_receipts(None, |run| {
            if run["scope"] != "run"
                || matches!(run["outcome"].as_str(), Some("accepted" | "queued"))
            {
                return;
            }
            let Some(id) = run["automationId"].as_str().filter(|id| ids.contains(*id)) else {
                return;
            };
            let Some(start) = run["startedAt"].as_str().or_else(|| run["at"].as_str()) else {
                return;
            };
            let value = latest.entry(id.to_owned()).or_insert(Value::Null);
            if value["startedAt"].as_str().is_none_or(|old| old <= start) {
                *value =
                    json!({"startedAt":start,"outcome":run["outcome"],"partial":run["partial"]});
            }
        })?;
        cache.latest = Some((stamps, ids, latest.clone()));
        Ok(latest)
    }

    pub fn settings_history(&self, id: &str) -> crate::EngineResult<Value> {
        let stamp = self.journal_stamps()?;
        let key = (id.to_owned(), stamp);
        let mut cache = crate::lock(&self.inner.history);
        if cache.key.as_ref() == Some(&key) {
            return Ok(cache.history.clone());
        }
        let mut receipts = VecDeque::new();
        let mut truncated = false;
        let mut last_catch_up = Value::Null;
        let damaged = self.visit_receipts(Some(id), |row| {
            if receipts.len() == 500 {
                receipts.pop_front();
                truncated = true;
            }
            let mut projected = receipt::project(&row);
            if row["scope"] == "run"
                && row["outcome"] == "accepted"
                && projected["cause"]["catchUp"].is_object()
            {
                last_catch_up = projected["cause"]["catchUp"].clone();
                last_catch_up["at"] = row["at"].clone();
            }
            if let Some(items) = projected["placeholders"].as_array() {
                projected["filledNames"] = json!(
                    items
                        .iter()
                        .filter_map(|v| v["name"].as_str())
                        .collect::<Vec<_>>()
                );
            }
            if let Some(obj) = projected.as_object_mut() {
                obj.remove("placeholders");
                obj.remove("sourcePaths");
            }
            receipts.push_back(projected);
        })?;
        cache.history = history(receipts, truncated, damaged);
        cache.history["lastCatchUp"] = last_catch_up;
        cache.key = Some(key);
        Ok(cache.history.clone())
    }
}
fn history(rows: VecDeque<Value>, truncated: bool, damaged: usize) -> Value {
    let mut runs: Vec<Value> = vec![];
    let mut positions = HashMap::new();
    for row in rows {
        let Some(id) = row["runId"].as_str() else {
            continue;
        };
        if !matches!(row["scope"].as_str(), Some("run" | "hop")) {
            continue;
        }
        let i = *positions.entry(id.to_owned()).or_insert_with(|| {
            runs.push(json!({"runId":id,"startedAt":row["at"],"outcome":"accepted","hops":[]}));
            runs.len() - 1
        });
        let run = &mut runs[i];
        if row["scope"] == "run" {
            run["outcome"] = row["outcome"].clone();
            if row["outcome"] == "accepted" {
                run["startedAt"] = row["at"].clone();
            } else {
                run["finishedAt"] = row["at"].clone();
            }
            for field in ["cause", "detail", "partial"] {
                if let Some(v) = row.get(field) {
                    run[field] = v.clone();
                }
            }
        } else if let (Some(hop_id), Some(kind)) = (row["hopId"].as_str(), row["hopKind"].as_str())
        {
            if row["partial"] == true {
                run["partial"] = true.into();
            }
            let hops = run["hops"]
                .as_array_mut()
                .expect("Each run is constructed with an empty hops array");
            let i = hops
                .iter()
                .position(|hop| hop["hopId"] == hop_id)
                .unwrap_or_else(|| {
                    hops.push(json!({"hopId":hop_id,"kind":kind}));
                    hops.len() - 1
                });
            for field in [
                "outcome",
                "detail",
                "partial",
                "connectedFolderId",
                "fromConnectedFolderId",
                "toConnectedFolderId",
                "conversationId",
                "taskId",
                "checkpointIds",
                "fileCount",
                "totalBytes",
                "restorePointId",
                "filledNames",
            ] {
                if let Some(v) = row.get(field) {
                    hops[i][field] = v.clone();
                }
            }
        }
    }
    runs.reverse();
    runs.sort_by(|a, b| b["startedAt"].as_str().cmp(&a["startedAt"].as_str()));
    let truncated = truncated || runs.len() > 50;
    runs.truncate(50);
    json!({"runs":runs,"truncated":truncated,"damagedLineCount":damaged})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn running_step_settles_and_partial_survives_a_successful_run() {
        let entry = |scope: &str, outcome: &str| {
            json!({
                "at": "2026-12-01T00:00:00Z",
                "scope": scope,
                "runId": "r",
                "outcome": outcome,
                "hopId": "a",
                "hopKind": "chat"
            })
        };
        let mut rows = VecDeque::from([entry("run", "accepted"), entry("hop", "accepted")]);
        assert_eq!(
            history(rows.clone(), false, 0)["runs"][0]["hops"][0]["outcome"],
            "accepted"
        );
        let mut done = entry("hop", "succeeded");
        done["partial"] = true.into();
        rows.push_back(done);
        rows.push_back(entry("run", "succeeded"));
        let grouped = history(rows, false, 2);
        assert_eq!(grouped["runs"][0]["partial"], true);
        assert_eq!(grouped["runs"][0]["hops"].as_array().unwrap().len(), 1);
        assert_eq!(grouped["damagedLineCount"], 2);
    }
}
