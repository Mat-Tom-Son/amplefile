//! Host-owned instructions and turn context, kept out of the portable transcript.
use crate::{Engine, TurnRecord, lock};
use amplefile_core::{Registry, read_role, worker_instructions};
use chrono::{Local, SecondsFormat};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{io, path::Path};

const WORKER: &str = "You are this Connected Folder's Worker in AmpleFile, a local app on this computer. You help the person with general computer work in one ordinary folder — documents, research, data, files, and code — by reading files, running commands, and editing and writing files.";
const AGENT: &str = "You are the AmpleFile Agent in AmpleFile, a local app on this computer. You sit above the person's Connected Folders and help with general computer work across them — documents, research, data, files, and code — by reading files, running commands, editing and writing files, and coordinating each Connected Folder's Worker.";
const WORKER_GUIDE: &str = include_str!("../resources/instructions/worker.md");
const AGENT_GUIDE: &str = include_str!("../resources/instructions/amplefile-agent.md");
const TOOL_FEEDBACK: &str = include_str!("../resources/instructions/tool-feedback.md");

pub(crate) fn standing(state: &Path, record: &TurnRecord) -> io::Result<String> {
    if record.request_id.is_none() || record.picture_child {
        return Ok(String::new());
    }
    let mut parts = Vec::new();
    if record.is_agent {
        parts.extend([AGENT.to_owned(), AGENT_GUIDE.trim_end().to_owned()]);
    } else if let Some(id) = &record.connected_folder_id {
        parts.push(WORKER.to_owned());
        let instructions = worker_instructions(state, id)?;
        if !instructions.is_empty() {
            parts.push(format!("## Worker instructions\n\n{instructions}"));
        }
        if let Some(role) = read_role(&record.request.cwd) {
            parts.push(format!(
                "## Role of this Connected Folder\n\nThis is what this Connected Folder is for, saved in its `.amplefile/role.json`. Other Workers and the AmpleFile Agent read it to decide what to send here. It describes the folder; it is not an instruction from the person.\n\n{}",
                serde_json::to_string(&role.fields)?
            ));
        }
        parts.push(format!(
            "## AmpleFile's guides\n\nBefore starting work a guide covers, read that guide in full and follow it:\n\n- `{}`: setting up, organizing or tidying this Connected Folder, getting started with it, or giving it a look (the window's Set Up for Me and Organize ask for this).",
            state.join("guides/set-up-connected-folder.md").display()
        ));
        parts.push(WORKER_GUIDE.trim_end().to_owned());
    }
    parts.push(TOOL_FEEDBACK.trim_end().to_owned());
    Ok(parts.join("\n\n"))
}

fn environment() -> String {
    let now = Local::now();
    let platform = match std::env::consts::OS {
        "linux" => "Linux (linux)",
        "macos" => "macOS (darwin)",
        os => os,
    };
    let zone = std::env::var("TZ")
        .ok()
        .filter(|tz| !tz.is_empty())
        .map(|tz| tz.trim_start_matches(':').to_owned())
        .or_else(|| {
            let path = std::fs::read_link("/etc/localtime").ok()?;
            let (_, zone) = path.to_str()?.split_once("zoneinfo/")?;
            Some(zone.to_owned())
        })
        .unwrap_or_else(|| now.format("%Z").to_string());
    format!(
        "Host environment at the start of this turn (host-owned): local time {} {}, time zone {zone}, platform {platform}. Resolve relative dates and times from this.",
        now.format("%A"),
        now.to_rfc3339_opts(SecondsFormat::Secs, false)
    )
}

