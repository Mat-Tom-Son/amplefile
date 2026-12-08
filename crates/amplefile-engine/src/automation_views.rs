//! Public Automation records are bounded projections of the scheduler and
//! declaration. The same fields are consumed by Settings and CLI callers.
use super::{Automations, State, millis, not_found, referenced, stamp};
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
    pub fn details(&self, id: &str) -> io::Result<Value> {
        let row = self.show(id)?;
        let mut value = projection(&row, &crate::lock(&self.inner.state));
        if row["health"] == "enabled"
            && let Err(error) = self.check_models(&row["declaration"])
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
    pub fn status_view(&self, id: &str, run: &str) -> io::Result<Value> {
        let row = self.run_status(run)?;
        if row["automationId"] != id {
            return Err(not_found());
        }
        let title = self.show(id)?["declaration"]["title"].clone();
        let mut view = json!({"runId":run});
        match row["outcome"].as_str() {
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
    match trigger["kind"].as_str() {
        Some("at") => view["nextScheduledAt"] = trigger["at"].clone(),
        Some("interval") => {
            if let (Some(last), Some(minutes)) = (
                millis(&row["lastScheduledAt"]),
                trigger["intervalMinutes"].as_u64(),
            ) {
                view["nextScheduledAt"] = stamp(last + minutes * 60_000).into();
            }
        }
        Some("files-changed") => {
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
        _ => {}
    }
    view
}
