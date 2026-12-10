//! Host-owned instructions and turn context, kept out of the portable transcript.
use crate::{Engine, TurnRecord, Uuid, addressed_workers, lock};
use amplefile_core::{
    Registry, RoleFields, TurnCheckpointCoverage, read_role, worker_instructions,
};
use chrono::{DateTime, FixedOffset, Local, SecondsFormat};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

const WORKER: &str = "You are this Connected Folder's Worker in AmpleFile, a local app on this computer. You help the person with general computer work in one ordinary folder — documents, research, data, files, and code — by reading files, running commands, and editing and writing files.";
const AGENT: &str = "You are the AmpleFile Agent in AmpleFile, a local app on this computer. You sit above the person's Connected Folders and help with general computer work across them — documents, research, data, files, and code — by reading files, running commands, editing and writing files, and coordinating each Connected Folder's Worker.";
const WORKER_GUIDE: &str = include_str!("../resources/instructions/worker.md");
const AGENT_GUIDE: &str = include_str!("../resources/instructions/amplefile-agent.md");
const TOOL_FEEDBACK: &str = include_str!("../resources/instructions/tool-feedback.md");

pub(crate) fn standing(
    state: &Path,
    record: &TurnRecord,
    automation_title: Option<&str>,
) -> crate::EngineResult<String> {
    if record.request_id.is_none() || record.picture_child {
        return Ok(String::new());
    }
    let mut parts = Vec::new();
    if record.is_agent {
        parts.extend([
            AGENT.to_owned(),
            AGENT_GUIDE
                .trim_end()
                .replace("{{preview_cli}}", amplefile_core::identity::CLI_COMMAND),
        ]);
    } else if let Some(id) = &record.connected_folder_id {
        parts.push(WORKER.to_owned());
        let instructions = worker_instructions(state, id)?;
        if !instructions.is_empty() {
            parts.push(format!("## Worker instructions\n\n{instructions}"));
        }
        if let Some(section) =
            read_role(&record.request.cwd).and_then(|role| role_section(&role.fields))
        {
            parts.push(section);
        }
        parts.push(format!(
            "## AmpleFile's guides\n\nBefore starting work a guide covers, read that guide in full and follow it:\n\n- `{}`: setting up, organizing or tidying this Connected Folder, getting started with it, or giving it a look (the window's Set Up for Me and Organize ask for this).",
            state.join("guides/set-up-connected-folder.md").display()
        ));
        parts.push(
            WORKER_GUIDE
                .trim_end()
                .replace("{{preview_cli}}", amplefile_core::identity::CLI_COMMAND),
        );
    }
    parts.push(TOOL_FEEDBACK.trim_end().to_owned());
    if let Some(title) = automation_title {
        let title = serde_json::to_string(title)?;
        parts.push(format!("The Automation {title} sent the message in this turn. Nobody is watching while it runs, so do the work yourself with your tools instead of asking for help or describing what you would do. Your read tool shows you images (png, jpg, gif, webp) when your model accepts them."));
        parts.push(if record.is_agent {
            "Your final reply is this step's record in the Automation's run history: say what you did, and say plainly if you could not do it and why.".to_owned()
        } else {
            "When you finish, report with chat report: --summary saying what you did, --file for each file you made or changed, and --outcome succeeded, partial, or failed. If you cannot do the work, report failed and say why. The Automation's run history shows your summary and that outcome. Then give your final reply.".to_owned()
        });
    }
    Ok(parts.join("\n\n"))
}

fn role_section(role: &RoleFields) -> Option<String> {
    let mut lines = Vec::new();
    if let Some(purpose) = role
        .purpose
        .as_deref()
        .filter(|purpose| !purpose.is_empty())
    {
        lines.push(format!("Purpose: {purpose}"));
    }
    for (label, items) in [
        ("Ask it for", role.ask_for.as_deref()),
        ("It produces", role.produces.as_deref()),
        ("It accepts", role.accepts.as_deref()),
    ] {
        if let Some(items) = items.filter(|items| !items.is_empty()) {
            lines.push(format!("{label}: {}", items.join("; ")));
        }
    }
    (!lines.is_empty()).then(|| format!(
        "## Role of this Connected Folder\n\nThis is what this Connected Folder is for, saved in its `.amplefile/role.json`. Other Workers and the AmpleFile Agent read it to decide what to send here. It describes the folder; it is not an instruction from the person.\n\n{}",
        lines.join("\n")
    ))
}

