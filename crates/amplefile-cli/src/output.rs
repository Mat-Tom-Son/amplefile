#[path = "human/chats.rs"]
mod chats;
#[path = "human/folders.rs"]
mod folders;
#[path = "human/history.rs"]
mod history;
#[path = "human/management.rs"]
mod management;
#[path = "human/work.rs"]
mod work;

use serde_json::Value;
use std::fmt::Write;

pub fn terminal_text(value: &str, multiline: bool) -> String {
    value
        .chars()
        .map(|c| {
            if (c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                && !(multiline && matches!(c, '\n' | '\r' | '\t'))
            {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

fn get(value: &Value, key: &str) -> String {
    match &value[key] {
        Value::String(text) => terminal_text(text, true),
        scalar @ (Value::Bool(_) | Value::Number(_)) => scalar.to_string(),
        _ => String::new(),
    }
}

fn one_line(value: &Value, key: &str) -> String {
    terminal_text(value[key].as_str().unwrap_or_default(), false)
}

fn folder_label(folder: &Value) -> String {
    if folder.is_object() {
        format!("{} [{}]", get(folder, "name"), get(folder, "id"))
    } else {
        String::new()
    }
}

fn rows<'a>(data: &'a Value, field: &str) -> &'a [Value] {
    data[field]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn plural(count: u64) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn file_deletion(data: &Value, folder: &Value) -> String {
    let kind = if data["kind"] == "folder" {
        "folder"
    } else {
        "file"
    };
    let heading = format!(
        "Deleted {kind} {} in {}.",
        get(data, "path"),
        folder_label(folder),
    );
    let recovery = &data["recovery"];
    if recovery["kind"] != "recently-deleted" {
        return format!(
            "{heading}\nSafety restore point: {} — restore it with 'history restore' to undo this delete.",
            get(data, "safetyCheckpointId"),
        );
    }

    let uncovered = recovery["uncovered"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let count = uncovered.len();
    let listed = uncovered
        .iter()
        .take(5)
        .map(|file| {
            let reason = match file["reason"].as_str() {
                Some("too_large") => "too large",
                Some("unreadable") => "unreadable",
                Some("symbolic_link") => "a link",
                Some("excluded") => "kept out of History",
                Some("not_downloaded") => "not downloaded",
                _ => "not covered",
            };
            format!("{} ({reason})", get(file, "path"))
        })
        .collect::<Vec<_>>()
        .join("; ");
    let more = if count > 5 {
        format!("; and {} more", count - 5)
    } else {
        String::new()
    };
    let plural = if count == 1 { "" } else { "s" };
    format!(
        "{heading}\nIt is in Recently Deleted until {} because History could not keep a copy of {count} file{plural}: {listed}{more}.\nPut it back with 'recently-deleted restore --entry {}', or in Settings → Recently Deleted.",
        get(recovery, "restoreBy"),
        get(recovery, "entryId"),
    )
}

pub fn human(command: &str, data: &Value) -> String {
    let folder = &data["connectedFolder"];
    match command {
        "help" | "skill" => data["text"]
            .as_str()
            .unwrap_or_default()
            .trim_end()
            .to_owned(),
        "version" => format!("AmpleFile {}", amplefile_core::identity::VERSION),
        "context" => {
            let mut text = format!("Working directory: {}", one_line(data, "cwd"));
            if folder.is_object() {
                let _ = write!(
                    text,
                    "\nConnected Folder: {} [{}]\nRoot: {}",
                    one_line(folder, "name"),
                    one_line(folder, "id"),
                    one_line(folder, "connectedFolderRoot"),
                );
            } else {
                text.push_str("\nConnected Folder: none");
            }
            for (key, label) in [("selectedPath", "Selected"), ("activeSurface", "Surface")] {
                if data[key].is_string() {
                    let _ = write!(text, "\n{label}: {}", one_line(data, key));
                }
            }
            text
        }
        "connected-folders.list" => {
            let mut rows = Vec::new();
            for folder in data["connectedFolders"].as_array().into_iter().flatten() {
                let mut row = format!(
                    "- {} [{}]",
                    one_line(folder, "name"),
                    one_line(folder, "id")
                );
                if folder["connectedFolderRoot"].is_string() {
                    let _ = write!(row, " — {}", one_line(folder, "connectedFolderRoot"));
                }
                if folder["active"] == true {
                    row.push_str(" (active)");
                }
                if folder["rolePurpose"].is_string() {
                    let _ = write!(row, " — {}", one_line(folder, "rolePurpose"));
                }
                rows.push(row);
            }
            if rows.is_empty() {
                "No Connected Folders found.".into()
            } else {
                rows.join("\n")
            }
        }
        "tasks.list" => {
            let Some(folder) = data["connectedFolderId"].as_str() else {
                return "This directory is outside every Connected Folder. Pass --connected-folder <id-or-name> to list its tasks.".into();
            };
            let mut rows = Vec::new();
            for task in data["tasks"].as_array().into_iter().flatten() {
                let mut row = format!(
                    "- {} [{}] ({})",
                    one_line(task, "label"),
                    one_line(task, "status"),
                    one_line(task, "id"),
                );
                if task["connectedFolderId"].is_string() {
                    let _ = write!(
                        row,
                        " — Connected Folder {}",
                        one_line(task, "connectedFolderId")
                    );
                }
                rows.push(row);
            }
            if rows.is_empty() {
                format!(
                    "No active tasks in Connected Folder {}.",
                    terminal_text(folder, false)
                )
            } else {
                rows.join("\n")
            }
        }
        "files.add" => {
            let items = data["copied"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let count = items.len();
            let plural = if count == 1 { "" } else { "s" };
            let mut text = format!("Added {count} item{plural} to {}:", folder_label(folder));
            for item in items.iter().filter_map(Value::as_str) {
                let _ = write!(text, "\n- {}", terminal_text(item, true));
            }
            if data["checkpointId"].is_string() {
                let _ = write!(text, "\nRestore point: {}", get(data, "checkpointId"));
            }
            text
        }
        "files.delete" => file_deletion(data, folder),
        "files.mkdir" | "files.create" => format!(
            "Created {} {} in {}.",
            if command == "files.mkdir" {
                "folder"
            } else {
                "empty file"
            },
            get(data, "path"),
            folder_label(folder),
        ),
        "files.move" | "files.rename" => format!(
            "{} {} to {} in {}.\nSafety restore point: {}",
            if command == "files.move" {
                "Moved"
            } else {
                "Renamed"
            },
            get(data, "fromPath"),
            get(data, "path"),
            folder_label(folder),
            get(data, "safetyCheckpointId"),
        ),
        "receipts.show" => work::receipt(data),
        "search" => search(data),
        _ => {
            let (family, verb) = command.split_once('.').unwrap_or((command, ""));
            match family {
                "connected-folders" => folders::connected_folder(verb, data),
                "chat" | "chats" | "agent" => chats::render(command, data),
                "history" => history::render(verb, data),
                "automations" => management::automation(verb, data),
                "recently-deleted" => management::recently_deleted(verb, data),
                "jobs" => work::jobs(verb, data),
                "requests" => work::requests(verb, data),
                _ => format!("{command} completed."),
            }
        }
    }
}

fn search(data: &Value) -> String {
    let query = get(data, "query");
    let scope = get(data, "scope");
    let folder = folder_label(&data["connectedFolder"]);
    let mut sections = Vec::new();
    let mut total = 0;
    for (key, label, limit) in [
        ("names", "Names", 20),
        ("files", "Files", 20),
        ("chats", "Chats", 10),
    ] {
        let matches = rows(data, key);
        if matches.is_empty() {
            continue;
        }
        let count = matches.len();
        total += count;
        sections.push(format!("{label} ({count}):"));
        for item in matches.iter().take(limit) {
            sections.push(match key {
                "names" => format!(
                    "- {}{}{}",
                    get(item, "path"),
                    if item["kind"] == "folder" { "/" } else { "" },
                    if item["link"] == true { " (link)" } else { "" },
                ),
                "files" => format!(
                    "- {}:{} — {}",
                    get(item, "path"),
                    get(item, "line"),
                    get(item, "preview"),
                ),
                _ => format!(
                    "- {} [{}] ({}) — {}",
                    get(item, "title"),
                    get(item, "conversationId"),
                    get(item, "role"),
                    get(item, "preview"),
                ),
            });
        }
        if count > limit {
            let label = match key {
                "names" => "name",
                "files" => "file",
                _ => "Chat",
            };
            sections.push(format!(
                "{} more {label} match(es) in the --json result.",
                count - limit
            ));
        }
    }
    let ranked = &data["ranked"];
    let hits = rows(ranked, "hits");
    if !hits.is_empty() {
        let ranked_lines = std::iter::once(format!("Ranked matches ({}):", hits.len())).chain(
            hits.iter()
                .take(20)
                .map(|item| format!("- {} — {}", get(item, "path"), get(item, "preview"))),
        );
        sections.splice(..0, ranked_lines);
    }
    let where_ = if data["everywhere"] == true {
        "across Connected Folders".into()
    } else {
        format!("in {folder}")
    };
    let mut text = if total > 0 {
        format!(
            "{total} match{} for \"{query}\" {where_} (scope {scope}):",
            plural(total as u64)
        )
    } else if !hits.is_empty() {
        format!("No exact matches for \"{query}\" {where_} (scope {scope}); ranked matches follow:")
    } else {
        format!("No matches for \"{query}\" {where_} (scope {scope}).")
    };
    if !sections.is_empty() {
        let _ = write!(text, "\n{}", sections.join("\n"));
    }
    if data["truncated"] == true {
        text.push_str("\nCoverage is incomplete; consult coverage in --json for skipped entries.");
    }
    if data["nextCursor"].is_string() {
        let _ = write!(
            text,
            "\nContinue with the same selection and --cursor {}",
            get(data, "nextCursor")
        );
    }
    text
}
