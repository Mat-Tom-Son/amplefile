//! Fill only the placeholders in the declaration and retain the exact values
//! delivered to the destination Worker in the hop receipt.
use crate::{automation_declaration::placeholders, invalid, limits};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    io,
};

fn changed_summary(cause: &Value, watch: &str) -> String {
    let count = cause["changedCount"].as_u64().unwrap_or(0);
    let folder = cause["connectedFolderId"].as_str().unwrap_or("");
    let location = if watch.is_empty() {
        "at the top level".to_owned()
    } else {
        format!("under \"{watch}\"")
    };
    let mut text = if let Some(missed) = cause["catchUp"]["count"].as_u64() {
        let gap = match cause["catchUp"]["reason"].as_str() {
            Some("closed") => "while AmpleFile was closed",
            Some("asleep") => "while the computer was asleep",
            Some("off") => "while this automation was off",
            _ => "while the folder could not be watched",
        };
        let mut s = format!(
            "Caught up on {missed} {} {location} in Connected Folder {folder} that changed {gap}.",
            if missed == 1 { "file" } else { "files" }
        );
        if count > missed {
            let more = count - missed;
            s.push_str(&format!(
                " {more} more {} changed after that.",
                if more == 1 { "file" } else { "files" }
            ));
        }
        s
    } else {
        format!("{count} file(s) changed {location} in Connected Folder {folder}.")
    };
    if let Some(n) = cause["followUp"]["count"].as_u64() {
        let who = if n != count {
            format!("{n} of them")
        } else if n == 1 {
            "It".into()
        } else {
            "They".into()
        };
        text.push_str(&format!(
            " {who} arrived while an automation run was working."
        ));
    }
    text
}
fn list<'a>(lines: impl ExactSizeIterator<Item = &'a str>, empty: &str) -> (String, bool) {
    let total = lines.len();
    if total == 0 {
        return (empty.to_owned(), false);
    }
    let mut text = String::new();
    let mut kept = 0;
    let mut bytes_limited = false;
    for line in lines.take(limits::PLACEHOLDER_ITEMS) {
        let line: String = line
            .chars()
            .map(|c| {
                if limits::forbidden(c) {
                    char::REPLACEMENT_CHARACTER
                } else {
                    c
                }
            })
            .collect();
        if text.len() + usize::from(kept > 0) + line.len() > limits::PLACEHOLDER_BYTES - 96 {
            bytes_limited = true;
            break;
        }
        if kept > 0 {
            text.push('\n')
        }
        text.push_str(&line);
        kept += 1;
    }
    if kept < total {
        let reason = if bytes_limited {
            format!("{} KiB", limits::PLACEHOLDER_BYTES / 1024)
        } else {
            format!("{}-item", limits::PLACEHOLDER_ITEMS)
        };
        if kept > 0 {
            text.push('\n')
        }
        text.push_str(&format!(
            "… and {} more ({reason} limit for one filled-in placeholder)",
            total - kept
        ));
    }
    (text, kept < total)
}
pub(super) fn resolve(
    template: &str,
    declaration: &Value,
    cause: &Value,
    created: &BTreeMap<String, Vec<String>>,
) -> io::Result<(String, Vec<Value>)> {
    let mut message = String::new();
    let mut values = Vec::new();
    let mut cache: HashMap<&str, String> = HashMap::new();
    let mut remaining = template;
    let kind = cause["kind"].as_str().unwrap_or("run-now");
    for (literal, name) in placeholders(template)? {
        let (prefix, suffix) = remaining
            .split_once(literal)
            .ok_or_else(|| invalid("Invalid Automation placeholder."))?;
        let text = if let Some(value) = cache.get(name) {
            value
        } else {
            let (value, truncated) = match name {
                "trigger.summary" => {
                    let slot = cause["slotAt"].as_str().unwrap_or("");
                    let summary = match kind {
                        "scheduled" => format!("Scheduled run for {slot}."),
                        "resume" => format!("Caught-up run for the {slot} slot."),
                        "files-changed" => changed_summary(
                            cause,
                            declaration["trigger"]["watch"]["path"]
                                .as_str()
                                .unwrap_or(""),
                        ),
                        _ => "Started by hand.".to_owned(),
                    };
                    (summary, false)
                }
                "trigger.changedFiles" if kind == "files-changed" => {
                    let paths = cause["changedPaths"]
                        .as_array()
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    list(
                        paths.iter().map(|s| s.as_str().unwrap_or("")),
                        "(no changed files)",
                    )
                }
                "trigger.changedFiles" => {
                    let clause = match kind {
                        "scheduled" => "this was a scheduled run",
                        "resume" => "this was a caught-up run",
                        _ => "this run was started by hand",
                    };
                    (format!("(no changed files: {clause})"), false)
                }
                _ => {
                    let step = name
                        .trim_start_matches("steps.")
                        .trim_end_matches(".createdFiles");
                    let files = created
                        .get(step)
                        .ok_or_else(|| invalid("No created-files evidence for this Chat."))?;
                    list(files.iter().map(String::as_str), "(no files created)")
                }
            };
            values
                .push(json!({"name":name,"text":value,"bytes":value.len(),"truncated":truncated}));
            cache.entry(name).or_insert(value)
        };
        if message.len() + prefix.len() + text.len() > limits::RESOLVED_MESSAGE_BYTES {
            return Err(invalid(
                "The filled-in message exceeds the 8192 KiB limit in Settings → Automations → Limits.",
            ));
        }
        message.push_str(prefix);
        message.push_str(text);
        remaining = suffix;
    }
    if message.len() + remaining.len() > limits::RESOLVED_MESSAGE_BYTES {
        return Err(invalid(
            "The filled-in message exceeds the 8192 KiB limit in Settings → Automations → Limits.",
        ));
    }
    message.push_str(remaining);
    Ok((message, values))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn values_are_literal_and_the_receipt_contains_each_name_once() {
        let cause = json!({"kind":"files-changed","changedPaths":["{{trigger.summary}}","control\u{202e}"],"changedCount":2,"connectedFolderId":"folder"});
        let (message, values) = resolve(
            "{{trigger.changedFiles}}; {{trigger.summary}}; {{trigger.changedFiles}}",
            &json!({}),
            &cause,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values[0]["text"], "{{trigger.summary}}\ncontrol�");
        assert_eq!(message.matches("{{trigger.summary}}").count(), 2);
        assert!(message.contains("2 file(s) changed at the top level in Connected Folder folder."));
    }
    #[test]
    fn bounded_lists_name_the_limit_and_oversize_hops_refuse_before_start() {
        let files = vec!["name"; limits::PLACEHOLDER_ITEMS + 3];
        let (text, cut) = list(files.into_iter(), "empty");
        assert!(
            cut && text.ends_with("… and 3 more (10000-item limit for one filled-in placeholder)")
        );
        let huge = vec!["x".repeat(20_000); 100];
        let cause = json!({"kind":"files-changed","changedPaths":huge});
        assert!(
            resolve(
                &"{{trigger.changedFiles}}".repeat(9),
                &Value::Null,
                &cause,
                &BTreeMap::new()
            )
            .is_err()
        );
        let projection = crate::limits::request_projection(&format!(
            "{}🍋",
            "x".repeat(limits::REQUEST_CONTENT_BYTES - 1)
        ));
        assert_eq!(projection.len(), limits::REQUEST_CONTENT_BYTES - 1);
    }
}