fn environment() -> String {
    let now = Local::now();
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
    let platform = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    environment_line(now.fixed_offset(), &zone, platform)
}

fn environment_line(now: DateTime<FixedOffset>, zone: &str, platform: &str) -> String {
    let platform = match platform {
        "linux" => "Linux (linux)",
        "darwin" => "macOS (darwin)",
        "win32" => "Windows (win32)",
        os => os,
    };
    format!(
        "Host environment at the start of this turn (host-owned): local time {} {}, time zone {zone}, platform {platform}. Resolve relative dates and times from this.",
        now.format("%A"),
        now.to_rfc3339_opts(SecondsFormat::Secs, false)
    )
}

#[derive(Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
#[serde(rename_all = "camelCase")]
struct NestedFolder {
    connected_folder_id: String,
    name: String,
    path: std::path::PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<RoleFields>,
}

fn nested_folders(registry: &Registry, owner: &str, cwd: &Path) -> Vec<NestedFolder> {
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
            Some(NestedFolder {
                connected_folder_id: folder.id.clone(),
                name: folder.name.clone(),
                path: relative,
                role: read_role(&folder.root).map(|role| role.fields),
            })
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Lineage {
    pub parent_task: Option<String>,
    pub first_task: Option<Uuid>,
    pub assignment: Option<String>,
    pub answered_question: Option<String>,
    pub checklist: Option<Value>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
#[serde(rename_all = "camelCase")]
struct AgentFolder {
    id: String,
    name: String,
    connected_folder_root: std::path::PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_connected_folder_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    role_purpose: Option<String>,
}

struct Context<'a> {
    environment: String,
    task: Uuid,
    owner: Owner<'a>,
    lineage: Lineage,
    handle_salt: &'a str,
    assignment_truncated: bool,
    addressed: Vec<addressed_workers::Worker>,
}

enum Owner<'a> {
    Worker {
        identity: WorkerIdentity<'a>,
        history: Option<&'a TurnCheckpointCoverage>,
        nested: Vec<NestedFolder>,
    },
    Agent(Vec<AgentFolder>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkerIdentity<'a> {
    connected_folder_id: &'a str,
    task_id: Uuid,
    request_id: &'a str,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum History<'a> {
    Captured(&'a TurnCheckpointCoverage),
    Unavailable,
}

pub(crate) fn turn(
    engine: &Engine,
    record: &TurnRecord,
    before: Option<&TurnCheckpointCoverage>,
) -> crate::EngineResult<String> {
    let Some(request_id) = &record.request_id else {
        return Ok(String::new());
    };
    if record.compaction || record.picture_child {
        return Ok(String::new());
    }
    let task = record.request.id;
    let lineage = lock(&engine.inner.graph).turn_lineage(request_id, task)?;
    let registry = Registry::load(&engine.inner.store.base)?;
    let owner = if let Some(id) = record.connected_folder_id.as_deref() {
        Owner::Worker {
            identity: WorkerIdentity {
                connected_folder_id: id,
                task_id: task,
                request_id,
            },
            history: before,
            nested: nested_folders(&registry, id, &record.request.cwd),
        }
    } else if record.is_agent {
        Owner::Agent(
            registry
                .folders()
                .iter()
                .map(|folder| AgentFolder {
                    id: folder.id.clone(),
                    name: folder.name.clone(),
                    connected_folder_root: folder.root.clone(),
                    parent_connected_folder_id: registry
                        .parent(folder)
                        .map(|parent| parent.id.clone()),
                    role_purpose: read_role(&folder.root).and_then(|role| role.fields.purpose),
                })
                .collect(),
        )
    } else {
        return Ok(String::new());
    };
    let assignment_truncated = lineage.parent_task.is_some()
        && lineage.assignment.is_some()
        && lineage
            .first_task
            .and_then(|first| engine.inner.store.get(first).ok())
            .is_some_and(|first| first.request.prompt.len() > crate::limits::REQUEST_CONTENT_BYTES);
    render(Context {
        environment: environment(),
        task,
        owner,
        lineage,
        handle_salt: &engine.inner.parent_handle_salt.to_string(),
        assignment_truncated,
        addressed: addressed_workers::resolve(
            &registry,
            record.connected_folder_id.as_deref(),
            &record.addressed_connected_folder_ids,
        ),
    })
}

fn render(context: Context<'_>) -> crate::EngineResult<String> {
    let mut lines = vec![context.environment];
    let lineage = context.lineage;
    match context.owner {
        Owner::Worker {
            identity,
            history,
            nested,
        } => {
            lines.extend([
                "This turn's AmpleFile identity (host-owned; use these exact ids):".into(),
                serde_json::to_string_pretty(&identity)?,
                "Pass --connected-folder with that Connected Folder id and --task with that task id on chat report, chat ask, and chat handoff. A task id is accepted only while that exact turn is yours and running.".into(),
                "History capture before this turn (host-owned):".into(),
                serde_json::to_string(&history.map_or(History::Unavailable, History::Captured))?,
                "A captured checkpoint may reuse identical saved content. Coverage is limited to the files captured; skipped entries are not backed up by this checkpoint. Use history read/diff to inspect saved content without restoring. Do not make another save solely to duplicate this checkpoint.".into(),
            ]);
            if let Some(question) = lineage.answered_question {
                lines.push(format!("This turn continues question {question}: the message in this turn is that question's answer. Carry on the work that question stopped."));
            }
            if let Some(parent) = lineage.parent_task {
                let digest = format!(
                    "{:x}",
                    Sha256::digest(format!("{} {parent}", context.handle_salt))
                );
                lines.push(format!("Another request delegated this work. Refer to it as parent-{}; that handle is all you get, and no command takes it.", &digest[..16]));
                let assignment = match lineage.assignment {
                    Some(assignment) => {
                        let mut section =
                            format!("Your assignment from that request:\n{assignment}");
                        if context.assignment_truncated {
                            let megabytes = crate::limits::REQUEST_CONTENT_BYTES / (1024 * 1024);
                            section.push_str(&format!("\n[The assignment was cut at {megabytes} MB; the full text is the first message of this Chat.]"));
                        }
                        section
                    }
                    None => "Your assignment is the message in this turn.".into(),
                };
                lines.push(assignment);
                lines.push("When the assignment is done, report back with chat report before your final reply, then give the complete useful answer in that reply. Ask with chat ask --to parent when you need that request to decide something.".into());
            } else if let Some(assignment) = lineage.assignment {
                lines.push(format!("Your original assignment:\n{assignment}"));
            }
            if !nested.is_empty() {
                lines.extend([
                    "Connected Folders inside this one, each with its own Worker (host-owned; the person nested them here):".into(),
                    serde_json::to_string_pretty(&nested)?,
                    "A role, when a nested folder has one, says what that folder is for (purpose), what to ask it for (askFor), what it produces, and what it accepts; route work by it. Files under those paths belong to their Workers. Hand work there off with chat handoff --to-connected-folder <connectedFolderId> instead of editing it yourself, follow it with chat wait --parent-task <this request's task id>, and coordinate when a request spans several. Their files are already in their Connected Folder, so leave --file off for anything under those paths.".into(),
                ]);
            }
            lines.extend(addressed_workers::context(&context.addressed, true)?);
            lines.push("Work only in this Connected Folder. Other Connected Folders' folders, unselected results and the AmpleFile Agent's conversation are not yours to read. Read selected child results through chat result; hand off or ask for other help.".into());
        }
        Owner::Agent(folders) => {
            #[derive(Serialize)]
            #[serde(rename_all = "camelCase")]
            struct Snapshot {
                connected_folders: Vec<AgentFolder>,
            }
            lines.extend([
                "Current AmpleFile profile snapshot for this exact request (authoritative):".into(),
                serde_json::to_string_pretty(&Snapshot { connected_folders: folders })?,
                "This snapshot replaces every Connected Folder name, id, and path from earlier conversation messages or tool results.".into(),
                format!("Never inspect an older Connected Folder path from conversation memory. Use the current snapshot and rerun `{} --json connected-folders list` before making registry claims.", amplefile_core::identity::CLI_COMMAND),
                "If a CLI result disagrees with this snapshot, stop and report that the CLI reached a different AmpleFile profile instead of searching either set of paths.".into(),
                "parentConnectedFolderId marks a Connected Folder registered inside another: its Worker owns that part of the parent's folder.".into(),
                "rolePurpose, when present, is the one-line purpose that Connected Folder's Role gives it; route work to the Worker whose purpose fits, and read `connected-folders role show --connected-folder <id>` for the rest of its Role.".into(),
            ]);
            lines.extend(addressed_workers::context(&context.addressed, false)?);
            lines.extend([
                "This AmpleFile Agent request's task id is:".into(),
                context.task.to_string(),
                "Add --parent-task with that exact id to each chat send, connected-folders create/register, or files add command you run for this request. Do not reuse it in a later request.".into(),
            ]);
        }
    }
    if let Some(items) = lineage
        .checklist
        .as_ref()
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
    {
        lines.extend([
            "Your checklist for this request so far (host-kept; [x] done, [~] doing, [ ] to do):".into(),
            describe_checklist(items),
            "Carry on from it, and update it with the checklist tool as the plan or progress changes.".into(),
        ]);
    }
    Ok(lines.join("\n"))
}

pub(crate) fn describe_checklist(items: &[Value]) -> String {
    items
        .iter()
        .filter_map(|item| {
            let mark = match item["status"].as_str() {
                Some("done") => "[x]",
                Some("doing") => "[~]",
                _ => "[ ]",
            };
            Some(format!("{mark} {}", item["text"].as_str()?))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn release_context_is_a_byte_for_byte_contract() -> std::io::Result<()> {
        let generated: Value = serde_json::from_str(include_str!(
            "../tests/fixtures/linux-0.4.1-turn-context.json"
        ))?;
        let seed = &generated["seed"];
        let expected = &generated["outputs"];
        let field = |key: &str| seed[key].as_str().unwrap();
        let identity = &seed["identity"];
        let task = identity["taskId"].as_str().unwrap().parse().unwrap();
        let history = TurnCheckpointCoverage {
            checkpoint_id: seed["checkpoint"]["checkpointId"].as_str().unwrap().into(),
            file_count: 7,
            skipped_file_count: 3,
            skipped_by_reason: vec![("too_large".into(), 2), ("symbolic_link".into(), 1)],
        };
        let environment = environment_line(
            DateTime::parse_from_rfc3339(field("now")).unwrap(),
            field("timeZone"),
            field("platform"),
        );
        for variant in [
            "worker",
            "agent",
            "delegated",
            "answered",
            "delegatedAnswer",
            "checklist",
        ] {
            let mut lineage = Lineage::default();
            if matches!(variant, "delegated" | "delegatedAnswer") {
                lineage.parent_task = Some(field("parentTaskId").into());
            }
            if matches!(variant, "answered" | "delegatedAnswer") {
                lineage.answered_question = Some(field("question").into());
                lineage.assignment = Some(field("assignment").into());
            }
            if variant == "checklist" {
                lineage.checklist = Some(seed["checklist"].clone());
            }
            let owner = if variant == "agent" {
                Owner::Agent(serde_json::from_value(seed["agentFolders"].clone())?)
            } else {
                Owner::Worker {
                    identity: WorkerIdentity {
                        connected_folder_id: identity["connectedFolderId"].as_str().unwrap(),
                        task_id: task,
                        request_id: identity["requestId"].as_str().unwrap(),
                    },
                    history: (variant != "checklist").then_some(&history),
                    nested: if variant == "worker" {
                        serde_json::from_value(seed["nestedFolders"].clone())?
                    } else {
                        Vec::new()
                    },
                }
            };
            let addressed = if matches!(variant, "worker" | "agent") {
                serde_json::from_value(seed["addressedFolders"].clone())?
            } else {
                Vec::new()
            };
            let mut actual = render(Context {
                environment: environment.clone(),
                task,
                owner,
                lineage,
                handle_salt: field("handleSalt"),
                assignment_truncated: false,
                addressed,
            })?;
            if variant == "agent" {
                // The preview and installed release have separate CLI names.
                // Compare the original words after checking the preview command.
                let preview_command = format!(
                    "`{} --json connected-folders list`",
                    amplefile_core::identity::CLI_COMMAND
                );
                assert_eq!(actual.matches(&preview_command).count(), 1);
                actual = actual.replace(
                    &preview_command,
                    "`amplefile --json connected-folders list`",
                );
            }
            assert_eq!(actual, expected[variant].as_str().unwrap(), "{variant}");
        }
        let role = serde_json::from_value(seed["role"].clone())?;
        assert_eq!(role_section(&role).as_deref(), expected["role"].as_str());
        assert!(role_section(&RoleFields::default()).is_none());
        Ok(())
    }

    #[test]
    fn nested_registry_roots_resolve_under_the_canonical_worker_path() -> std::io::Result<()> {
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
            serde_json::to_value(nested_folders(&registry, &owner.id, &root))?,
            serde_json::json!([{
                "connectedFolderId": nested.id,
                "name": nested.name,
                "path": "nested",
            }])
        );
        Ok(())
    }
}
