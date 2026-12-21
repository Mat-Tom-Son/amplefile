use super::progress;
use serde_json::Value;

pub(super) fn watched_folder_lines(detail: &Value, history: &Value) -> Option<Vec<String>> {
    let trigger = &detail["trigger"];
    if trigger["kind"] != "files-changed" {
        return None;
    }

    let watch = &trigger["watch"];
    let path = watch["path"]
        .as_str()
        .filter(|path| !path.is_empty())
        .unwrap_or("Top level of the Connected Folder");
    let descendants = if watch["recursive"] == true {
        " and subfolders"
    } else {
        ""
    };
    let extensions = watch["extensions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let status = &detail["fileWatch"];
    let state = match status["state"].as_str() {
        Some("watching") => "Watching for changes",
        Some("starting") => "Starting to watch",
        Some("paused") => "Paused while an Automation runs",
        Some("error") => "Can't watch this folder",
        _ => "Not watching",
    };
    let state = status["detail"]
        .as_str()
        .map_or_else(|| state.to_owned(), |reason| format!("{state} · {reason}"));
    let mut lines = vec![format!("{path}{descendants} · {extensions}"), state];
    if let Some(count) = status["followingUp"]["count"].as_u64() {
        let files = if count == 1 { "file" } else { "files" };
        lines.push(format!(
            "Following up on {count} new {files} that arrived while an Automation was running."
        ));
    }
    if trigger["ifMissed"] == "run" {
        lines.push("Catches up after AmpleFile was closed: files added or changed while AmpleFile was closed, the computer was asleep, or this automation was off start one run when AmpleFile is back.".into());
        if let Some(text) = catch_up(&status["catchingUp"], true) {
            lines.push(format!("{text}."));
        }
        let last = catch_up(&history["lastCatchUp"], false)
            .map(|summary| {
                format!(
                    "{} · {summary}",
                    progress::date(&history["lastCatchUp"]["at"])
                )
            })
            .or_else(|| {
                runs(history).find_map(|run| {
                    catch_up(&run["cause"]["catchUp"], false)
                        .map(|summary| format!("{} · {summary}", progress::date(&run["startedAt"])))
                })
            });
        lines.push(format!(
            "Last catch-up: {}",
            last.as_deref().unwrap_or("none yet")
        ));
        if let Some(notice) = status["notice"].as_str() {
            lines.push(notice.to_owned());
        }
    }
    lines.push(if trigger["ifMissed"] == "run" {
        "New files that arrive during a run can start one follow-up run. Edits and renames during the run are skipped."
    } else {
        "New files that arrive during a run can start one follow-up run. AmpleFile skips edits and renames during a run and changes during sleep or restart."
    }.into());
    Some(lines)
}

pub(in crate::settings) struct Section {
    pub title: Option<&'static str>,
    pub lines: Vec<String>,
}

fn runs(history: &Value) -> impl Iterator<Item = &Value> {
    history["runs"].as_array().into_iter().flatten()
}

fn catch_up(cause: &Value, pending: bool) -> Option<String> {
    let count = cause["count"].as_u64()?;
    let when = match cause["reason"].as_str()? {
        "closed" => "while AmpleFile was closed",
        "asleep" => "while the computer was asleep",
        "off" => "while this automation was off",
        _ => "while the folder could not be watched",
    };
    let verb = if pending { "Catching up" } else { "Caught up" };
    let files = if count == 1 { "file" } else { "files" };
    Some(format!("{verb} on {count} {files} that changed {when}"))
}

fn folder<'a>(step: &'a Value, name: &str, id: &str) -> &'a str {
    step[name]
        .as_str()
        .or_else(|| step[id].as_str())
        .unwrap_or("Connected Folder")
}

