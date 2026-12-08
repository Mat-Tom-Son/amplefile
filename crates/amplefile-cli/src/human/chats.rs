use super::{folder_label, get, plural, rows, terminal_text};
use serde_json::Value;
use std::fmt::Write;

fn lifecycle(chat: &Value) -> &'static str {
    if chat["archivedAt"].is_string() {
        " (archived)"
    } else if chat["snoozedUntil"].is_string() {
        " (snoozed)"
    } else {
        ""
    }
}

pub(super) fn render(command: &str, data: &Value) -> String {
    let folder = folder_label(&data["connectedFolder"]);
    let chat = &data["conversation"];
    let id = get(chat, "id");
    let title = get(chat, "title");
    let label = format!("\"{title}\" [{id}]");
    match command {
        "chat.create" => format!("Created Chat {id} in {folder}."),
        "chat.send" | "agent.send" => format!(
            "Accepted. Conversation {}, task {}.",
            get(data, "conversationId"),
            get(data, "taskId"),
        ),
        "chat.abort" | "agent.abort" if data["aborted"] == true => {
            "Aborted the active turn.".into()
        }
        "chat.abort" | "agent.abort" => "No active turn to abort.".into(),
        "chat.rename" => format!(
            "Renamed Chat [{id}] to \"{title}\" in {folder} (was \"{}\").",
            get(data, "priorTitle"),
        ),
        "chat.snooze" => format!(
            "Snoozed Chat {label} until {} in {folder}. Resume it with 'chat resume'.",
            get(chat, "snoozedUntil"),
        ),
        "chat.archive" => {
            format!("Archived Chat {label} in {folder}. Restore it with 'chat resume'.")
        }
        "chat.resume" => {
            let prior = &data["priorLifecycle"];
            let was = if prior["archivedAt"].is_string() {
                " (was archived)".into()
            } else if prior["snoozedUntil"].is_string() {
                format!(" (was snoozed until {})", get(prior, "snoozedUntil"))
            } else {
                String::new()
            };
            format!("Resumed Chat {label} in {folder}{was}.")
        }
        "chat.compact" => format!(
            "Compacted Chat [{}] in {folder} (task {}). Compaction is additive summarization; nothing was deleted.",
            get(data, "conversationId"),
            get(data, "taskId"),
        ),
        "chat.copy" => {
            let started = if data["taskId"].is_string() {
                format!(" Started task {} in it.", get(data, "taskId"))
            } else {
                String::new()
            };
            format!(
                "Copied Chat {} ({} messages) into {label}.{started}",
                get(data, "copiedFromConversationId"),
                get(data, "copiedMessages"),
            )
        }
        "chat.ask" | "agent.ask" => {
            let question = &data["question"];
            let to = if data["redirectedToPerson"] == true {
                "you (this request has nothing above it, so the question came to you instead)"
            } else if question["respondent"] == "parent" {
                "the request above this one"
            } else {
                "you"
            };
            let expires = if question["expiresAt"].is_string() {
                format!(", open until {}", get(question, "expiresAt"))
            } else {
                String::new()
            };
            format!(
                "Asked {to}. Question {}{expires}.\nTask {} is waiting.",
                get(question, "questionId"),
                get(data, "taskId"),
            )
        }
        "chat.answer" | "agent.answer" => {
            let question = get(&data["question"], "questionId");
            let next = &data["continuation"];
            if next.is_object() {
                format!(
                    "Answer recorded for question {question}.\nContinuing in Chat {} as task {}.",
                    get(next, "conversationId"),
                    get(next, "taskId"),
                )
            } else {
                format!("Answer recorded for question {question}.\nThe answer is queued.")
            }
        }
        "chat.report" => report(data, &folder),
        "chat.handoff" => handoff(data),
        "chat.steer" => format!(
            "{} to Chat {}; it reaches running task {} after its current step.",
            if data["replayed"] == true {
                "Already delivered"
            } else {
                "Delivered"
            },
            get(data, "conversationId"),
            get(data, "taskId"),
        ),
        "agent.stop" => stop(data),
        "chat.status" | "agent.status" => status(data),
        "chat.result" | "agent.result" => result(data),
        "chats.list" | "chat.list" | "agent.list" => list(data),
        "agent.overview" => overview(data),
        _ => format!("{command} completed."),
    }
}

fn report(data: &Value, folder: &str) -> String {
    let result = &data["result"];
    let request = &data["request"];
    let mut text = format!(
        "Reported {} on task {} in {folder}.",
        get(result, "outcome"),
        get(data, "taskId"),
    );
    let files = rows(result, "files");
    if !files.is_empty() {
        let count = files.len();
        let names = files
            .iter()
            .map(|file| get(file, "path"))
            .collect::<Vec<_>>();
        let _ = write!(
            text,
            "\n{count} file{}: {}",
            plural(count as u64),
            names.join(", ")
        );
    }
    let _ = write!(
        text,
        "\nRequest {} — {}.",
        get(request, "id"),
        get(request, "state")
    );
    text
}

fn handoff(data: &Value) -> String {
    let verb = if data["followUp"] == true {
        "Followed up with"
    } else {
        "Handed off to"
    };
    let mut text = format!(
        "{verb} {}. Chat {}, task {}.",
        folder_label(&data["toConnectedFolder"]),
        get(data, "conversationId"),
        get(data, "taskId"),
    );
    let copied = rows(data, "copied");
    if !copied.is_empty() {
        let count = copied.len();
        let paths = copied
            .iter()
            .filter_map(Value::as_str)
            .map(|path| terminal_text(path, true))
            .collect::<Vec<_>>();
        let _ = write!(
            text,
            "\nCopied {count} item{}: {}",
            plural(count as u64),
            paths.join(", ")
        );
        if data["checkpointId"].is_string() {
            let _ = write!(text, " (restore point {})", get(data, "checkpointId"));
        }
    }
    text
}

