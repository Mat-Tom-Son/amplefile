use super::{folder_label, get, plural, rows};
use serde_json::Value;
use std::fmt::Write;

pub(super) fn automation(command: &str, data: &Value) -> String {
    let id = get(data, "automationId");
    let title = get(data, "title");
    let label = format!("Automation \"{title}\" [{id}]");
    let run = &data["run"];
    let run_id = get(run, "runId");
    let state = get(run, "state");
    let error = get(run, "error");
    let outcome = get(run, "outcome");
    match command {
        "enable" if data["alreadyEnabled"] == true => {
            format!("{label} is already on with this exact declaration; nothing changed.")
        }
        "enable" => {
            let mut text = format!(
                "Enabled automation \"{title}\" [{id}]. It now runs on its trigger; 'automations run --automation {id}' starts a copy now and 'automations disable --automation {id}' turns it off."
            );
            if data["stoppedRunId"].is_string() {
                let _ = write!(
                    text,
                    " The run {} that was executing the previous declaration was stopped.",
                    get(data, "stoppedRunId"),
                );
            }
            text
        }
        "run" if state == "settled" => {
            let why = if error.is_empty() {
                String::new()
            } else {
                format!(" {error}")
            };
            format!("{label} did not start a run: run {run_id} settled {outcome}.{why}")
        }
        "run" => format!(
            "Started automation \"{title}\" [{id}] as run {run_id} ({state}). Run-now never shifts the schedule. 'automations wait --automation {id} --run {run_id}' waits for it to finish; per-hop receipts are in 'automations receipts'."
        ),
        "status" if state == "settled" => {
            let why = if error.is_empty() {
                String::new()
            } else {
                format!("\n{error}")
            };
            format!(
                "{label} run {run_id} ran with outcome {outcome}. Per-hop receipts are in 'automations receipts'.{why}"
            )
        }
        "status" => format!("{label} run {run_id} is {state}."),
        "stop" => format!(
            "Stopped the active run {} of automation [{id}]. The current hop was aborted through its own domain, later hops are recorded skipped, and the run settles stopped.",
            get(data, "runId"),
        ),
        "disable" => {
            let stopped = if data["stoppedRunId"].is_string() {
                format!(
                    " Its active run {} was stopped first — revocation stops stale work.",
                    get(data, "stoppedRunId"),
                )
            } else {
                String::new()
            };
            format!(
                "Disabled automation [{id}].{stopped} The declaration, grant history, and receipts are kept; re-enabling is a fresh receipted act."
            )
        }
        "delete" => format!(
            "Deleted automation [{id}] (was {}). Its receipts journal is retained — audit records survive the object.",
            get(data, "finalHealth"),
        ),
        "restore" => format!("Restored automation [{id}]."),
        "models" => models(data),
        "list" => {
            let automations = rows(data, "automations");
            if automations.is_empty() {
                return "No automations are enabled.".into();
            }
            automations
                .iter()
                .map(|item| {
                    format!(
                        "- {} [{}] — {}",
                        get(item, "title"),
                        get(item, "automationId"),
                        get(item, "health"),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        "show" => {
            let item = &data["automation"];
            format!(
                "Automation \"{}\" [{}] — {}",
                get(item, "title"),
                get(item, "automationId"),
                get(item, "health"),
            )
        }
        "receipts" => automation_receipts(data),
        _ => format!("automations.{command} completed."),
    }
}

fn automation_receipts(data: &Value) -> String {
    let receipts = rows(data, "receipts");
    if receipts.is_empty() {
        return "No automation receipts recorded.".into();
    }
    let count = receipts.len();
    let omitted = count.saturating_sub(50);
    let mut text = format!("{count} automation receipt{}:", plural(count as u64));
    for entry in receipts[..count.min(50)].iter().rev() {
        let run = get(entry, "runId");
        let scope = match entry["scope"].as_str() {
            Some("hop") => {
                let kind = if entry["hopKind"].is_string() {
                    format!(" ({})", get(entry, "hopKind"))
                } else {
                    String::new()
                };
                format!("hop {}{kind} of run {run}", get(entry, "hopId"))
            }
            Some("run") => format!("run {run}"),
            _ => "automation".into(),
        };
        let partial = if entry["partial"] == true {
            " (partly done)"
        } else {
            ""
        };
        let _ = write!(
            text,
            "\n- {} [{}] {scope}: {}{partial}",
            get(entry, "at"),
            get(entry, "automationId"),
            get(entry, "outcome"),
        );
        let placeholders = rows(entry, "placeholders");
        if !placeholders.is_empty() {
            let names = placeholders
                .iter()
                .map(|p| get(p, "name"))
                .collect::<Vec<_>>();
            let _ = write!(
                text,
                " — filled in {} (see --json for the text)",
                names.join(", ")
            );
        }
        let detail = get(entry, "detail");
        if !detail.is_empty() {
            let _ = write!(text, " — {detail}");
        }
    }
    if omitted > 0 {
        let _ = write!(text, "\n{omitted} older receipt(s) in the --json result.");
    }
    if data["truncated"] == true {
        text.push_str("\nThe journal read stopped at its bound; older receipts were omitted.");
    }
    if let Some(damaged) = data["damagedLineCount"].as_u64().filter(|count| *count > 0) {
        let _ = write!(
            text,
            "\n{damaged} journal line(s) could not be read and are omitted."
        );
    }
    text
}

fn models(data: &Value) -> String {
    let models = rows(data, "models");
    if models.is_empty() {
        return "No models are ready. Set up an AI agent app in Settings → AI Providers.".into();
    }
    models
        .iter()
        .map(|item| {
            let capability = match item["seesImages"].as_bool() {
                Some(true) => "Accepts Images",
                Some(false) => "Text Only",
                None => "Image Support Unknown",
            };
            format!(
                "- {} ({capability}) — \"model\": {{\"provider\": \"{}\", \"id\": \"{}\"}}",
                get(item, "name"),
                get(item, "provider"),
                get(item, "id"),
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn recently_deleted(command: &str, data: &Value) -> String {
    if command == "restore" {
        let restored = &data["restored"];
        let folder = &restored["connectedFolder"];
        let destination = if folder["name"].is_string() {
            folder_label(folder)
        } else {
            "its Connected Folder".into()
        };
        let renamed = restored["renamed"] == true;
        if restored["kind"] == "connected-folder" {
            let suffix = if renamed {
                " under a new folder name, because the old one was taken"
            } else {
                ""
            };
            return format!(
                "Restored Connected Folder {destination} to {}{suffix}.",
                get(restored, "connectedFolderRoot"),
            );
        }
        let kind = if restored["kind"] == "folder" {
            "folder"
        } else {
            "file"
        };
        let suffix = if renamed {
            " under a new name, because the old one was taken"
        } else {
            ""
        };
        let undo = if restored["safetyCheckpointId"].is_null() {
            "History could not record a restore point for this, so there is no undo point for it."
        } else {
            ""
        };
        return format!(
            "Restored {kind} {} to {destination}{suffix}.{undo}",
            get(restored, "path")
        );
    }
    let entries = rows(data, "entries");
    let days = get(data, "retentionDays");
    if entries.is_empty() {
        return format!("Nothing in Recently Deleted (items are kept {days} days).");
    }
    let count = entries.len();
    let mut text = format!("{count} item(s) in Recently Deleted (kept {days} days):");
    for entry in entries.iter().take(50) {
        let id = get(entry, "connectedFolderId");
        let folder = get(entry, "connectedFolderName");
        let origin = if folder.is_empty() {
            format!("Connected Folder {id}")
        } else {
            format!("{folder} [{id}]")
        };
        let _ = write!(
            text,
            "\n- {} — {} \"{}\" from {origin} — {} bytes — deleted {} — kept until {}",
            get(entry, "id"),
            get(entry, "kind"),
            get(entry, "name"),
            get(entry, "sizeBytes"),
            get(entry, "deletedAt"),
            get(entry, "restoreBy"),
        );
        if entry["restorable"] == "blocked" {
            text.push_str(" — can't be put back");
            let note = get(entry, "note");
            if !note.is_empty() {
                let _ = write!(text, ": {note}");
            }
        }
        if entry["held"] == true {
            text.push_str(" — kept indefinitely; AmpleFile could not read all of it");
        }
    }
    if count > 50 {
        let _ = write!(text, "\n{} more in the --json result.", count - 50);
    }
    if let Some(damaged) = data["damagedCount"].as_u64().filter(|count| *count > 0) {
        let _ = write!(
            text,
            "\n{damaged} item(s) could not be read; they are left alone."
        );
    }
    text
}
