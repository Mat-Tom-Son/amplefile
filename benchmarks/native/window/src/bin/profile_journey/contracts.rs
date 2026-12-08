//! Public CLI contracts on the same released profile. Record field paths,
//! JSON types, command, exit status and selected semantic invariants, with no
//! prompt, reply, local path or model credential in the evidence.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
fn schema(v: &Value, prefix: &str, out: &mut BTreeMap<String, BTreeSet<String>>) {
    let kind = match v {
        Value::Object(_) => "object",
        Value::Array(_) => "array",
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
    };
    out.entry(prefix.to_owned())
        .or_default()
        .insert(kind.into());
    match v {
        Value::Object(o) => {
            for (k, v) in o {
                schema(v, &format!("{prefix}.{k}"), out)
            }
        }
        Value::Array(a) => {
            for v in a {
                schema(v, &format!("{prefix}[]"), out)
            }
        }
        _ => (),
    }
}
pub(super) fn probe(app: &App, args: &[&str]) -> Result<(Value, Value)> {
    let out = app.command(&app.cli).args(args).arg("--json").output()?;
    let raw = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    let data: Value = serde_json::from_slice(raw)
        .map_err(|e| format!("{}: {e}: {}", args.join(" "), String::from_utf8_lossy(raw)))?;
    let mut fields = BTreeMap::new();
    schema(&data["data"], "data", &mut fields);
    let mut envelope = BTreeMap::new();
    for (key, value) in data.as_object().ok_or("Invalid CLI reply")? {
        if key != "data" {
            schema(value, key, &mut envelope);
        }
    }
    Ok((
        json!({"stream":if out.stdout.is_empty() {"stderr"}else{"stdout"},"envelope":envelope,"ok":data["ok"],"command":data["command"],"exitCode":out.status.code(),"errorCode":data["error"]["code"],"fields":fields}),
        data,
    ))
}
pub(super) fn run(app: &App, seed: &Value, output: &Path) -> Result<()> {
    let folder = string(seed, "connectedFolderId")?;
    let chat = string(seed, "conversationId")?;
    let checkpoint = string(seed, "checkpointId")?;
    let request = string(seed, "requestId")?;
    let turns = fs::read_to_string(app.root.join("state/turns/turns.jsonl"))?;
    let task = turns
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|r| r["conversationId"] == chat && r["status"] == "succeeded")
        .ok_or("Missing released task")?;
    let task = string(&task, "turnId")?;
    let file = "worker-created.txt";
    let missing = "space-0000000000000000";
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("version", vec!["version"]),
        ("context", vec!["context", "--connected-folder", folder]),
        ("tasks", vec!["tasks", "list", "--connected-folder", folder]),
        ("connected-folders", vec!["connected-folders", "list"]),
        (
            "role",
            vec![
                "connected-folders",
                "role",
                "show",
                "--connected-folder",
                folder,
            ],
        ),
        (
            "worker",
            vec![
                "connected-folders",
                "worker",
                "show",
                "--connected-folder",
                folder,
            ],
        ),
        ("chats", vec!["chats", "list", "--connected-folder", folder]),
        (
            "chat-status",
            vec![
                "chat",
                "status",
                "--connected-folder",
                folder,
                "--task",
                task,
            ],
        ),
        (
            "chat-result",
            vec![
                "chat",
                "result",
                "--connected-folder",
                folder,
                "--task",
                task,
            ],
        ),
        (
            "chat-messages",
            vec![
                "chat",
                "result",
                "--connected-folder",
                folder,
                "--conversation",
                chat,
                "--messages",
                "2",
            ],
        ),
        (
            "chat-wait",
            vec![
                "chat",
                "wait",
                "--connected-folder",
                folder,
                "--task",
                task,
                "--timeout",
                "3",
            ],
        ),
        ("requests", vec!["requests", "list"]),
        ("request", vec!["requests", "show", "--request", request]),
        (
            "search",
            vec![
                "search",
                "--query",
                "worker-created",
                "--scope",
                "files",
                "--connected-folder",
                folder,
            ],
        ),
        (
            "history",
            vec!["history", "list", "--connected-folder", folder],
        ),
        (
            "history-read",
            vec![
                "history",
                "read",
                "--connected-folder",
                folder,
                "--path",
                file,
                "--checkpoint",
                checkpoint,
            ],
        ),
        (
            "history-diff",
            vec![
                "history",
                "diff",
                "--connected-folder",
                folder,
                "--path",
                file,
                "--from-checkpoint",
                checkpoint,
            ],
        ),
        (
            "versions",
            vec![
                "history",
                "versions",
                "--connected-folder",
                folder,
                "--path",
                file,
            ],
        ),
        ("agent", vec!["agent", "list"]),
        ("overview", vec!["agent", "overview"]),
        ("automations", vec!["automations", "list"]),
        ("automation-receipts", vec!["automations", "receipts"]),
        ("recently-deleted", vec!["recently-deleted", "list"]),
        (
            "refuse-missing-folder",
            vec!["history", "list", "--connected-folder", missing],
        ),
        (
            "refuse-traversal",
            vec![
                "history",
                "read",
                "--connected-folder",
                folder,
                "--path",
                "../other",
                "--checkpoint",
                checkpoint,
            ],
        ),
    ];
    let mut results = BTreeMap::new();
    for (name, args) in cases {
        let (record, data) = probe(app, &args)?;
        if !name.starts_with("refuse-") {
            ensure(
                data["ok"] == true,
                &format!("{name} failed: {}", data["error"]),
            )?;
        } else {
            ensure(data["ok"] == false, "Expected refusal")?;
        }
        results.insert(name, record);
    }
    let data = json!({"scenario":"CLI-02 released-profile read and refusal contracts","variant":if app.release{"released"}else{"native"},"cliSha256":sha(&app.cli)?,"checks":results});
    serde_json::to_writer_pretty(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)?,
        &data,
    )?;
    Ok(())
}