fn stop(data: &Value) -> String {
    let mut text = if data["ampleFileAgentAborted"] == true {
        "Stopped the AmpleFile Agent turn.".to_owned()
    } else {
        "The AmpleFile Agent turn was not running.".to_owned()
    };
    let children = rows(data, "children");
    if children.is_empty() {
        text.push_str("\nNo delegated Connected Folder turns were running.");
    }
    for child in children {
        let verb = if child["aborted"] == true {
            "Stopped"
        } else {
            "Could not stop"
        };
        let _ = write!(
            text,
            "\n- {verb} task {} in Connected Folder {}",
            get(child, "taskId"),
            get(child, "connectedFolderId"),
        );
    }
    text
}

fn status(data: &Value) -> String {
    let task = &data["task"];
    if !task.is_object() {
        let chat = &data["conversation"];
        return format!(
            "Chat {} [{}] — {}{}",
            get(chat, "title"),
            get(chat, "id"),
            get(data, "state"),
            lifecycle(chat),
        );
    }
    let id = get(task, "taskId");
    let mut text = String::new();
    let waiting = &data["waiting"];
    if waiting.is_object() {
        let respondent = if waiting["respondent"] == "parent" {
            "the request above it"
        } else {
            "you"
        };
        let question = get(waiting, "questionId");
        let _ = write!(
            text,
            "Task {id} — waiting on {respondent} since {}",
            get(waiting, "askedAt")
        );
        if waiting["expiresAt"].is_string() {
            let _ = write!(text, " (until {})", get(waiting, "expiresAt"));
        }
        let question_text = get(waiting, "question");
        let line = question_text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let line = if line.chars().count() > 200 {
            format!("{}…", line.chars().take(199).collect::<String>())
        } else {
            line
        };
        let answer = if data["connectedFolder"]["id"].is_string() {
            format!(
                "chat answer --connected-folder {}",
                get(&data["connectedFolder"], "id")
            )
        } else {
            "agent answer".into()
        };
        let _ = writeln!(
            text,
            "\nQuestion {question}: {line}\nAnswer it with: amplefile-native {answer} --question {question} --answer \"<text>\" --json",
        );
    } else if data["waitingForRuntimeAnswer"] == true {
        text.push_str("Answer the question in the Chat.\n");
    }
    let _ = write!(text, "Task {id} — {}", get(task, "state"));
    if task["conversationId"].is_string() {
        let _ = write!(text, " — Chat {}", get(task, "conversationId"));
    }
    if task["error"]
        .as_str()
        .is_some_and(|error| !error.is_empty())
    {
        let _ = write!(text, "\n{}", get(task, "error"));
    }
    let request = &data["request"];
    if request["phase"].is_string() {
        let _ = write!(text, "\nRequest phase: {}", get(request, "phase"));
        for child in rows(request, "children") {
            let _ = write!(
                text,
                "\n- delegated task {} in {} — {}",
                get(child, "taskId"),
                get(child, "connectedFolderName"),
                get(child, "state"),
            );
        }
    } else if request["state"].is_string() {
        let _ = write!(
            text,
            "\nRequest {} — {}, {} handed out, {} waiting",
            get(request, "id"),
            get(request, "state"),
            request["children"].as_u64().unwrap_or_default(),
            request["openQuestions"].as_u64().unwrap_or_default(),
        );
    }
    text
}

fn result(data: &Value) -> String {
    let id = get(data, "conversationId");
    let task = &data["task"];
    let message = &data["message"];
    if task.is_object() && message.is_object() {
        return format!(
            "{}\n\n[{}] task {} in {id}",
            get(message, "content"),
            get(task, "state"),
            get(task, "taskId"),
        );
    }
    let last = get(data, "lastAssistant");
    let reply = if last.trim().is_empty() {
        "(no assistant reply yet)"
    } else {
        &last
    };
    let count = data["total"].as_u64().unwrap_or_default();
    format!(
        "{reply}\n\n[{}] {count} message{} in {id}",
        get(data, "state"),
        plural(count)
    )
}

fn list(data: &Value) -> String {
    let chats = rows(data, "conversations");
    if chats.is_empty() {
        return "No Chats found.".into();
    }
    chats
        .iter()
        .map(|chat| {
            format!(
                "- {} [{}]{}",
                get(chat, "title"),
                get(chat, "id"),
                lifecycle(chat)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn overview(data: &Value) -> String {
    let mut text = format!("The overview at {}", get(data, "composedAt"));
    for (key, label, quiet) in [
        ("running", "Running", "nothing running"),
        ("needsYou", "Needs you", "nothing waiting on you"),
        ("changes", "Since you last looked", "no recorded changes"),
    ] {
        let entries = rows(data, key);
        if entries.is_empty() {
            let _ = write!(text, "\n{label}: {quiet}");
            continue;
        }
        let suffix = if data["truncated"][key] == true {
            " (more omitted)"
        } else {
            ""
        };
        let _ = write!(text, "\n{label}{suffix}:");
        for entry in entries {
            let _ = write!(text, "\n- {}", get(entry, "headline"));
            if entry["connectedFolderName"].is_string() {
                let _ = write!(text, " ({})", get(entry, "connectedFolderName"));
            }
        }
    }
    let unavailable = rows(data, "unavailable");
    if !unavailable.is_empty() {
        let names = unavailable
            .iter()
            .filter_map(Value::as_str)
            .map(|name| terminal_text(name, true))
            .collect::<Vec<_>>();
        let _ = write!(
            text,
            "\nUnavailable sources this composition: {}.",
            names.join(", ")
        );
    }
    text
}
