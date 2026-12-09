//! Public writes and their effects on two otherwise ordinary scratch folders.
use super::*;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
struct Journey<'a> {
    app: &'a App,
    checks: BTreeMap<String, Value>,
}
impl Journey<'_> {
    fn call(&mut self, name: &str, args: &[&str], success: bool) -> Result<Value> {
        let (check, reply) = contracts::probe(self.app, args)?;
        ensure(
            reply["ok"] == success,
            &format!("Unexpected {name}: {reply}"),
        )?;
        self.checks.insert(name.into(), check);
        Ok(reply)
    }
    fn act(&mut self, name: &str, args: &[&str]) -> Result<Value> {
        self.call(name, args, true)
    }
}
pub(super) fn run(app: &App, output: &Path) -> Result<()> {
    let mut j = Journey {
        app,
        checks: BTreeMap::new(),
    };
    let temp = tempfile::Builder::new()
        .prefix("mutation-journey-")
        .tempdir_in(&app.root)?;
    let source = temp.path().join("Materials");
    let target = temp.path().join("Delivery");
    fs::create_dir(&source)?;
    fs::create_dir(&target)?;
    fs::create_dir(target.join("Inbox"))?;
    let data = b"Exact public command compatibility fixture.\n";
    let input = temp.path().join("sample.txt");
    fs::write(&input, data)?;
    fs::set_permissions(&input, fs::Permissions::from_mode(0o644))?;
    let a = j.act(
        "register",
        &[
            "connected-folders",
            "register",
            "--path",
            source.to_str().unwrap(),
        ],
    )?;
    let b = j.act(
        "register-second",
        &[
            "connected-folders",
            "register",
            "--path",
            target.to_str().unwrap(),
        ],
    )?;
    let owner = string(&a["data"]["connectedFolder"], "id")?;
    let other = string(&b["data"]["connectedFolder"], "id")?;
    j.act(
        "role-set",
        &[
            "connected-folders",
            "role",
            "set",
            "--connected-folder",
            owner,
            "--purpose",
            "Review materials",
        ],
    )?;
    j.act(
        "instructions-set",
        &[
            "connected-folders",
            "worker",
            "instructions",
            "--connected-folder",
            owner,
            "--instructions",
            "Keep filenames descriptive.",
        ],
    )?;
    j.act(
        "mkdir",
        &[
            "files",
            "mkdir",
            "--connected-folder",
            owner,
            "--path",
            "Filed",
        ],
    )?;
    let create = j.act(
        "create",
        &[
            "files",
            "create",
            "--connected-folder",
            owner,
            "--path",
            "draft.txt",
        ],
    )?;
    let receipt = string(&create, "receiptId")?;
    j.call(
        "refuse-replay",
        &[
            "files",
            "create",
            "--connected-folder",
            owner,
            "--path",
            "second.txt",
            "--request-id",
            receipt,
        ],
        false,
    )?;
    ensure(
        !source.join("second.txt").exists(),
        "Replayed act created a file",
    )?;
    j.act("receipt", &["receipts", "show", "--id", receipt])?;
    j.act(
        "add",
        &[
            "files",
            "add",
            "--connected-folder",
            owner,
            "--from",
            input.to_str().unwrap(),
        ],
    )?;
    ensure(
        fs::read(source.join("sample.txt"))? == data,
        "Import changed bytes",
    )?;
    j.act(
        "rename",
        &[
            "files",
            "rename",
            "--connected-folder",
            owner,
            "--path",
            "draft.txt",
            "--name",
            "renamed.txt",
        ],
    )?;
    j.act(
        "move",
        &[
            "files",
            "move",
            "--connected-folder",
            owner,
            "--path",
            "renamed.txt",
            "--to",
            "Filed",
        ],
    )?;
    ensure(
        source.join("Filed/renamed.txt").is_file() && !source.join("renamed.txt").exists(),
        "Move changed the wrong entry",
    )?;
    j.act(
        "history-save",
        &[
            "history",
            "save",
            "--connected-folder",
            owner,
            "--label",
            "Before delivery",
        ],
    )?;
    let declaration = temp.path().join("delivery.json");
    let unique = temp
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_ascii_lowercase();
    let automation_id = format!("automation-{unique}");
    let id = automation_id.as_str();
    fs::write(
        &declaration,
        serde_json::to_vec(&json!({
            "kind":"amplefile.automation","version":4,"id":id,"createdAt":"2026-12-07T00:00:00.000Z","createdBy":"human","title":"Deliver Materials","trigger":{"kind":"manual"},
            "steps":[{"id":"copy","kind":"files","fromConnectedFolder":owner,"from":{"kind":"paths","paths":["sample.txt"]},"toConnectedFolder":other,"to":"Inbox"}]
        }))?,
    )?;
    let def = declaration.to_str().unwrap();
    j.act(
        "automation-enable",
        &["automations", "enable", "--proposal", def],
    )?;
    let second = j.act(
        "automation-enable-again",
        &["automations", "enable", "--proposal", def],
    )?;
    ensure(
        second["data"]["alreadyEnabled"] == true,
        "Identical Automation lost its original grant",
    )?;
    j.act(
        "automation-show",
        &["automations", "show", "--automation", id],
    )?;
    j.act("automation-list", &["automations", "list"])?;
    let started = j.act(
        "automation-run",
        &["automations", "run", "--automation", id],
    )?;
    let run = string(&started["data"]["run"], "runId")?;
    let done = j.act(
        "automation-wait",
        &[
            "automations",
            "wait",
            "--automation",
            id,
            "--run",
            run,
            "--timeout",
            "30",
        ],
    )?;
    ensure(
        done["data"]["run"]["outcome"] == "success"
            && fs::read(target.join("Inbox/sample.txt"))? == data,
        "Automation or delivered bytes differ",
    )?;
    j.act(
        "automation-status",
        &["automations", "status", "--automation", id, "--run", run],
    )?;
    let receipts = j.act(
        "automation-receipts",
        &["automations", "receipts", "--automation", id],
    )?;
    let hop = receipts["data"]["receipts"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|r| r["hopKind"] == "files" && r["outcome"] == "succeeded")
        })
        .ok_or("Missing files hop")?;
    let timeline = receipts["data"]["receipts"].as_array().unwrap();
    let timestamps = timeline
        .iter()
        .map(|row| string(row, "at"))
        .collect::<Result<Vec<_>>>()?;
    ensure(
        timestamps.windows(2).all(|rows| {
            if app.release {
                rows[0] <= rows[1]
            } else {
                rows[0] >= rows[1]
            }
        }),
        "Automation receipts must follow the order for the tested build",
    )?;
    ensure(
        hop["fileCount"] == 1
            && hop["totalBytes"] == data.len()
            && hop["sourcePaths"] == json!(["sample.txt"])
            && hop["copiedPaths"] == json!(["Inbox/sample.txt"]),
        "Copied-file receipt does not describe the delivered bytes",
    )?;
    j.call(
        "automation-stop-idle",
        &["automations", "stop", "--automation", id],
        false,
    )?;
    j.act(
        "automation-disable",
        &["automations", "disable", "--automation", id],
    )?;
    j.act(
        "automation-delete",
        &["automations", "delete", "--automation", id],
    )?;
    // Exercise the shared History-covered deletion path. The preview's
    // metadata-sensitive recovery has its own Recently Deleted journey.
    fs::set_permissions(source.join("sample.txt"), fs::Permissions::from_mode(0o644))?;
    let deleted = j.act(
        "delete",
        &[
            "files",
            "delete",
            "--connected-folder",
            owner,
            "--path",
            "sample.txt",
        ],
    )?;
    ensure(
        deleted["data"]["recovery"] == json!({"kind": "history"}),
        "Deleting the ordinary file should use only a History restore point",
    )?;
    ensure(
        !source.join("sample.txt").exists(),
        "Delete left the file in place",
    )?;
    j.act(
        "unregister",
        &[
            "connected-folders",
            "unregister",
            "--connected-folder",
            owner,
        ],
    )?;
    j.act(
        "unregister-second",
        &[
            "connected-folders",
            "unregister",
            "--connected-folder",
            other,
        ],
    )?;
    ensure(
        target.join("Inbox/sample.txt").is_file(),
        "Disconnect removed linked content",
    )?;
    let report = json!({"scenario":"CLI-02 released and native file and Automation effects","variant":if app.release{"released"}else{"native"},"cliSha256":sha(&app.cli)?,"checks":j.checks});
    serde_json::to_writer_pretty(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)?,
        &report,
    )?;
    Ok(())
}