/// Exercise flags whose validation, defaults or result routing have changed.
/// Both applications start from independent empty profiles and create their own
/// Connected Folder. The grader sees every discrepancy, including new ones.
pub(super) fn run_flags(app: &App, output: &Path) -> Result<()> {
    let folder = app.root.join("Linux test folder");
    let (registration, reply) = probe(
        app,
        &[
            "connected-folders",
            "register",
            "--path",
            folder.to_str().ok_or("Invalid fixture path")?,
        ],
    )?;
    let id = string(&reply["data"]["connectedFolder"], "id")?;
    let task = "07fac8c0-5394-4cae-a1ca-9306c6f1f714";
    let request_id = "934ad4e3-2542-4d8c-82f9-6b25d62c36ff";
    fs::write(app.root.join("blank.txt"), " \n")?;
    fs::write(app.root.join("summary.txt"), "Contract fixture summary.\n")?;
    fs::write(app.root.join("details.json"), "{")?;

    let cases: &[(&str, &[&str])] = &[
        ("version", &["--version"]),
        ("help-implicit", &[]),
        ("help-flag", &["files", "--help"]),
        ("help-unknown", &["help", "unknown"]),
        ("context", &["context", "--connected-folder", id]),
        (
            "context-whitespace",
            &["context", "--connected-folder", &format!(" {id} ")],
        ),
        ("agent-status-current", &["agent", "status"]),
        ("agent-result-current", &["agent", "result"]),
        ("agent-abort-current", &["agent", "abort"]),
        (
            "chat-wait-bad-timeout",
            &[
                "chat",
                "wait",
                "--connected-folder",
                id,
                "--task",
                task,
                "--timeout",
                "0",
            ],
        ),
        (
            "agent-wait-bad-timeout",
            &["agent", "wait", "--task", task, "--timeout", "2592001"],
        ),
        (
            "automation-wait-bad-timeout",
            &[
                "automations",
                "wait",
                "--automation",
                "fixture",
                "--run",
                "fixture-run",
                "--timeout",
                "1.5",
            ],
        ),
        (
            "report-empty-file",
            &[
                "chat",
                "report",
                "--connected-folder",
                id,
                "--task",
                task,
                "--summary-file",
                "blank.txt",
            ],
        ),
        (
            "report-missing-file",
            &[
                "chat",
                "report",
                "--connected-folder",
                id,
                "--task",
                task,
                "--summary-file",
                "missing.txt",
            ],
        ),
        (
            "report-malformed-data",
            &[
                "chat",
                "report",
                "--connected-folder",
                id,
                "--task",
                task,
                "--summary-file",
                "summary.txt",
                "--data",
                "@details.json",
            ],
        ),
        (
            "ask-missing-file",
            &[
                "agent",
                "ask",
                "--task",
                task,
                "--question-file",
                "missing.txt",
            ],
        ),
        (
            "answer-missing-file",
            &[
                "agent",
                "answer",
                "--question",
                "fixture-question",
                "--answer-file",
                "missing.txt",
            ],
        ),
        (
            "mkdir",
            &[
                "files",
                "mkdir",
                "--connected-folder",
                id,
                "--path",
                "Archive",
                "--request-id",
                request_id,
            ],
        ),
        (
            "mkdir-replay",
            &[
                "files",
                "mkdir",
                "--connected-folder",
                id,
                "--path",
                "Replay must not run",
                "--request-id",
                request_id,
            ],
        ),
        ("receipts-show", &["receipts", "show", "--id", request_id]),
        (
            "files-move-no-destination",
            &[
                "files",
                "move",
                "--connected-folder",
                id,
                "--path",
                "Archive",
            ],
        ),
    ];
    let mut checks = BTreeMap::from([("register", registration)]);
    for (name, args) in cases {
        checks.insert(name, probe(app, args)?.0);
    }
    ensure(
        folder.join("Archive").is_dir(),
        "The mkdir effect is missing.",
    )?;
    ensure(
        !folder.join("Replay must not run").exists(),
        "The replay ran a second effect.",
    )?;
    let report = json!({
        "scenario": "CLI flag, default and refusal contract",
        "variant": if app.release { "released" } else { "native" },
        "cliSha256": sha(&app.cli)?,
        "desktopSha256": sha(&app.desktop)?,
        "checks": checks
    });
    serde_json::to_writer_pretty(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)?,
        &report,
    )?;
    Ok(())
}
