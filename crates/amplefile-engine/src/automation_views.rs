//! Public Automation records are bounded projections of the scheduler and
//! declaration. The same fields are consumed by Settings and CLI callers.
use super::{Automations, State, not_found, referenced, stamp};
use amplefile_core::Registry;
use serde_json::{Value, json};
use std::io;

pub fn summary(row: &Value) -> Value {
    let declaration = &row["declaration"];
    let mut trigger = declaration["trigger"].clone();
    if let Some(folder) = trigger
        .as_object_mut()
        .and_then(|o| o.remove("connectedFolder"))
    {
        trigger["connectedFolderId"] = folder;
    }
    let mut value = json!({
        "automationId": declaration["id"], "title": declaration["title"],
        "health": row["health"], "digest": row["digest"], "trigger": trigger,
        "stepCount": declaration["steps"].as_array().map_or(0, Vec::len),
        "referencedConnectedFolderIds": referenced(declaration),
    });
    for key in [
        "fileWatch",
        "disabledAt",
        "suspension",
        "lastScheduledAt",
        "nextScheduledAt",
    ] {
        if let Some(v) = row.get(key).filter(|v| !v.is_null()) {
            value[key] = v.clone();
        }
    }
    if row["health"] == "enabled"
        && let Some(grant) = row["grants"].as_array().and_then(|a| a.last())
    {
        value["enabledAt"] = grant["enabledAt"].clone();
    }
    if let Some(at) = row["atOccurrence"]
        .get("finishedAt")
        .or_else(|| row["atOccurrence"].get("consumedAt"))
    {
        value["completedAt"] = at.clone();
    }
    value
}
impl Automations {
    pub fn summaries(&self) -> io::Result<Vec<Value>> {
        let rows = self.list()?;
        let state = crate::lock(&self.inner.state);
        Ok(rows.iter().map(|row| projection(row, &state)).collect())
    }
    pub fn settings_summaries(&self) -> io::Result<Vec<Value>> {
        let rows = self.list()?;
        let last_runs = self.last_settled_runs();
        let mut catalog = None;
        Ok(rows
            .iter()
            .map(|row| {
                let mut projected = projection(row, &crate::lock(&self.inner.state));
                if let Some(last) = row["declaration"]["id"]
                    .as_str()
                    .and_then(|id| last_runs.get(id))
                {
                    projected["lastRun"] = last.clone();
                }
                if row["health"] == "enabled"
                    && Self::pinned_models(&row["declaration"]).next().is_some()
                {
                    let catalog =
                        catalog.get_or_insert_with(|| self.inner.engine.model_catalog(false));
                    if let Err(problem) = Self::check_models(&row["declaration"], catalog) {
                        projected["modelProblem"] = problem.to_string().into();
                    }
                }
                projected
            })
            .collect())
    }
    /// Use the run index populated on startup and when the Engine records a
    /// receipt. One pass gives every row its latest terminal run without I/O.
    fn last_settled_runs(&self) -> std::collections::HashMap<String, Value> {
        let receipts = crate::lock(&self.inner.runs);
        let mut latest: std::collections::HashMap<String, Value> = Default::default();
        for run in receipts
            .records
            .values()
            .filter(|run| !matches!(run["outcome"].as_str(), Some("accepted" | "queued")))
        {
            let Some(id) = run["automationId"].as_str() else {
                continue;
            };
            let Some(start) = run["startedAt"].as_str().or_else(|| run["at"].as_str()) else {
                continue;
            };
            let value = latest.entry(id.to_owned()).or_insert(Value::Null);
            if value["startedAt"].as_str().is_none_or(|old| old < start) {
                *value =
                    json!({"startedAt":start,"outcome":run["outcome"],"partial":run["partial"]});
            }
        }
        latest
    }