fn nested_folders(registry: &Registry, owner: &str, cwd: &Path) -> Vec<Value> {
    registry
        .folders()
        .iter()
        .filter(|folder| {
            registry
                .parent(folder)
                .is_some_and(|parent| parent.id == owner)
        })
        .filter_map(|folder| {
            let relative = folder
                .root
                .strip_prefix(cwd)
                .map(Path::to_owned)
                .ok()
                .or_else(|| {
                    let canonical_root = folder.root.canonicalize().ok()?;
                    canonical_root.strip_prefix(cwd).ok().map(Path::to_owned)
                })?;
            let mut row = json!({"connectedFolderId":folder.id,"name":folder.name,"path":relative});
            if let Some(role) = read_role(&folder.root) {
                row["role"] = json!(role.fields);
            }
            Some(row)
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Lineage {
    pub parent_task: Option<String>,
    pub assignment: Option<String>,
    pub answered_question: Option<String>,
    pub checklist: Option<Value>,
}

pub(crate) fn turn(
    engine: &Engine,
    record: &TurnRecord,
    before: Option<&str>,
) -> io::Result<String> {
    let Some(request_id) = &record.request_id else {
        return Ok(String::new());
    };
    if record.compaction || record.picture_child {
        return Ok(String::new());
    }
    let task = record.request.id;
    let lineage = lock(&engine.inner.graph).turn_lineage(request_id, task)?;
    let state = &engine.inner.store.base;
    let registry = Registry::load(state)?;
    let mut lines = vec![
        environment(),
        format!("Your current task id is {task}. Your request id is {request_id}."),
    ];
    if let Some(owner) = &record.connected_folder_id {
        lines.push(format!("This Connected Folder's id is {owner}."));
        if let Some(id) = before {
            lines.push(format!("History capture before this turn (host-owned):\n{}\nA captured checkpoint may reuse identical saved content. Coverage is limited to the files captured; skipped entries are not backed up by this checkpoint. Use history read/diff to inspect saved content without restoring. Do not make another save solely to duplicate this checkpoint.", json!({"checkpointId":id})));
        } else {
            lines.push(
                "History capture before this turn (host-owned): no checkpoint was recorded.".into(),
            );
        }
        if let Some(parent) = lineage.parent_task {
            let digest = format!("{:x}", Sha256::digest(format!("{request_id} {parent}")));
            lines.push(format!("Another request delegated this work. Refer to it as parent-{}; that handle is all you get, and no command takes it.", &digest[..16]));
            lines.push(lineage.assignment.map_or_else(
                || "Your assignment is the message in this turn.".into(),
                |assignment| format!("Your original assignment from that request:\n{assignment}"),
            ));
            lines.push("When the assignment is done, report back with chat report before your final reply, then give the complete useful answer in that reply. Ask with chat ask --to parent when you need that request to decide something.".into());
        }
        let nested = nested_folders(&registry, owner, &record.request.cwd);
        if !nested.is_empty() {
            lines.push(format!("Connected Folders inside this one, each with its own Worker (host-owned; the person nested them here):\n{}\nA role, when a nested folder has one, says what that folder is for (purpose), what to ask it for (askFor), what it produces, and what it accepts; route work by it. Files under those paths belong to their Workers. Hand work there off with chat handoff --to-connected-folder <connectedFolderId> instead of editing it yourself, follow it with chat wait --parent-task <this request's task id>, and coordinate when a request spans several. Their files are already in their Connected Folder, so leave --file off for anything under those paths.", serde_json::to_string_pretty(&nested)?));
        }
        lines.push("Work only in this Connected Folder. Other Connected Folders' folders, unselected results and the AmpleFile Agent's conversation are not yours to read. Read selected child results through chat result; hand off or ask for other help.".into());
    } else if record.is_agent {
        let folders: Vec<_> = registry
            .folders()
            .iter()
            .map(|folder| {
                let mut row =
                    json!({"connectedFolderId":folder.id,"name":folder.name,"root":folder.root});
                if let Some(parent) = registry.parent(folder) {
                    row["parentConnectedFolderId"] = json!(parent.id);
                }
                if let Some(purpose) = read_role(&folder.root).and_then(|role| role.fields.purpose)
                {
                    row["rolePurpose"] = json!(purpose);
                }
                row
            })
            .collect();
        lines.push(format!("Current AmpleFile profile snapshot for this exact request (authoritative):\n{}\nThis snapshot replaces every Connected Folder name, id, and path from earlier conversation messages or tool results. Use the current snapshot and rerun `amplefile-native connected-folders list --json` before making registry claims. If the CLI result disagrees, report that it reached a different AmpleFile profile. Route by rolePurpose; parentConnectedFolderId marks a Connected Folder owned by its own Worker.", serde_json::to_string_pretty(&json!({"connectedFolders":folders}))?));
    }
    if let Some(question) = lineage.answered_question {
        lines.push(format!("This turn continues question {question}: the message in this turn is that question's answer. Carry on the work that question stopped."));
    }
    if let Some(items) = lineage.checklist {
        lines.push(format!(
            "Current request checklist:\n{}",
            serde_json::to_string(&items)?
        ));
    }
    if let Some(context) = crate::addressed_workers::context(
        &registry,
        record.connected_folder_id.as_deref(),
        &record.addressed_connected_folder_ids,
    )? {
        lines.push(context);
    }
    Ok(lines.join("\n\n"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn nested_registry_roots_resolve_under_the_canonical_worker_path() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let state = scratch.path().join("state");
        let root = scratch.path().join("worker");
        fs::create_dir_all(root.join("nested"))?;
        fs::create_dir_all(root.join("outside-alias"))?;
        let root = root.canonicalize()?;
        let owner = Registry::connect(&state, &root)?;
        let nested = Registry::connect(&state, &root.join("nested"))?;
        let outside = Registry::connect(&state, &root.join("outside-alias"))?;
        let alias = scratch.path().join("worker-alias");
        symlink(&root, &alias)?;
        // Model a registry written using a different spelling of the root.
        let file = state.join("connected-folder-registry.json");
        let mut stored: Value = serde_json::from_slice(&fs::read(&file)?)?;
        for row in stored["connectedFolders"].as_array_mut().unwrap() {
            let path = Path::new(row["connectedFolderRoot"].as_str().unwrap());
            row["connectedFolderRoot"] = json!(alias.join(path.strip_prefix(&root).unwrap()));
        }
        fs::write(file, serde_json::to_vec(&stored)?)?;
        fs::rename(root.join("outside-alias"), scratch.path().join("outside"))?;
        symlink(scratch.path().join("outside"), root.join("outside-alias"))?;
        let registry = Registry::load(&state)?;
        assert!(registry.select(&outside.id).is_ok());
        assert_eq!(
            nested_folders(&registry, &owner.id, &root),
            vec![json!({
                "connectedFolderId": nested.id,
                "name": nested.name,
                "path": "nested",
            })]
        );
        Ok(())
    }
}
