//! The same text describes a run visually and to accessibility clients.
use chrono::{DateTime, Local};
use serde_json::Value;
pub fn date(v: &Value) -> String {
    let text = v.as_str().unwrap_or_default();
    DateTime::parse_from_rfc3339(text)
        .map(|t| {
            t.with_timezone(&Local)
                .format("%b %-d, %Y, %-I:%M %p")
                .to_string()
        })
        .unwrap_or_else(|_| text.to_owned())
}
pub fn list_date(v: &Value) -> String {
    let text = v.as_str().unwrap_or_default();
    DateTime::parse_from_rfc3339(text)
        .map(|at| {
            at.with_timezone(&Local)
                .format("%b %-d, %-I:%M %p")
                .to_string()
        })
        .unwrap_or_else(|_| text.to_owned())
}

pub fn trigger(v: &Value) -> String {
    match v["kind"].as_str() {
        Some("manual") => "Manual only".to_owned(),
        Some("at") => format!("Once · {}", date(&v["at"])),
        Some("interval") => {
            let minutes = v["intervalMinutes"].as_u64().unwrap_or(0);
            let (n, unit) = if minutes > 0 && minutes.is_multiple_of(1440) {
                (minutes / 1440, "day")
            } else if minutes > 0 && minutes.is_multiple_of(60) {
                (minutes / 60, "hour")
            } else {
                (minutes, "minute")
            };
            format!("Every {n} {unit}{}", if n == 1 { "" } else { "s" })
        }
        Some("files-changed") => {
            let path = v["watch"]["path"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|p| format!("{p} changes"))
                .unwrap_or_else(|| "files arrive at the top level".into());
            format!(
                "When {path} · wait {}s · {} minute cooldown{}",
                v["debounceSeconds"],
                v["cooldownMinutes"],
                if v["ifMissed"] == "run" {
                    " · catches up after AmpleFile was closed"
                } else {
                    ""
                }
            )
        }
        _ => "Unavailable".into(),
    }
}
fn outcome(v: &Value) -> &'static str {
    match v["outcome"].as_str() {
        Some("accepted") => "Started",
        Some("succeeded") if v["partial"] == true => "Partly Done",
        Some("succeeded") => "Succeeded",
        Some("stopped") => "Stopped",
        Some("interrupted") => "Interrupted",
        Some("lapsed") => "Missed",
        Some("skipped") => "Skipped",
        Some("failed") => "Failed",
        _ => "Unavailable",
    }
}
fn kind(v: &Value) -> &'static str {
    match v["kind"].as_str() {
        Some("chat") => "Worker",
        Some("files") => "Copy Files",
        Some("agent") => "Message AmpleFile Agent",
        _ => "Step",
    }
}
pub fn title(run: &Value) -> String {
    format!("{} · {}", outcome(run), date(&run["startedAt"]))
}
pub fn activity(run: &Value, total: usize) -> String {
    let hops = run["hops"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if let Some((i, hop)) = hops
        .iter()
        .enumerate()
        .find(|(_, h)| h["outcome"] == "accepted")
    {
        format!("Running · Step {} of {total} · {}", i + 1, kind(hop))
    } else if hops.is_empty() {
        "Starting…".into()
    } else {
        format!("Running · {} of {total} steps finished", hops.len())
    }
}
pub fn lines(run: &Value, folders: &Value) -> Vec<String> {
    let mut lines = vec![];
    let cause = &run["cause"];
    match cause["kind"].as_str() {
        Some("run-now") => lines.push("Run Now".into()),
        Some("scheduled" | "resume") => lines.push(format!(
            "{} {}",
            if cause["kind"] == "scheduled" {
                "Scheduled for"
            } else {
                "Caught up from"
            },
            date(&cause["slotAt"])
        )),
        Some("files-changed") => {
            let n = cause["changedCount"].as_u64().unwrap_or(0);
            lines.push(format!(
                "Folder changed · {n} file{}",
                if n == 1 { "" } else { "s" }
            ));
            for (k, l) in [("catchUp", "Catch-up"), ("followUp", "Follow-up")] {
                if let Some(n) = cause[k]["count"].as_u64() {
                    lines.push(format!("{l} · {n} files"));
                }
            }
        }
        _ => (),
    }
    if let Some(reason) = run["detail"].as_str() {
        lines.push(reason.into());
    }
    for (i, hop) in run["hops"].as_array().into_iter().flatten().enumerate() {
        let folder = [
            "connectedFolderId",
            "toConnectedFolderId",
            "fromConnectedFolderId",
        ]
        .iter()
        .find_map(|k| hop[k].as_str())
        .map(|id| {
            folders
                .as_array()
                .into_iter()
                .flatten()
                .find(|f| f["id"] == id)
                .and_then(|f| f["name"].as_str())
                .unwrap_or(id)
        });
        let mut label = format!("{}. {} · {}", i + 1, kind(hop), outcome(hop));
        if let Some(name) = folder {
            label.push_str(" · ");
            label.push_str(name);
        }
        lines.push(label);
        if let Some(reason) = hop["detail"].as_str() {
            lines.push(reason.into());
        }
        for (key, label) in [
            ("fileCount", "Files copied"),
            ("conversationId", "Chat"),
            ("taskId", "Task"),
            ("filledNames", "Filled in"),
            ("checkpointIds", "History"),
            ("restorePointId", "Restore point"),
            ("totalBytes", "Bytes"),
        ] {
            if let Some(value) = hop.get(key) {
                let s = if let Some(items) = value.as_array() {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                } else if let Some(s) = value.as_str() {
                    s.into()
                } else {
                    value.to_string()
                };
                if !s.is_empty() {
                    lines.push(format!("{label} · {s}"));
                }
            }
        }
    }
    lines
}