fn strings(values: &Value) -> String {
    values
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

fn handoff_selection(source: &Value) -> String {
    let step = source["step"].as_str().unwrap_or_default();
    let extensions = strings(&source["extensions"]);
    if extensions.is_empty() {
        format!("files created or changed by step “{step}”")
    } else {
        format!("files matching {extensions} created or changed by step “{step}”")
    }
}

fn file_source(source: &Value) -> String {
    match source["kind"].as_str() {
        Some("paths") => strings(&source["paths"]),
        Some("tree") => {
            let extensions = strings(&source["extensions"]);
            let path = source["path"]
                .as_str()
                .filter(|path| !path.is_empty())
                .unwrap_or("/");
            let nested = if source["recursive"] == true {
                " and its folders"
            } else {
                ""
            };
            if extensions.is_empty() {
                format!("{path}{nested}")
            } else {
                format!("{path}{nested} ({extensions})")
            }
        }
        _ => {
            let selection = handoff_selection(source);
            let files = source["maxFiles"].as_u64().unwrap_or(0);
            let noun = if files == 1 { "file" } else { "files" };
            let size = crate::places::bytes(source["maxTotalBytes"].as_u64().unwrap_or(0));
            format!("Copy {selection} · up to {files} {noun} / {size}")
        }
    }
}

fn suspension(detail: &Value, folders: &Value) -> String {
    let cause = &detail["suspension"];
    if let Some(reason) = cause["reason"].as_str() {
        return reason.to_owned();
    }
    let missing = cause["missingConnectedFolderIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|id| {
            folders
                .as_array()
                .into_iter()
                .flatten()
                .find(|folder| folder["id"] == id)
                .and_then(|folder| folder["name"].as_str())
                .unwrap_or(id)
        })
        .collect::<Vec<_>>();
    let verb = if missing.len() > 1 { "are" } else { "is" };
    if missing.is_empty() {
        return "A referenced Connected Folder is no longer available. Review the automation before turning it on again.".into();
    }
    let names = missing.join(", ");
    format!("{names} {verb} no longer available. Review the automation before turning it on again.")
}

