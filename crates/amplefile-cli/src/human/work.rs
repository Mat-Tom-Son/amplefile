use super::{folder_label, get, rows};
use serde_json::Value;
use std::fmt::Write;

pub(super) fn jobs(verb: &str, data: &Value) -> String {
    let job = &data["job"];
    let id = get(job, "jobId");
    let name = get(job, "name");
    let status = get(job, "status");
    let folder = folder_label(&data["connectedFolder"]);
    match verb {
        "start" => format!("Started {id} \"{name}\" in {folder}: {status}."),
        "stop" => format!("Stopped {id} \"{name}\" in {folder}: {status}."),
        "show" => format!("Background job {id} \"{name}\" in {folder}: {status}."),
        "list" => {
            let jobs = rows(data, "jobs");
            if jobs.is_empty() {
                return format!("No background jobs in {folder}.");
            }
            jobs.iter()
                .map(|job| {
                    format!(
                        "{}  {} — {}",
                        get(job, "jobId"),
                        get(job, "name"),
                        get(job, "status"),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        "output" => {
            let output = &data["output"];
            let mut text = format!("{id} \"{name}\": {status}. ");
            if output["totalLines"].as_u64().unwrap_or_default() == 0 {
                text.push_str("No output yet.");
            } else {
                let _ = write!(
                    text,
                    "Lines {}–{} of {}; next offset {}.",
                    get(output, "fromLine"),
                    get(output, "toLine"),
                    get(output, "totalLines"),
                    get(output, "nextOffset"),
                );
            }
            let body = get(output, "text");
            if !body.is_empty() {
                let _ = write!(text, "\n{body}");
            }
            text
        }
        _ => format!("jobs.{verb} completed."),
    }
}

pub(super) fn receipt(data: &Value) -> String {
    let receipt = &data["receipt"];
    let mut text = format!(
        "Request {} — {}\n{}",
        get(data, "requestId"),
        get(data, "state"),
        get(data, "summary"),
    );
    let mut facts = Vec::new();
    for (key, label) in [
        ("connectedFolderId", "Connected Folder"),
        ("conversationId", "Chat"),
        ("taskId", "task"),
        ("parentTaskId", "for AmpleFile Agent task"),
        ("checkpointId", "restore point"),
    ] {
        if receipt[key].is_string() {
            facts.push(format!("{label} {}", get(receipt, key)));
        }
    }
    let undo = &receipt["undoRef"];
    if undo["kind"].is_string() {
        facts.push(format!(
            "undo: {} {}",
            get(undo, "kind"),
            get(undo, "value")
        ));
    }
    if receipt["detail"].is_string() {
        facts.push(get(receipt, "detail"));
    }
    if !facts.is_empty() {
        let _ = write!(text, "\n{}", facts.join("; "));
    }
    text
}

pub(super) fn requests(verb: &str, data: &Value) -> String {
    match verb {
        "list" => {
            let entries = rows(data, "requests");
            if entries.is_empty() {
                return "No requests on record.".into();
            }
            let mut lines = entries
                .iter()
                .map(|request| {
                    let folder = get(request, "connectedFolderName");
                    let folder = if folder.is_empty() {
                        folder
                    } else {
                        format!("{folder}  ")
                    };
                    format!(
                        "{}  {}  {}  {folder}{} handed out, {} waiting  ({})",
                        get(request, "id"),
                        get(request, "kind"),
                        get(request, "state"),
                        request["children"].as_u64().unwrap_or_default(),
                        request["openQuestions"].as_u64().unwrap_or_default(),
                        get(request, "createdAt"),
                    )
                })
                .collect::<Vec<_>>();
            if data["truncated"] == true {
                lines.push("(more omitted)".into());
            }
            lines.join("\n")
        }
        "show" => {
            let request = &data["request"];
            let mut text = format!("Request {} — {}", get(request, "id"), get(request, "state"));
            for item in rows(request, "questions") {
                let _ = write!(
                    text,
                    "\nQuestion {}: {}",
                    get(item, "questionId"),
                    get(item, "question")
                );
            }
            for item in rows(request, "results") {
                let _ = write!(text, "\n{}: {}", get(item, "outcome"), get(item, "summary"));
            }
            text
        }
        _ => format!("requests.{verb} completed."),
    }
}
