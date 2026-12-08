//! Read the durable authority record as a unit. If it is damaged, keep it
//! intact and leave the rest of the host available.
use super::{digest, millis, normalize_stored};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::OpenOptions,
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

pub(super) fn load(path: &Path) -> (Value, Option<String>) {
    let empty = || json!({"schemaVersion":3,"automations":[]});
    match read(path) {
        Ok(file) => (file.unwrap_or_else(empty), None),
        Err(reason) => (
            empty(),
            Some(format!(
                "The automation store at {} {reason}.",
                path.display()
            )),
        ),
    }
}

fn read(path: &Path) -> Result<Option<Value>, String> {
    const MAX_BYTES: u64 = 512 * 1024 * 1024;
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("could not be read ({e})")),
    };
    let info = file
        .metadata()
        .map_err(|e| format!("could not be read ({e})"))?;
    if !info.is_file() {
        return Err("is not a regular file".into());
    }
    if info.len() > MAX_BYTES {
        return Err("is oversized".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("could not be read ({e})"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("is oversized".into());
    }
    let raw: Value = serde_json::from_slice(&bytes).map_err(|_| "is not readable JSON")?;
    let map = raw.as_object().ok_or("is not an automation record")?;
    if let Some(key) = map
        .keys()
        .find(|key| !matches!(key.as_str(), "schemaVersion" | "automations"))
    {
        return Err(format!("carries the unknown field {key}"));
    }
    if raw["schemaVersion"] != 3 {
        let version = &raw["schemaVersion"];
        return Err(if version.as_u64().is_some_and(|number| number > 3) {
            format!("was written by a newer AmpleFile (schema version {version})")
        } else {
            format!("uses the unsupported schema version {version}")
        });
    }
    let mut ids = HashSet::new();
    let mut valid = Vec::new();
    let rows = raw["automations"]
        .as_array()
        .ok_or("does not list its automations")?;
    for (index, row) in rows.iter().enumerate() {
        let declaration = &row["declaration"];
        if retired(declaration) {
            continue;
        }
        validate_record(row)
            .map_err(|issue| format!("holds an invalid automation at index {index}: {issue}"))?;
        let id = declaration["id"]
            .as_str()
            .ok_or("holds an invalid automation id")?;
        if !ids.insert(id) {
            return Err(format!("holds the duplicate automation id {id}"));
        }
        valid.push(row);
    }
    Ok(Some(json!({"schemaVersion":3,"automations":valid})))
}

fn retired(declaration: &Value) -> bool {
    if declaration["trigger"]["kind"] == "on-settled" {
        return true;
    }
    declaration["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|step| {
            step["kind"] == "check"
                || (declaration["version"].as_u64().is_some_and(|v| v >= 4)
                    && matches!(step["kind"].as_str(), Some("chat" | "agent"))
                    && step["message"].as_str().is_some_and(|message| {
                        message
                            .split("{{")
                            .skip(1)
                            .filter_map(|tail| tail.split_once("}}"))
                            .any(|(placeholder, _)| placeholder.trim() == "trigger.findings")
                    }))
        })
}

fn validate_record(row: &Value) -> Result<(), String> {
    let declaration = normalize_stored(row["declaration"].clone())
        .map_err(|e| format!("its declaration is invalid ({e})"))?;
    let sum = digest(&declaration).map_err(|e| e.to_string())?;
    if row["digest"] != sum {
        return Err("its digest does not match its declaration".into());
    }
    let health = row["health"].as_str();
    if !matches!(
        health,
        Some("enabled" | "disabled" | "suspended" | "completed")
    ) {
        return Err("its health state is unknown".into());
    }
    // A native restore can introduce an inert declaration without grants.
    let grants = row["grants"]
        .as_array()
        .filter(|grants| grants.len() <= 32)
        .ok_or("its grant history is missing or oversized")?;
    if matches!(health, Some("enabled" | "completed")) {
        let grant = grants
            .last()
            .ok_or("its grant history is missing or oversized")?;
        if grant["digest"] != sum {
            return Err("its live grant does not pin its declaration digest".into());
        }
    }
    if grants.iter().any(|grant| {
        grant["requestId"]
            .as_str()
            .is_none_or(|v| v.trim().is_empty())
            || millis(&grant["enabledAt"]).is_none()
            || grant["surface"].as_str().is_none()
            || grant["digest"]
                .as_str()
                .is_none_or(|v| v.len() != 64 || !v.bytes().all(|c| c.is_ascii_hexdigit()))
    }) {
        return Err("its grant history is invalid".into());
    }
    Ok(())
}
