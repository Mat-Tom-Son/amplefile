use super::{folder_label, get, plural, rows};
use serde_json::Value;
use std::fmt::Write;

pub(super) fn render(command: &str, data: &Value) -> String {
    let folder = folder_label(&data["connectedFolder"]);
    let path = get(data, "path");
    let point = &data["checkpoint"];
    match command {
        "list" | "versions" => list(command, data, &folder, &path),
        "save" if data["created"] == false => format!(
            "{folder} already matches restore point {}; no new restore point was created.",
            get(point, "checkpointId"),
        ),
        "save" => {
            let count = point["fileCount"].as_u64().unwrap_or_default();
            format!(
                "Saved restore point {} ({count} file{}) in {folder}.",
                get(point, "checkpointId"),
                plural(count),
            )
        }
        "restore" => {
            let mut text = format!(
                "Restored {folder} to restore point {}.\n{} file(s) restored; {} deleted; {} moved back; {} unchanged.",
                get(data, "checkpointId"),
                get(data, "restoredFileCount"),
                get(data, "deletedFileCount"),
                get(data, "movedEntryCount"),
                get(data, "unchangedFileCount"),
            );
            let skipped = data["skippedLargeFileCount"].as_u64().unwrap_or_default();
            if skipped > 0 {
                let _ = write!(
                    text,
                    "\nHistory skipped {skipped} oversized file{} recorded by that restore point.",
                    plural(skipped),
                );
            }
            let _ = write!(
                text,
                "\nSafety restore point: {}",
                get(data, "safetyCheckpointId")
            );
            text
        }
        "restore-file" => format!(
            "Restored {path} to version {} in {folder}.\nSafety restore point: {}",
            get(data, "hashSha256"),
            get(data, "safetyCheckpointId"),
        ),
        "read" => read(&data["review"]),
        "diff" => diff(&data["comparison"]),
        _ => format!("history.{command} completed."),
    }
}

fn list(command: &str, data: &Value, folder: &str, path: &str) -> String {
    let versions = command == "versions";
    let entries = rows(data, if versions { "versions" } else { "checkpoints" });
    if entries.is_empty() {
        return if versions {
            format!("No saved versions of {path} in {folder}.")
        } else {
            format!("No restore points saved in {folder}.")
        };
    }
    let count = entries.len();
    let noun = if versions {
        "saved version"
    } else {
        "restore point"
    };
    let of = if versions {
        format!(" of {path}")
    } else {
        String::new()
    };
    let mut text = format!("{count} {noun}{}{of} in {folder}", plural(count as u64));
    if let Some(total) = data["total"].as_u64() {
        let _ = write!(text, " ({total} total)");
    }
    text.push(':');
    for entry in entries {
        if versions {
            let _ = write!(
                text,
                "\n- {} — captured {} ({} bytes)",
                get(entry, "hashSha256"),
                get(entry, "capturedAt"),
                get(entry, "sizeBytes"),
            );
        } else {
            let count = entry["fileCount"].as_u64().unwrap_or_default();
            let label = if entry["label"].is_string() {
                "label"
            } else {
                "reason"
            };
            let _ = write!(
                text,
                "\n- {} — {} — {} ({count} file{})",
                get(entry, "checkpointId"),
                get(entry, "createdAt"),
                get(entry, label),
                plural(count),
            );
        }
    }
    if data["nextCursor"].is_string() {
        let _ = write!(text, "\nContinue with --cursor {}", get(data, "nextCursor"));
    }
    text
}

fn read(review: &Value) -> String {
    let path = get(review, "path");
    let range = &review["range"];
    if range.is_object() {
        let offset = range["offsetBytes"].as_u64().unwrap_or_default();
        let end = offset.saturating_add(range["lengthBytes"].as_u64().unwrap_or_default());
        let body = if range["text"].is_string() {
            "text"
        } else {
            "reason"
        };
        let mut text = format!(
            "{path} — {}; bytes {offset}–{end} of {}; hash verified: {}\n{}",
            get(range, "status"),
            get(range, "totalBytes"),
            get(range, "hashVerified"),
            get(range, body),
        );
        if range["nextOffsetBytes"].is_number() {
            let _ = write!(
                text,
                "\nContinue with --offset-bytes {} --expected-sha256 {}",
                get(range, "nextOffsetBytes"),
                get(range, "hashSha256"),
            );
        }
        return text;
    }
    let observation = &review["observation"];
    let body = if observation["text"].is_string() {
        get(observation, "text")
    } else if observation["reason"].is_string() {
        get(observation, "reason")
    } else {
        "No text available.".into()
    };
    format!(
        "{path} — {} ({})\n{body}",
        get(observation, "status"),
        get(observation, "checkpointId"),
    )
}

fn diff(comparison: &Value) -> String {
    let mut text = format!(
        "{} — {}",
        get(comparison, "path"),
        get(comparison, "change")
    );
    for (key, label) in [("before", "Before"), ("after", "After")] {
        let side = &comparison[key];
        let source = ["checkpointId", "observedAt", "source"]
            .into_iter()
            .find(|key| side[key].is_string())
            .unwrap_or("source");
        let _ = write!(
            text,
            "\n{label}: {} — {}",
            get(side, source),
            get(side, "status")
        );
        if side["reason"].is_string() {
            let _ = write!(text, " ({})", get(side, "reason"));
        }
    }
    let diff = &comparison["diff"];
    if diff["truncated"] == true {
        text.push_str(
            "\nIncomplete text difference: output is limited; do not treat it as complete.",
        );
    }
    if diff["reason"].is_string() {
        let _ = write!(text, "\nComparison limit: {}", get(diff, "reason"));
    }
    let body = if diff["text"].is_string() {
        "text"
    } else {
        "status"
    };
    let _ = write!(text, "\n{}", get(diff, body));
    text
}