pub(super) fn chats(app: &App, output: &Path) -> Result<()> {
    let mut j = Journey {
        app,
        checks: BTreeMap::new(),
    };
    let temp = tempfile::Builder::new()
        .prefix("chat-lifecycle-")
        .tempdir_in(&app.root)?;
    let folder = temp.path().to_str().ok_or("Invalid scratch folder")?;
    let registered = j.act(
        "register",
        &["connected-folders", "register", "--path", folder],
    )?;
    let id = string(&registered["data"]["connectedFolder"], "id")?;
    let started = j.act("chat-create", &["chat", "create", "--connected-folder", id])?;
    let chat = string(&started["data"]["conversation"], "id")?;
    let args = |verb: &'static str| {
        vec![
            "chat",
            verb,
            "--connected-folder",
            id,
            "--conversation",
            chat,
        ]
    };
    let mut rename = args("rename");
    rename.extend(["--title", "Travel receipts"]);
    let renamed = j.act("chat-rename", &rename)?;
    ensure(
        renamed["data"]["conversation"]["title"] == "Travel receipts",
        "Chat did not retain its title",
    )?;
    j.act("chat-status", &args("status"))?;
    j.act("chat-result", &args("result"))?;
    j.act("abort-idle", &args("abort"))?;
    let mut snooze = args("snooze");
    snooze.extend(["--until", "2099-09-01T12:00:00Z"]);
    let snooze_reply = j.call("removed-snooze", &snooze, app.release)?;
    if app.release {
        ensure(
            snooze_reply["data"]["conversation"]["snoozedUntil"]
                .as_str()
                .is_some_and(|v| v.starts_with("2099-09-01")),
            "The released CLI must still snooze",
        )?;
        // Return the released fixture to the same active state as the preview.
        contracts::probe(app, &args("resume")).and_then(|(_, reply)| {
            ensure(
                reply["ok"] == true,
                "The released CLI must resume a snoozed Chat",
            )
        })?;
    } else {
        let expected = "Unknown command: chat snooze\nRun 'amplefile-native help' for usage.";
        ensure(
            snooze_reply["error"]["message"] == expected && snooze_reply.get("receiptId").is_none(),
            "Removed snooze must fail before admission with the unknown-command message",
        )?;
        if let Some(check) = j.checks.get_mut("removed-snooze") {
            check["errorMessage"] = expected.replace("amplefile-native", "amplefile").into();
        }
    }
    j.call("resume-active", &args("resume"), false)?;
    j.act("chat-archive", &args("archive"))?;
    j.call("archive-archived", &args("archive"), false)?;
    j.act("resume-archived", &args("resume"))?;
    let mut copy = args("copy");
    copy.extend(["--title", "Travel copy"]);
    let duplicate = j.act("chat-copy", &copy)?;
    ensure(
        duplicate["data"]["conversation"]["id"]
            .as_str()
            .is_some_and(|c| c != chat),
        "Copy must have its own Chat identity",
    )?;
    let listed = j.act("chats-list", &["chats", "list", "--connected-folder", id])?;
    ensure(
        listed["data"]["conversations"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "A system-only draft unexpectedly appeared among active Chats",
    )?;
    let copies = fs::read_dir(temp.path().join(".amplefile/conversations"))?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|s| s == "jsonl"))
        .count();
    ensure(copies == 2, "Expected two independent portable transcripts")?;
    j.act(
        "unregister",
        &["connected-folders", "unregister", "--connected-folder", id],
    )?;
    let report = json!({"scenario":"CLI-02 Chat lifecycle and independent copy","variant":if app.release{"released"}else{"native"},"cliSha256":sha(&app.cli)?,"checks":j.checks});
    serde_json::to_writer_pretty(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)?,
        &report,
    )?;
    Ok(())
}