    pub fn details(&self, id: &str) -> io::Result<Value> {
        let row = self.show(id)?;
        let mut value = projection(&row, &crate::lock(&self.inner.state));
        if row["health"] == "enabled"
            && let Err(error) = self.preflight_models(&row["declaration"])
        {
            value["modelProblem"] = error.to_string().into();
        }
        let registry = Registry::load(&self.inner.root)?;
        let steps = row["declaration"]["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| {
                let mut step = json!({"id":s["id"],"kind":s["kind"]});
                for key in ["message", "model", "to"] {
                    if let Some(v) = s.get(key) {
                        step[key] = v.clone();
                    }
                }
                if let Some(source) = s.get("from") {
                    step["source"] = source.clone();
                }
                for key in [
                    "connectedFolder",
                    "fromConnectedFolder",
                    "toConnectedFolder",
                ] {
                    if let Some(id) = s[key].as_str() {
                        step[format!("{key}Id")] = id.into();
                        if let Some(folder) = registry.folders().iter().find(|f| f.id == id) {
                            step[format!("{key}Name")] = folder.name.clone().into();
                        }
                    }
                }
                step
            })
            .collect::<Vec<_>>();
        value["steps"] = steps.into();
        value["grants"] = row["grants"].clone();
        Ok(value)
    }
    pub fn active_run(&self, id: &str) -> Option<String> {
        crate::lock(&self.inner.state)
            .active
            .iter()
            .find(|(_, a)| a.automation == id)
            .map(|(k, _)| k.clone())
    }
    pub fn next_scheduled_run(&self, id: &str) -> Option<String> {
        let state = crate::lock(&self.inner.state);
        let row = super::record(&state.file, id).ok()?;
        next_run(row)
    }
    /// Ephemeral status for the desktop inspector. Reading it performs no scan.
    pub fn file_watch_status(&self, id: &str) -> Option<Value> {
        let state = crate::lock(&self.inner.state);
        let row = super::record(&state.file, id).ok()?;
        projection(row, &state).get("fileWatch").cloned()
    }
    pub fn status_view(&self, id: &str, run: &str) -> io::Result<Value> {
        self.ensure_operational()?;
        let title = self.show(id)?["declaration"]["title"].clone();
        let row = crate::lock(&self.inner.runs)
            .session_record(run)
            .filter(|row| row["automationId"] == id)
            .cloned()
            .ok_or_else(|| io::Error::new(
                io::ErrorKind::NotFound,
                "The running app does not know this run of this automation: it may have run before AmpleFile last started, or be too old to keep in memory. Its record is in 'automations receipts --automation <id>'.",
            ))?;
        let mut view = json!({"runId":run});
        match row["outcome"].as_str() {
            Some("queued") => view["state"] = "queued".into(),
            Some("accepted") => view["state"] = "running".into(),
            Some(outcome) => {
                view["state"] = "settled".into();
                view["outcome"] = match outcome {
                    "succeeded" => "success",
                    "skipped" => "skipped",
                    "stopped" | "interrupted" => "cancelled",
                    _ => "failure",
                }
                .into();
                view["startedAt"] = row
                    .get("startedAt")
                    .cloned()
                    .unwrap_or_else(|| row["at"].clone());
                view["finishedAt"] = row["at"].clone();
                if let Some(e) = row.get("detail") {
                    view["error"] = e.clone();
                }
            }
            None => return Err(not_found()),
        }
        Ok(json!({"automationId":id,"title":title,"run":view}))
    }
}

fn projection(row: &Value, state: &State) -> Value {
    let mut view = summary(row);
    if row["health"] != "enabled" {
        return view;
    }
    let trigger = &row["declaration"]["trigger"];
    if let Some(next) = next_run(row) {
        view["nextScheduledAt"] = next.into();
    }
    if trigger["kind"] == "files-changed" && !state.quitting {
        let w = row["declaration"]["id"]
            .as_str()
            .and_then(|id| state.watch.get(id));
        let status = if !state.active.is_empty() {
            "paused"
        } else if w.is_some_and(|w| w.error.is_some()) {
            "error"
        } else if w.is_some_and(|w| w.baseline.is_some() && w.gap.is_none()) {
            "watching"
        } else {
            "starting"
        };
        let mut watch = json!({"state":status});
        if let Some(w) = w {
            if let Some(error) = &w.error {
                watch["detail"] = json!(error);
            }
            if let Some(at) = w.last_observed {
                watch["lastObservedAt"] = stamp(at).into();
            }
            if w.last_run != 0 {
                watch["lastTriggeredAt"] = stamp(w.last_run).into();
            }
            if let Some(at) = w.last_catch_up {
                watch["lastCatchUpAt"] = stamp(at).into();
            }
            if let Some(reason) = &w.owed_catchup {
                watch["catchingUp"] = json!({"reason":reason,"count":w.pending.len()});
            }
            if w.owed_followup {
                watch["followingUp"] = json!({"count":w.pending.len()});
            }
        }
        view["fileWatch"] = watch;
    }
    view
}

fn next_run(row: &Value) -> Option<String> {
    if row["health"] != "enabled" {
        return None;
    }
    let trigger = &row["declaration"]["trigger"];
    match trigger["kind"].as_str()? {
        "at" => trigger["at"].as_str().map(str::to_owned),
        "interval" => {
            let last = super::millis(&row["lastScheduledAt"])?;
            let interval = trigger["intervalMinutes"].as_u64()?.checked_mul(60_000)?;
            last.checked_add(interval).map(super::stamp)
        }
        _ => None,
    }
}
