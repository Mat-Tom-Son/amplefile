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
    ensure(
        out.stdout.is_empty() != out.stderr.is_empty(),
        &format!("{} must use exactly one output stream", args.join(" ")),
    )?;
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
fn probe_read_contract(app: &App, args: &[&str]) -> Result<(Value, Value)> {
    let mut result = probe(app, args)?;
    if app.release {
        for _ in 0..2 {
            let (record, response) = &result;
            let pickup_expired = record["exitCode"] == 124
                && response["error"]["code"] == "timeout"
                && response["error"]["message"]
                    .as_str()
                    .is_some_and(|message| {
                        message.contains("did not answer CLI request ")
                            && message.contains("within 10000 ms.")
                    });
            if !pickup_expired {
                break;
            }
            eprintln!(
                "Retrying released read after the CLI pickup window expired: {}",
                args.join(" ")
            );
            result = probe(app, args)?;
        }
    }
    Ok(result)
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
        let (record, data) = probe_read_contract(app, &args)?;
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

const FLAGS_MODEL: &str = "test/model";

pub(super) fn install_flags_fixture(root: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let fixture = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../crates/amplefile-cli/tests/fixtures/pi"
    ));
    for dir in [
        root.join("flags-bin"),
        root.join("state/engine/tools/pi/bin"),
    ] {
        fs::create_dir_all(&dir)?;
        let pi = dir.join("pi");
        fs::write(&pi, fixture)?;
        fs::set_permissions(pi, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn hold_worker(app: &App, id: &str) -> Result<String> {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let (_, reply) = probe(
            app,
            &[
                "connected-folders",
                "worker",
                "show",
                "--connected-folder",
                id,
            ],
        )?;
        if reply["data"]["availableModels"]
            .as_array()
            .is_some_and(|models| {
                models
                    .iter()
                    .any(|choice| choice["provider"] == "pi" && choice["id"] == FLAGS_MODEL)
            })
        {
            break;
        }
        ensure(
            Instant::now() < until,
            &format!("The fixture model did not appear: {reply}"),
        )?;
        sleep(Duration::from_millis(250));
    }
    let (_, selected) = probe(
        app,
        &[
            "connected-folders",
            "worker",
            "model",
            "--connected-folder",
            id,
            "--provider",
            "pi",
            "--model",
            FLAGS_MODEL,
        ],
    )?;
    ensure(
        selected["ok"] == true,
        &format!("Could not select the fixture model: {selected}"),
    )?;
    let (_, sent) = probe(
        app,
        &[
            "chat",
            "send",
            "--connected-folder",
            id,
            "--new",
            "--message",
            "Hold child.",
        ],
    )?;
    let task = string(&sent["data"], "taskId").map_err(|error| format!("{error}: {sent}"))?;
    let until = Instant::now() + Duration::from_secs(20);
    while !app.root.join("child.started").exists() {
        ensure(Instant::now() < until, "The fixture Worker never started.")?;
        sleep(Duration::from_millis(20));
    }
    Ok(task.to_owned())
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
    fs::write(app.root.join("empty-command"), "")?;
    fs::write(app.root.join("summary.txt"), "Contract fixture summary.\n")?;
    fs::write(app.root.join("details.json"), "{")?;
    let live_task = hold_worker(app, id)?;

    let cases: &[(&str, &[&str])] = &[
        ("version", &["--version"]),
        ("help-implicit", &[]),
        ("help-flag", &["files", "--help"]),
        ("help-unknown", &["help", "unknown"]),
        ("help-context", &["help", "context"]),
        ("help-skill", &["help", "skill"]),
        ("help-version", &["help", "version"]),
        ("help-tasks", &["help", "tasks", "list"]),
        (
            "help-connected-folders",
            &["help", "connected-folders", "worker", "instructions"],
        ),
        ("help-chats", &["help", "chats", "list"]),
        ("help-chat", &["chat", "send", "-h"]),
        ("help-agent", &["help", "agent"]),
        ("help-collaborate", &["help", "collaborate"]),
        ("help-collaboration-alias", &["help", "collaboration"]),
        ("help-history", &["help", "history", "read"]),
        ("help-search", &["help", "search"]),
        ("help-jobs", &["help", "jobs", "output"]),
        ("help-worktrees", &["help", "worktrees", "manage"]),
        ("help-automations", &["help", "automations"]),
        ("help-recently-deleted", &["help", "recently-deleted"]),
        ("help-requests", &["help", "requests", "show"]),
        ("help-receipts", &["help", "receipts", "show"]),
        ("help-request-id", &["help", "request-id"]),
        ("help-files-unknown", &["help", "files", "unknown"]),
        ("provider-set", &["provider", "set"]),
        ("removed-chat-list", &["chat", "list"]),
        ("removed-harness-probe", &["harness", "probe"]),
        ("unknown-command", &["nonsense", "argument"]),
        ("unknown-option", &["files", "mkdir", "--strange"]),
        ("unexpected-positional", &["files", "mkdir", "strange"]),
        ("missing-scope", &["files", "mkdir"]),
        (
            "missing-option-value",
            &["files", "mkdir", "--connected-folder", id, "--path"],
        ),
        (
            "duplicate-scope",
            &[
                "context",
                "--connected-folder",
                "First",
                "--connected-folder",
                "Second",
            ],
        ),
        ("missing-request", &["requests", "show"]),
        (
            "chat-result-task-messages",
            &[
                "chat",
                "result",
                "--connected-folder",
                id,
                "--task",
                task,
                "--messages",
                "2",
            ],
        ),
        (
            "agent-result-task-messages",
            &["agent", "result", "--task", task, "--messages", "2"],
        ),
        (
            "agent-result-task-and-chat",
            &[
                "agent",
                "result",
                "--task",
                task,
                "--conversation",
                "fixture",
            ],
        ),
        (
            "agent-send-new-and-chat",
            &[
                "agent",
                "send",
                "--new",
                "--conversation",
                "fixture",
                "--message",
                "Fixture",
            ],
        ),
        (
            "search-everywhere-plain",
            &["search", "--everywhere", "--query", "Fixture"],
        ),
        (
            "search-everywhere-cursor",
            &[
                "search",
                "--ranked",
                "--everywhere",
                "--query",
                "Fixture",
                "--cursor",
                "fixture",
            ],
        ),
        (
            "search-everywhere-path",
            &[
                "search",
                "--ranked",
                "--everywhere",
                "--query",
                "Fixture",
                "--path",
                "fixture",
            ],
        ),
        (
            "search-everywhere-scope",
            &[
                "search",
                "--ranked",
                "--everywhere",
                "--query",
                "Fixture",
                "--connected-folder",
                id,
            ],
        ),
        (
            "null-request-id",
            &[
                "files",
                "mkdir",
                "--connected-folder",
                id,
                "--path",
                "never-created",
                "--request-id",
                "00000000-0000-0000-0000-000000000000",
            ],
        ),
        (
            "foreign-request-id-variant",
            &[
                "files",
                "mkdir",
                "--connected-folder",
                id,
                "--path",
                "never-created",
                "--request-id",
                "06f1a0a8-54f7-427e-7c56-c31cbdf91234",
            ],
        ),
        (
            "history-list-limit-zero",
            &["history", "list", "--connected-folder", id, "--limit", "0"],
        ),
        (
            "history-list-limit-too-high",
            &[
                "history",
                "list",
                "--connected-folder",
                id,
                "--limit",
                "1001",
            ],
        ),
        (
            "history-versions-fractional-limit",
            &[
                "history",
                "versions",
                "--connected-folder",
                id,
                "--path",
                "notes.txt",
                "--limit",
                "2.5",
            ],
        ),
        (
            "history-read-length-too-short",
            &[
                "history",
                "read",
                "--connected-folder",
                id,
                "--path",
                "notes.txt",
                "--checkpoint",
                "fixture",
                "--length-bytes",
                "3",
            ],
        ),
        (
            "history-read-length-too-large",
            &[
                "history",
                "read",
                "--connected-folder",
                id,
                "--path",
                "notes.txt",
                "--checkpoint",
                "fixture",
                "--length-bytes",
                "131073",
            ],
        ),
        (
            "history-read-unsafe-offset",
            &[
                "history",
                "read",
                "--connected-folder",
                id,
                "--path",
                "notes.txt",
                "--checkpoint",
                "fixture",
                "--offset-bytes",
                "9007199254740992",
            ],
        ),
        (
            "search-exponent-limit",
            &[
                "search",
                "--connected-folder",
                id,
                "--query",
                "test",
                "--limit",
                "2e1",
            ],
        ),
        (
            "search-everywhere-over-limit",
            &[
                "search",
                "--ranked",
                "--everywhere",
                "--query",
                "test",
                "--limit",
                "1001",
            ],
        ),
        (
            "agent-result-limit-zero",
            &["agent", "result", "--messages", "0"],
        ),
        (
            "chat-result-limit-too-high",
            &[
                "chat",
                "result",
                "--connected-folder",
                id,
                "--conversation",
                "fixture",
                "--messages",
                "100001",
            ],
        ),
        (
            "job-output-offset-zero",
            &[
                "jobs",
                "output",
                "--connected-folder",
                id,
                "--job",
                "fixture",
                "--offset",
                "0",
            ],
        ),
        (
            "job-output-unsafe-limit",
            &[
                "jobs",
                "output",
                "--connected-folder",
                id,
                "--job",
                "fixture",
                "--limit",
                "9007199254740992",
            ],
        ),
        (
            "missing-folder-name",
            &["context", "--connected-folder", "Missing Folder"],
        ),
        (
            "missing-folder-path",
            &[
                "context",
                "--connected-folder",
                "/amplefile-contract-nonexistent",
            ],
        ),
        ("global-scope", &["--connected-folder", id, "context"]),
        (
            "invalid-search-scope",
            &[
                "search",
                "--connected-folder",
                id,
                "--query",
                "test",
                "--scope",
                "bogus",
            ],
        ),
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
            "jobs-start-empty-file",
            &[
                "jobs",
                "start",
                "--connected-folder",
                id,
                "--task",
                &live_task,
                "--command-file",
                "empty-command",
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
                &live_task,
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
        let (mut record, reply) = probe(app, args)?;
        if let Some(message) = reply["error"]["message"].as_str() {
            let mut normalized = message
                .replace("amplefile-native", "amplefile")
                .replace(
                    app.root.to_str().ok_or("Invalid fixture path")?,
                    "<fixture>",
                )
                .replace(id, "<folder-id>")
                .replace(&live_task, "<task-id>");
            if *name == "mkdir-replay" {
                let (_, recorded) = probe(app, &["receipts", "show", "--id", request_id])?;
                let time = string(&recorded["data"]["receipt"], "at")?;
                ensure(
                    normalized.contains(time),
                    "The replay refusal omitted the receipt time.",
                )?;
                normalized = normalized.replace(time, "<receipt-time>");
            }
            record["errorMessage"] = normalized.into();
        }
        if record["command"] == "help" {
            let help = string(&reply["data"], "text")?.replace("amplefile-native", "amplefile");
            record["helpTextSha256"] = format!("{:x}", Sha256::digest(help.as_bytes())).into();
            record["helpTopic"] = reply["data"]["topic"].clone();
            let human = app.command(&app.cli).args(*args).output()?;
            ensure(
                human.status.success() && human.stderr.is_empty(),
                "Human help must succeed on stdout.",
            )?;
            let terminal =
                String::from_utf8(human.stdout)?.replace("amplefile-native", "amplefile");
            ensure(
                terminal == format!("{}\n", help.trim_end()),
                &format!("{name} differs between the terminal and JSON help."),
            )?;
            // Keep the normalized text so the comparator can point to the first edit.
            record["helpText"] = help.into();
        }
        if matches!(
            *name,
            "provider-set" | "removed-chat-list" | "removed-harness-probe"
        ) {
            let human = app.command(&app.cli).args(*args).output()?;
            ensure(
                human.status.code() == Some(2) && human.stdout.is_empty(),
                "The unavailable setup command must exit 2 on stderr.",
            )?;
            let terminal =
                String::from_utf8(human.stderr)?.replace("amplefile-native", "amplefile");
            let expected = format!(
                "Unknown command: {}\nRun 'amplefile help' for usage.",
                args.join(" ")
            );
            ensure(
                record["errorMessage"] == expected
                    && terminal == format!("{expected}\n")
                    && reply.get("receiptId").is_none(),
                &format!("Unexpected refusal for {name}: {record}"),
            )?;
            record["humanText"] = terminal.into();
        }
        if matches!(*name, "report-empty-file" | "report-missing-file") {
            ensure(
                reply.get("receiptId").is_none(),
                "Bad summary files must fail before admission.",
            )?;
        }
        if *name == "report-malformed-data" {
            const INVALID_JSON: &str = "--data @details.json: the file is not valid JSON.";
            ensure(
                record["exitCode"] == 2 && record["errorMessage"] == INVALID_JSON,
                &format!("The report did not reach the data-file parser: {reply}"),
            )?;
            let receipt = string(&reply, "receiptId")?;
            let (_, recorded) = probe(app, &["receipts", "show", "--id", receipt])?;
            ensure(
                recorded["ok"] == true
                    && recorded["data"]["receipt"]["outcome"] == "error"
                    && recorded["data"]["receipt"]["errorCode"] == "usage",
                &format!("The malformed report did not leave a rejected usage receipt: {recorded}"),
            )?;
        }
        checks.insert(name, record);
    }
    for (name, mut args) in [
        (
            "human-mkdir",
            vec!["files", "mkdir", "--path", "Plain Output"],
        ),
        (
            "human-role",
            vec![
                "connected-folders",
                "role",
                "set",
                "--purpose",
                "Review drafts.",
            ],
        ),
        (
            "human-instructions",
            vec![
                "connected-folders",
                "worker",
                "instructions",
                "--instructions",
                "Check the facts.",
            ],
        ),
    ] {
        let receipt = match name {
            "human-mkdir" => "06f1a0a8-54f7-427e-b92d-8c56c31cbdf9",
            "human-role" => "536b4ec4-b0a9-4dac-94e6-6658e0395de1",
            _ => "0b4c5c3a-8d22-42ed-97ad-d5dcddf13489",
        };
        args.extend(["--connected-folder", id, "--request-id", receipt]);
        let result = app.command(&app.cli).args(args).output()?;
        let text = String::from_utf8(result.stdout)?;
        ensure(
            result.status.success()
                && result.stderr.is_empty()
                && text.ends_with(&format!("Receipt: {receipt}\n")),
            &format!("{name} did not return a readable receipt."),
        )?;
        let (_, recorded) = probe(app, &["receipts", "show", "--id", receipt])?;
        ensure(
            recorded["data"]["receipt"]["outcome"] == "ok",
            "The readable receipt was not recorded.",
        )?;
        checks.insert(
            name,
            json!({
                "ok": true,
                "exitCode": result.status.code(),
                "stream": "stdout",
                "fields": {},
                "envelope": {},
                "humanText": text.replace(id, "<folder-id>"),
            }),
        );
    }
    fs::write(app.root.join("child.release"), "")?;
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