pub(in crate::settings) fn inspect(
    detail: &Value,
    history: &Value,
    folders: &Value,
) -> Vec<Section> {
    let mut sections = Vec::new();
    if detail["health"] == "suspended" {
        sections.push(Section {
            title: None,
            lines: vec![suspension(detail, folders)],
        });
    }
    if let Some(lines) = watched_folder_lines(detail, history) {
        sections.push(Section {
            title: Some("Watched Folder"),
            lines,
        });
    }
    let mut facts = Vec::new();
    if detail["nextScheduledAt"].is_string() {
        facts.push(format!(
            "Next · {}",
            progress::date(&detail["nextScheduledAt"])
        ));
    }
    if let Some(run) = runs(history).find(|run| run["outcome"] != "accepted") {
        facts.push(format!("Last Run · {}", progress::title(run)));
    } else if detail["health"] == "completed" {
        facts.push("Last Run · Completed".into());
    } else if !facts.is_empty() {
        facts.push("Last Run · Not Run Yet".into());
    }
    if !facts.is_empty() {
        sections.push(Section {
            title: None,
            lines: facts,
        });
    }

    let mut captions = Vec::new();
    let mut residuals = Vec::new();
    let mut worker_turn = false;
    for step in detail["steps"].as_array().into_iter().flatten() {
        let kind = step["kind"].as_str();
        if kind == Some("files") {
            let from = folder(step, "fromConnectedFolderName", "fromConnectedFolderId");
            let to = folder(step, "toConnectedFolderName", "toConnectedFolderId");
            let into = step["to"]
                .as_str()
                .filter(|path| !path.is_empty())
                .unwrap_or("/");
            let source = &step["source"];
            captions.push(format!("Copy Files · {from} → {to}"));
            captions.push(format!("{} into {into}", file_source(source)));
            if source["kind"] == "step-created-files" {
                let selection = handoff_selection(source);
                residuals.push(format!(
                    "On every run, AmpleFile automatically copies {selection} from {from} into {to} within the limits shown above."
                ));
            }
            continue;
        }
        if kind == Some("chat") {
            worker_turn = true;
            captions.push(format!(
                "Worker · {}",
                folder(step, "connectedFolderName", "connectedFolderId")
            ));
        } else {
            captions.push("Message AmpleFile Agent · Starts a new chat".into());
        }
        if let Some(message) = step["message"].as_str() {
            captions.push(message.into());
        }
        if let Some(model) = step["model"]["id"].as_str() {
            let provider = step["model"]["provider"].as_str().unwrap_or_default();
            captions.push(format!("Uses {model} ({provider}) for this step"));
        }
    }
    sections.push(Section {
        title: Some("Steps"),
        lines: captions,
    });
    if worker_turn {
        residuals.push("Each Worker turn uses the permissions its Connected Folder has at that moment, not the permissions it had when this automation was turned on.".into());
    }
    if !residuals.is_empty() {
        sections.push(Section {
            title: Some("While This Automation Is On"),
            lines: residuals,
        });
    }
    sections
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inspector_uses_durable_run_facts_and_names_the_handoff() {
        let detail = json!({
            "health":"suspended",
            "suspension":{"missingConnectedFolderIds":["drafts"]},
            "trigger":{"kind":"files-changed","ifMissed":"run","watch":{"path":"Inbox","extensions":[".md"]}},
            "fileWatch":{"state":"watching","catchingUp":{"reason":"asleep","count":2}},
            "nextScheduledAt":"2025-07-01T12:00:00Z",
            "steps":[
                {"kind":"chat","connectedFolderName":"Drafts","message":"Write a note","model":{"provider":"codex","id":"fast"}},
                {"kind":"files","fromConnectedFolderName":"Drafts","toConnectedFolderName":"Final","source":{"kind":"step-created-files","step":"write","maxFiles":3,"maxTotalBytes":4096}}
            ]
        });
        let history = json!({"runs":[
            {"startedAt":"2025-06-02T12:00:00Z","outcome":"accepted"},
            {"startedAt":"2025-06-01T12:00:00Z","outcome":"succeeded","partial":true,"cause":{"catchUp":{"count":1,"reason":"off"}}}
        ]});
        let sections = inspect(&detail, &history, &json!([{"id":"drafts","name":"Drafts"}]));
        assert_eq!(
            sections[0].lines[0],
            "Drafts is no longer available. Review the automation before turning it on again."
        );
        assert!(sections[1].lines.iter().any(
            |line| line == "Catching up on 2 files that changed while the computer was asleep."
        ));
        assert!(
            sections[1]
                .lines
                .iter()
                .any(|line| line.starts_with("Last catch-up:")
                    && line.ends_with(
                        "Caught up on 1 file that changed while this automation was off"
                    ))
        );
        assert!(sections[2].lines[0].starts_with("Next · Jul 1"));
        assert!(sections[2].lines[1].starts_with("Last Run · Partly Done"));
        assert!(
            sections[3]
                .lines
                .iter()
                .any(|line| line == "Uses fast (codex) for this step")
        );
        assert!(sections[3].lines.iter().any(|line| {
            line.starts_with("Copy files created or changed by step “write” · up to 3 files")
        }));
        assert!(sections[4].lines[0].contains("from Drafts into Final"));
    }

    #[test]
    fn handoff_filter_is_visible_in_both_the_step_and_the_recurring_copy_notice() {
        let detail = json!({"steps":[{
            "kind":"files", "fromConnectedFolderName":"North", "toConnectedFolderName":"South",
            "source":{"kind":"step-created-files","step":"tally","extensions":[".csv"],
                "maxFiles":1,"maxTotalBytes":4096}, "to":"Inbox"
        }]});
        let sections = inspect(&detail, &Value::Null, &Value::Null);
        let selection = "files matching .csv created or changed by step “tally”";
        let caption = &sections[0].lines[1];
        assert!(caption.contains(selection));
        assert!(caption.contains("up to 1 file /"));
        assert!(caption.ends_with("into Inbox"));
        let notice = &sections[1].lines[0];
        assert!(notice.contains(selection));
        assert!(notice.contains("from North into South"));
    }

    #[test]
    fn watched_folder_details_use_release_copy_for_each_watch_state() {
        let mut detail = json!({
            "trigger": {"kind":"files-changed","watch":{"path":"Inbox","recursive":true,"extensions":[".pdf",".md"]}},
            "fileWatch": {"followingUp":{"count":1}}
        });
        for (state, expected) in [
            (Value::Null, "Not watching"),
            (json!("starting"), "Starting to watch"),
            (json!("watching"), "Watching for changes"),
            (json!("paused"), "Paused while an Automation runs"),
            (json!("error"), "Can't watch this folder"),
        ] {
            detail["fileWatch"]["state"] = state;
            let lines = watched_folder_lines(&detail, &Value::Null).unwrap();
            assert_eq!(lines[0], "Inbox and subfolders · .pdf, .md");
            assert_eq!(lines[1], expected);
            assert_eq!(
                lines[2],
                "Following up on 1 new file that arrived while an Automation was running."
            );
            assert!(lines[3].ends_with("changes during sleep or restart."));
        }
        detail["trigger"]["watch"]["path"] = json!("");
        detail["trigger"]["watch"]["recursive"] = json!(false);
        detail["fileWatch"]["detail"] = json!("Access denied");
        let lines = watched_folder_lines(&detail, &Value::Null).unwrap();
        assert_eq!(lines[0], "Top level of the Connected Folder · .pdf, .md");
        assert_eq!(lines[1], "Can't watch this folder · Access denied");
        assert!(
            watched_folder_lines(&json!({"trigger":{"kind":"manual"}}), &Value::Null).is_none()
        );
    }
}
