//! Worker instructions are machine-local and keyed by portable folder id.
use crate::portable::*;
use rustix::fs::{self, FlockOperation};
use serde_json::{Value, json};
use std::{os::fd::OwnedFd, path::Path};
const FILE: &str = "model-preferences.json";
fn load(dir: &OwnedFd) -> crate::CoreResult<Value> {
    let v = optional(json_at::<Value>(dir, FILE, 64 * 1024 * 1024))?
        .unwrap_or_else(|| json!({"version":2,"scopes":{}}));
    if v["version"] != 2 || !v["scopes"].is_object() {
        return Err(invalid("Invalid Worker instructions file.").into());
    }
    Ok(v)
}
fn normalize(text: &str) -> crate::CoreResult<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim();
    if text.encode_utf16().count() > 1024 * 1024
        || text.chars().any(
            |c| matches!(c as u32,0..=8|11..=12|14..=31|127..=159|0x202a..=0x202e|0x2066..=0x2069),
        )
    {
        return Err(invalid(
            "Worker instructions exceed the character limit or contain unsupported control characters.",
        ).into());
    }
    Ok(text.to_owned())
}
pub fn worker_instructions(state: &Path, id: &str) -> crate::CoreResult<String> {
    let v = load(&root_dir_no_link(state)?)?;
    normalize(
        v["scopes"][format!("connected-folder:{id}")]["instructions"]
            .as_str()
            .unwrap_or_default(),
    )
}
pub fn set_worker_instructions(
    state: &Path,
    id: &str,
    text: &str,
    append: bool,
) -> crate::CoreResult<Value> {
    let dir = root_dir_no_link(state)?;
    fs::flock(&dir, FlockOperation::LockExclusive)?;
    let mut v = load(&dir)?;
    let key = format!("connected-folder:{id}");
    let current = normalize(
        v["scopes"][&key]["instructions"]
            .as_str()
            .unwrap_or_default(),
    )?;
    let mut instructions = normalize(text)?;
    let mut result = json!({});
    if append {
        if instructions.is_empty() {
            return Err(invalid("Provide the line to add.").into());
        }
        let changed = !current.lines().any(|s| s.trim() == instructions);
        result["appended"] = json!(changed);
        instructions = if !changed {
            current.clone()
        } else if current.is_empty() {
            instructions
        } else {
            normalize(&format!("{current}\n{instructions}"))?
        };
    }
    if current != instructions {
        if instructions.is_empty() {
            if let Some(scopes) = v["scopes"].as_object_mut() {
                scopes.remove(&key);
            }
        } else {
            v["scopes"][key] = json!({"instructions":instructions});
        }
        atomic_json(&dir, FILE, &v, true)?;
    }
    result["instructions"] = json!(instructions);
    Ok(result)
}
