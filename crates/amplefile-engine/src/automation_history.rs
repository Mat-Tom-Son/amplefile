//! The window follows durable run and step receipts. Reopening Settings also reads older runs.
use super::{Automations, receipt};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    fs, io,
    os::unix::fs::MetadataExt,
};

#[derive(Default)]
pub(super) struct Cache {
    key: Option<(String, [Option<(u64, u64, i64, i64)>; 2])>,
    history: Value,
}

impl Automations {
    pub fn settings_history(&self, id: &str) -> io::Result<Value> {
        let mut stamp = [None; 2];
        for (index, name) in ["receipts.1.jsonl", "receipts.jsonl"].iter().enumerate() {
            match fs::metadata(self.inner.root.join("automations").join(name)) {
                Ok(m) => stamp[index] = Some((m.ino(), m.len(), m.mtime(), m.mtime_nsec())),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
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
            let hops = run["hops"].as_array_mut().expect("initialized as an array");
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
        let entry = |scope: &str, outcome: &str| json!({"at":"2026-12-01T00:00:00Z","scope":scope,"runId":"r","outcome":outcome,"hopId":"a","hopKind":"chat"});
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
