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
    terminal_text(value[key].as_str().unwrap_or_default(), true)
}

fn one_line(value: &Value, key: &str) -> String {
    terminal_text(value[key].as_str().unwrap_or_default(), false)
}

fn folder_label(folder: &Value) -> String {
    format!("{} [{}]", get(folder, "name"), get(folder, "id"))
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
        "version" => format!("AmpleFile {}", env!("CARGO_PKG_VERSION")),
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
        "chat.send" | "agent.send" => format!(
            "Accepted. Conversation {}, task {}.",
            get(data, "conversationId"),
            get(data, "taskId"),
        ),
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
        _ => terminal_text(
            &serde_json::to_string_pretty(data).unwrap_or_default(),
            true,
        ),
    }
}
