use amplefile_host::HostClient;
use serde_json::Value;
use std::{
    env, fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

struct Profile {
    scratch: PathBuf,
    state: PathBuf,
    process: Option<Child>,
}

impl Profile {
    fn new() -> io::Result<Self> {
        let scratch = env::temp_dir().join(format!("amplefile-cli-test-{}", Uuid::new_v4()));
        fs::DirBuilder::new().mode(0o700).create(&scratch)?;
        let profile = Self {
            state: scratch.join("state"),
            scratch,
            process: None,
        };
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(profile.state.join("cli/receipts"))?;
        fs::create_dir(profile.scratch.join("home"))?;
        fs::create_dir(profile.scratch.join("bin"))?;
        Ok(profile)
    }

    fn command(&self, binary: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(binary);
        command
            .current_dir(&self.scratch)
            .env("HOME", self.scratch.join("home"))
            .env(
                "PATH",
                env::join_paths([self.scratch.join("bin"), "/usr/bin".into()]).unwrap(),
            )
            .env("AMPLEFILE_TEST_PI_GATES", &self.scratch)
            .env("XDG_RUNTIME_DIR", &self.scratch)
            .env("XDG_CONFIG_HOME", self.scratch.join("home/config"))
            .env("XDG_DATA_HOME", self.scratch.join("home/data"))
            .env("AMPLEFILE_CLI_STATE_DIR", &self.state)
            .env_remove("DBUS_SESSION_BUS_ADDRESS");
        command
    }

    fn start(&mut self) -> io::Result<HostClient> {
        self.process = Some(
            self.command(env::current_exe()?)
                .args(["--exact", "run_test_host", "--ignored", "--nocapture"])
                .stdin(Stdio::null())
                .spawn()?,
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(host) = HostClient::connect(&self.state) {
                return Ok(host);
            }
            if self.process.as_mut().unwrap().try_wait()?.is_some() || Instant::now() >= deadline {
                return Err(io::Error::other("The test host did not start."));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn stop(&mut self) -> io::Result<()> {
        if let Some(mut process) = self.process.take() {
            let graceful = HostClient::connect(&self.state)
                .and_then(|host| host.shutdown())
                .is_ok();
            if !graceful {
                process.kill()?;
            }
            process.wait()?;
        }
        Ok(())
    }

    fn pi(&self) -> io::Result<()> {
        let path = self.scratch.join("bin/pi");
        fs::write(&path, include_str!("fixtures/pi"))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
    }

    fn wait_for_gate(&self, gate: &str) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !self.scratch.join(gate).exists() {
            if Instant::now() >= deadline {
                return Err(io::Error::other(format!("Pi never signalled {gate}.")));
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn receipt(&self, id: &str) -> io::Result<Value> {
        self.success(&["receipts", "show", "--id", id])
    }

    fn cli(&self, args: &[&str]) -> io::Result<Output> {
        self.command(env!("CARGO_BIN_EXE_amplefile"))
            .args(args)
            .arg("--json")
            .output()
    }

    fn success(&self, args: &[&str]) -> io::Result<Value> {
        let result = self.cli(args)?;
        assert!(
            result.status.success(),
            "CLI {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(serde_json::from_slice::<Value>(&result.stdout)?["data"].clone())
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = self.stop();
        let _ = fs::remove_dir_all(&self.scratch);
    }
}

fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key]
        .as_str()
        .unwrap_or_else(|| panic!("Missing {key}: {value}"))
}

fn cli_error(output: Output, exit: i32, code: &str) -> Value {
    assert_eq!(
        output.status.code(),
        Some(exit),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let body: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(body["error"]["code"], code);
    body
}

#[test]
#[ignore = "Started by integration tests in an isolated subprocess"]
fn run_test_host() -> amplefile_host::HostResult<()> {
    amplefile_host::serve(&PathBuf::from(
        env::var_os("AMPLEFILE_CLI_STATE_DIR").unwrap(),
    ))
}

#[test]
fn cli_opens_and_reads_release_receipts() -> io::Result<()> {
    let mut profile = Profile::new()?;
    fs::write(
        profile.state.join("cli/receipts/act.jsonl"),
        include_str!("fixtures/release-act.jsonl"),
    )?;
    let _host = profile.start()?;
    for (id, state, command) in [
        (
            "settings:7c99a5b4-941c-4d39-aa8c-fd811f02cbea",
            "ok",
            "files.delete",
        ),
        (
            "work-ui:28df5437-22de-4146-acfa-cc76af519b44",
            "error",
            "chat.answer",
        ),
        ("81a99761-c423-4d88-a6dc-d8c6bc96bcfb", "ok", "chat.report"),
    ] {
        let data = profile.success(&["receipts", "show", "--id", id])?;
        assert_eq!(data["state"], state);
        assert_eq!(data["requestId"], id);
        assert_eq!(data["receipt"]["requestId"], id);
        assert_eq!(data["receipt"]["command"], command);
        if command == "files.delete" {
            assert_eq!(data["receipt"]["surface"], "main-window");
            assert_eq!(data["receipt"]["detail"], "Deleted one file.");
            assert_eq!(
                data["summary"],
                "files delete ran and succeeded at 2026-01-10T12:00:00.100Z."
            );
        }
    }
    Ok(())
}

const STALE_PARENT: &str =
    "The AmpleFile Agent request named by --parent-task is no longer active.";

#[test]
fn released_parent_flags_reach_host_admission() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.start()?;
    let task = "11111111-2222-4333-8444-555555555555";
    let cases: &[&[&str]] = &[
        &["connected-folders", "create", "--name", "Example"],
        &["connected-folders", "register", "--path", "/Example"],
        &[
            "connected-folders",
            "rename",
            "--connected-folder",
            "Example",
            "--name",
            "Renamed",
        ],
        &[
            "connected-folders",
            "unregister",
            "--connected-folder",
            "Example",
        ],
        &[
            "connected-folders",
            "delete",
            "--connected-folder",
            "Example",
        ],
        &[
            "connected-folders",
            "appearance",
            "apply",
            "--connected-folder",
            "Example",
            "--proposal",
            "proposal.json",
        ],
        &[
            "connected-folders",
            "appearance",
            "reset",
            "--connected-folder",
            "Example",
        ],
        &[
            "connected-folders",
            "appearance",
            "undo",
            "--connected-folder",
            "Example",
        ],
        &[
            "connected-folders",
            "role",
            "set",
            "--connected-folder",
            "Example",
            "--purpose",
            "Notes",
        ],
        &[
            "connected-folders",
            "role",
            "clear",
            "--connected-folder",
            "Example",
        ],
        &[
            "connected-folders",
            "worker",
            "model",
            "--connected-folder",
            "Example",
            "--provider",
            "pi",
            "--model",
            "test/model",
        ],
        &[
            "connected-folders",
            "worker",
            "instructions",
            "--connected-folder",
            "Example",
            "--instructions",
            "Use Markdown",
        ],
        &[
            "chat",
            "send",
            "--connected-folder",
            "Example",
            "--new",
            "--message",
            "hello",
        ],
        &[
            "chat",
            "status",
            "--connected-folder",
            "Example",
            "--task",
            task,
        ],
        &[
            "chat",
            "result",
            "--connected-folder",
            "Example",
            "--task",
            task,
        ],
        &[
            "chat",
            "wait",
            "--connected-folder",
            "Example",
            "--task",
            task,
        ],
        &[
            "chat",
            "report",
            "--connected-folder",
            "Example",
            "--task",
            task,
            "--summary",
            "Done",
        ],
        &[
            "chat",
            "ask",
            "--connected-folder",
            "Example",
            "--task",
            task,
            "--question",
            "Ready?",
        ],
        &[
            "chat",
            "answer",
            "--connected-folder",
            "Example",
            "--question",
            "question",
            "--answer",
            "Yes",
        ],
        &[
            "chat",
            "handoff",
            "--connected-folder",
            "Example",
            "--task",
            task,
            "--to-connected-folder",
            "Other",
            "--message",
            "Continue",
        ],
        &[
            "chat",
            "steer",
            "--connected-folder",
            "Example",
            "--target-task",
            task,
            "--message",
            "Continue",
        ],
        &[
            "chat",
            "rename",
            "--connected-folder",
            "Example",
            "--conversation",
            "chat",
            "--title",
            "Title",
        ],
        &[
            "chat",
            "archive",
            "--connected-folder",
            "Example",
            "--conversation",
            "chat",
        ],
        &[
            "chat",
            "resume",
            "--connected-folder",
            "Example",
            "--conversation",
            "chat",
        ],
        &[
            "chat",
            "compact",
            "--connected-folder",
            "Example",
            "--conversation",
            "chat",
        ],
        &[
            "chat",
            "copy",
            "--connected-folder",
            "Example",
            "--conversation",
            "chat",
        ],
        &["agent", "status", "--task", task],
        &["agent", "result", "--task", task],
        &["agent", "wait", "--task", task],
        &["agent", "ask", "--task", task, "--question", "Ready?"],
        &[
            "agent",
            "answer",
            "--question",
            "question",
            "--answer",
            "Yes",
        ],
        &[
            "files",
            "add",
            "--connected-folder",
            "Example",
            "--from",
            "notes.txt",
        ],
        &[
            "files",
            "move",
            "--connected-folder",
            "Example",
            "--path",
            "notes.txt",
            "--to",
            "new",
        ],
        &[
            "files",
            "rename",
            "--connected-folder",
            "Example",
            "--path",
            "notes.txt",
            "--name",
            "new.txt",
        ],
        &[
            "files",
            "delete",
            "--connected-folder",
            "Example",
            "--path",
            "notes.txt",
        ],
        &[
            "files",
            "mkdir",
            "--connected-folder",
            "Example",
            "--path",
            "new",
        ],
        &[
            "files",
            "create",
            "--connected-folder",
            "Example",
            "--path",
            "notes.txt",
        ],
        &["history", "save", "--connected-folder", "Example"],
        &[
            "history",
            "restore",
            "--connected-folder",
            "Example",
            "--checkpoint",
            "first",
        ],
        &[
            "history",
            "restore-file",
            "--connected-folder",
            "Example",
            "--path",
            "notes.txt",
            "--version",
            "one",
        ],
        &["automations", "enable", "--proposal", "proposal.json"],
        &["automations", "run", "--automation", "example"],
        &["automations", "stop", "--automation", "example"],
        &["automations", "disable", "--automation", "example"],
        &["automations", "delete", "--automation", "example"],
        &["recently-deleted", "restore", "--entry", "entry"],
        &[
            "jobs",
            "start",
            "--connected-folder",
            "Example",
            "--task",
            task,
            "--command",
            "true",
        ],
        &[
            "jobs",
            "stop",
            "--connected-folder",
            "Example",
            "--job",
            "job",
        ],
    ];
    for args in cases {
        let mut argv = args.to_vec();
        argv.extend(["--parent-task", "task-unknown"]);
        let error = cli_error(profile.cli(&argv)?, 5, "conflict");
        assert_eq!(error["error"]["message"], STALE_PARENT, "{argv:?}");
        let receipt = profile.receipt(field(&error, "receiptId"))?;
        assert_eq!(receipt["state"], "rejected", "{argv:?}");
        assert_eq!(
            receipt["receipt"]["parentTaskId"], "task-unknown",
            "{argv:?}"
        );
    }
    for args in [
        vec!["connected-folders", "role", "show"],
        vec!["connected-folders", "worker", "show"],
        vec!["chats", "list"],
        vec!["history", "list"],
        vec!["history", "versions", "--path", "notes.txt"],
        vec![
            "history",
            "read",
            "--path",
            "notes.txt",
            "--checkpoint",
            "first",
        ],
        vec![
            "history",
            "diff",
            "--path",
            "notes.txt",
            "--from-checkpoint",
            "first",
        ],
        vec!["search", "--query", "text"],
    ] {
        let mut argv = args;
        argv.extend(["--connected-folder", "Example", "--parent-task", task]);
        cli_error(profile.cli(&argv)?, 2, "usage");
    }
    Ok(())
}

#[test]
fn parent_wait_on_original_task_acknowledges_the_returned_handoff_turn() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    let host = profile.start()?;
    host.choose_model(
        None,
        None,
        Some(amplefile_engine::ModelChoice {
            id: amplefile_engine::Harness::Pi,
            model: "test/model".into(),
            thinking: None,
        }),
    )?;
    for name in ["North", "South"] {
        profile.success(&["connected-folders", "create", "--name", name])?;
    }
    let parent = profile.success(&["agent", "send", "--new", "--message", "Hold parent."])?;
    let reader = field(&parent, "taskId");
    profile.wait_for_gate("parent.started")?;
    let child = attributed(
        &profile,
        reader,
        &[
            "chat",
            "send",
            "--connected-folder",
            "North",
            "--new",
            "--message",
            "Hold child.",
        ],
    )?;
    let original = field(&child, "taskId");
    profile.wait_for_gate("child.started")?;
    let handoff = profile.success(&[
        "chat",
        "handoff",
        "--connected-folder",
        "North",
        "--task",
        original,
        "--to-connected-folder",
        "South",
        "--message",
        "Check the delivery.",
    ])?;
    profile.success(&[
        "chat",
        "wait",
        "--connected-folder",
        "South",
        "--task",
        field(&handoff, "taskId"),
        "--timeout",
        "10",
    ])?;
    fs::write(profile.scratch.join("child.release"), "")?;
    // South settled while North was still busy. Let North finish its
    // follow-up before reading through the id returned by chat send.
    let deadline = Instant::now() + Duration::from_secs(10);
    let latest = loop {
        let tree = profile.success(&["requests", "show", "--request", reader])?;
        let north = &tree["request"]["childRequests"][0];
        if north["state"] == "done" && north["turns"].as_array().unwrap().len() == 2 {
            break field(north, "taskId").to_owned();
        }
        assert!(
            Instant::now() < deadline,
            "North did not finish its follow-up: {north}"
        );
        thread::sleep(Duration::from_millis(20));
    };
    assert_ne!(original, latest);
    let delivered = || -> io::Result<Value> {
        let journal = fs::read_to_string(profile.state.join("requests/requests.jsonl"))?;
        let record = journal
            .lines()
            .rev()
            .map(|s| serde_json::from_str::<Value>(s).unwrap())
            .find(|r| r["turns"][0]["taskId"] == reader)
            .unwrap();
        Ok(record["deliveredChildTaskIds"].clone())
    };
    let mut args = vec![
        "chat",
        "wait",
        "--connected-folder",
        "North",
        "--task",
        original,
        "--timeout",
        "10",
    ];
    // A separate reader cannot acknowledge on behalf of the Agent.
    assert_eq!(profile.success(&args)?["task"]["taskId"], latest);
    assert_eq!(delivered()?, serde_json::json!([]));
    args.extend(["--parent-task", reader]);
    for _ in 0..2 {
        assert_eq!(profile.success(&args)?["task"]["taskId"], latest);
        assert_eq!(delivered()?, serde_json::json!([latest]));
    }
    fs::write(profile.scratch.join("parent.release"), "")?;
    profile.success(&["agent", "wait", "--task", reader, "--timeout", "10"])?;
    let tree = profile.success(&["requests", "show", "--request", reader])?;
    assert_eq!(tree["request"]["turns"].as_array().unwrap().len(), 1);
    Ok(())
}

#[test]
fn active_parent_owns_acts_and_child_across_host_restart() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    profile.start()?;
    let attachment = profile.scratch.join("notes.txt");
    fs::write(&attachment, "attachment contents")?;
    let parent = profile.success(&[
        "agent",
        "send",
        "--new",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "Hold parent.",
        "--attach",
        attachment.to_str().unwrap(),
    ])?;
    let task = field(&parent, "taskId");
    profile.wait_for_gate("parent.started")?;
    let create_receipt = Uuid::new_v4().to_string();
    let create = [
        "connected-folders",
        "create",
        "--name",
        "New Folder",
        "--parent-task",
        task,
        "--request-id",
        &create_receipt,
    ];
    let created = profile.success(&create)?;
    assert_eq!(
        profile.receipt(&create_receipt)?["receipt"]["parentTaskId"],
        task
    );
    let created_id = field(&created["connectedFolder"], "id");

    fs::create_dir(profile.scratch.join("Existing"))?;
    let registered = profile.success(&[
        "connected-folders",
        "register",
        "--path",
        profile.scratch.join("Existing").to_str().unwrap(),
        "--parent-task",
        task,
    ])?;
    let registered_id = field(&registered["connectedFolder"], "id");
    let copied = profile.success(&[
        "files",
        "add",
        "--connected-folder",
        registered_id,
        "--from",
        attachment.to_str().unwrap(),
        "--parent-task",
        task,
    ])?;
    assert_eq!(copied["copied"], serde_json::json!(["notes.txt"]));
    assert_eq!(
        fs::read_to_string(profile.scratch.join("Existing/notes.txt"))?,
        "attachment contents"
    );
    let child_receipt = Uuid::new_v4().to_string();
    let mut send = vec![
        "chat",
        "send",
        "--connected-folder",
        registered_id,
        "--new",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "Hold child.",
        "--parent-task",
        task,
        "--request-id",
        &child_receipt,
    ];
    let child = profile.success(&send)?;
    let child_task = field(&child, "taskId");
    profile.wait_for_gate("child.started")?;
    let status = profile.success(&["agent", "status", "--task", task, "--parent-task", task])?;
    let actions = status["actions"].as_array().unwrap();
    assert!(actions.iter().any(
        |a| a["command"] == "connected-folders.create" && a["connectedFolderId"] == created_id
    ));
    assert!(
        actions
            .iter()
            .any(|a| a["command"] == "connected-folders.register"
                && a["connectedFolderId"] == registered_id)
    );
    let placement = &status["dispositions"][0];
    assert_eq!(placement["status"], "placed");
    assert_eq!(placement["copied"], copied["copied"]);
    assert_eq!(placement["checkpointId"], copied["checkpointId"]);
    assert!(actions.iter().any(|a| a["command"] == "files.add" && a["sources"][0] == attachment.to_str().unwrap()));
    assert!(
        actions
            .iter()
            .any(|a| a["command"] == "chat.send" && a["taskId"] == child_task)
    );

    let timeout = cli_error(
        profile.cli(&[
            "chat",
            "wait",
            "--connected-folder",
            registered_id,
            "--task",
            child_task,
            "--parent-task",
            task,
            "--timeout",
            "1",
        ])?,
        7,
        "timeout",
    );
    assert!(field(&timeout["error"], "message").starts_with("chat wait timed out after 1s."));
    let repeated = cli_error(profile.cli(&send)?, 5, "conflict");
    assert!(
        field(&repeated["error"], "message")
            .starts_with("This act request id was already executed (chat send, ok at ")
    );
    assert_eq!(
        profile.receipt(&child_receipt)?["receipt"]["parentTaskId"],
        task
    );
    fs::write(profile.scratch.join("child.release"), "")?;
    profile.success(&[
        "chat",
        "wait",
        "--connected-folder",
        registered_id,
        "--task",
        child_task,
        "--parent-task",
        task,
        "--timeout",
        "10",
    ])?;
    fs::write(profile.scratch.join("parent.release"), "")?;
    profile.success(&["agent", "wait", "--task", task, "--timeout", "10"])?;

    profile.stop()?;
    profile.start()?;
    let request = profile.success(&["requests", "show", "--request", task])?;
    assert_eq!(request["request"]["state"], "done");
    assert_eq!(
        request["request"]["childRequests"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let persisted_child = &request["request"]["childRequests"][0];
    assert_eq!(persisted_child["taskId"], child_task);
    assert_eq!(persisted_child["parentTaskId"], task);
    assert_eq!(persisted_child["state"], "done");
    assert!(request["request"].get("actions").is_none());
    assert!(persisted_child.get("actions").is_none());
    let restarted_status = profile.success(&["agent", "status", "--task", task])?;
    assert_eq!(restarted_status["actions"], status["actions"]);

    let replay_after_restart = cli_error(profile.cli(&send)?, 5, "conflict");
    assert_eq!(replay_after_restart, repeated);
    let new_id = Uuid::new_v4().to_string();
    *send.last_mut().unwrap() = &new_id;
    let stale = cli_error(profile.cli(&send)?, 5, "conflict");
    assert_eq!(stale["error"]["message"], STALE_PARENT);
    assert_eq!(profile.receipt(&new_id)?["receipt"]["parentTaskId"], task);
    Ok(())
}

fn attributed(profile: &Profile, task: &str, args: &[&str]) -> io::Result<Value> {
    let id = Uuid::new_v4().to_string();
    let mut args = args.to_vec();
    args.extend(["--parent-task", task, "--request-id", &id]);
    let data = profile.success(&args)?;
    let receipt = profile.receipt(&id)?;
    assert_eq!(receipt["state"], "ok", "{args:?}");
    assert_eq!(receipt["receipt"]["parentTaskId"], task, "{args:?}");
    Ok(data)
}

#[test]
fn automation_receipts_keep_the_latest_rows_in_each_output_order() -> io::Result<()> {
    use std::io::Write;

    let mut profile = Profile::new()?;
    let journal = profile.state.join("automations");
    fs::create_dir_all(&journal)?;
    for (name, entries) in [("receipts.1.jsonl", 0..300), ("receipts.jsonl", 300..503)] {
        let mut file = fs::File::create(journal.join(name))?;
        for entry in entries {
            writeln!(
                file,
                "{}",
                serde_json::json!({
                    "v": 1, "at": "2026-01-01T00:00:00.000Z", "scope": "automation",
                    "outcome": "enabled", "automationId": "index-order",
                    "detail": format!("fixture-{entry:03}"),
                })
            )?;
        }
    }
    let _host = profile.start()?;
    let args = ["automations", "receipts", "--automation", "index-order"];
    let data = profile.success(&args)?;
    assert_eq!(data["truncated"], true);
    assert_eq!(data["damagedLineCount"], 0);
    let entries = data["receipts"].as_array().unwrap();
    assert_eq!(entries.len(), 500);
    for (entry, expected) in entries.iter().zip((3..503).rev()) {
        assert_eq!(entry["detail"], format!("fixture-{expected:03}"));
    }

    let human = profile
        .command(env!("CARGO_BIN_EXE_amplefile"))
        .args(args)
        .output()?;
    assert!(
        human.status.success(),
        "{}",
        String::from_utf8_lossy(&human.stderr)
    );
    let human = String::from_utf8(human.stdout).map_err(io::Error::other)?;
    let entries: Vec<_> = human
        .lines()
        .filter_map(|line| line.split_once("fixture-"))
        .collect();
    assert_eq!(entries.len(), 50);
    for ((_, entry), expected) in entries.into_iter().zip(453..503) {
        assert_eq!(entry, format!("{expected:03}"));
    }
    assert!(human.contains("450 older receipt(s) in the --json result."));
    assert!(!human.contains("journal line(s) could not be read"));
    Ok(())
}

#[test]
fn live_parent_attributes_collaboration_lifecycle_automations_and_jobs() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    let host = profile.start()?;
    // Larger than Linux's per-argument limit, with UTF-8 and a final newline.
    let summary = "Résumé and notes. ".repeat(9000) + "\n";
    let result_data = serde_json::json!({"drafts": [1, 3], "ready": true});
    fs::write(profile.scratch.join("summary.txt"), &summary)?;
    fs::write(
        profile.scratch.join("result.json"),
        serde_json::to_vec(&result_data)?,
    )?;
    fs::write(
        profile.scratch.join("worker-question.txt"),
        "Use the shorter draft?",
    )?;
    fs::write(
        profile.scratch.join("agent-question.txt"),
        "File the notes?",
    )?;
    fs::write(profile.scratch.join("answer.txt"), "Yes")?;
    host.choose_model(
        None,
        None,
        Some(amplefile_engine::ModelChoice {
            id: amplefile_engine::Harness::Pi,
            model: "test/model".into(),
            thinking: None,
        }),
    )?;
    let parent = profile.success(&[
        "agent",
        "send",
        "--new",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "Hold parent.",
    ])?;
    let task = field(&parent, "taskId");
    profile.wait_for_gate("parent.started")?;
    let first = attributed(
        &profile,
        task,
        &["connected-folders", "create", "--name", "First"],
    )?;
    let second = attributed(
        &profile,
        task,
        &["connected-folders", "create", "--name", "Second"],
    )?;
    let first = field(&first["connectedFolder"], "id");
    let second = field(&second["connectedFolder"], "id");
    let child = attributed(
        &profile,
        task,
        &[
            "chat",
            "send",
            "--connected-folder",
            first,
            "--new",
            "--harness",
            "pi",
            "--model",
            "test/model",
            "--message",
            "Hold child.",
        ],
    )?;
    let child_task = field(&child, "taskId");
    profile.wait_for_gate("child.started")?;
    // A Worker turn can also own an act, while stale turns get the release's exact refusal.
    attributed(
        &profile,
        child_task,
        &[
            "files",
            "mkdir",
            "--connected-folder",
            first,
            "--path",
            "Worker output",
        ],
    )?;

    attributed(
        &profile,
        task,
        &[
            "chat",
            "steer",
            "--connected-folder",
            first,
            "--target-task",
            child_task,
            "--message",
            "Add detail.",
        ],
    )?;
    let report = attributed(
        &profile,
        task,
        &[
            "chat",
            "report",
            "--connected-folder",
            first,
            "--task",
            child_task,
            "--summary-file",
            "summary.txt",
            "--data",
            "@result.json",
        ],
    )?;
    assert!(report["result"]["summary"].as_str() == Some(&summary));
    assert_eq!(report["result"]["data"], result_data);
    let job = attributed(
        &profile,
        task,
        &[
            "jobs",
            "start",
            "--connected-folder",
            first,
            "--task",
            child_task,
            "--command",
            "true",
        ],
    )?;
    attributed(
        &profile,
        task,
        &[
            "jobs",
            "stop",
            "--connected-folder",
            first,
            "--job",
            field(&job["job"], "jobId"),
        ],
    )?;
    let handoff = attributed(
        &profile,
        task,
        &[
            "chat",
            "handoff",
            "--connected-folder",
            first,
            "--task",
            child_task,
            "--to-connected-folder",
            second,
            "--message",
            "Review the notes.",
        ],
    )?;
    profile.success(&[
        "chat",
        "wait",
        "--connected-folder",
        second,
        "--task",
        field(&handoff, "taskId"),
        "--timeout",
        "10",
    ])?;
    let ask = attributed(
        &profile,
        task,
        &[
            "chat",
            "ask",
            "--connected-folder",
            first,
            "--task",
            child_task,
            "--asynchronous",
            "--question-file",
            "worker-question.txt",
        ],
    )?;
    assert_eq!(ask["question"]["text"], "Use the shorter draft?");
    let answer = attributed(
        &profile,
        task,
        &[
            "chat",
            "answer",
            "--connected-folder",
            first,
            "--question",
            field(&ask["question"], "questionId"),
            "--answer-file",
            "answer.txt",
        ],
    )?;
    assert_eq!(answer["question"]["answer"], "Yes");
    let ask = attributed(
        &profile,
        task,
        &[
            "agent",
            "ask",
            "--task",
            task,
            "--asynchronous",
            "--question-file",
            "agent-question.txt",
        ],
    )?;
    assert_eq!(ask["question"]["text"], "File the notes?");
    let answer = attributed(
        &profile,
        task,
        &[
            "agent",
            "answer",
            "--question",
            field(&ask["question"], "questionId"),
            "--answer-file",
            "answer.txt",
        ],
    )?;
    assert_eq!(answer["question"]["answer"], "Yes");

    let lifecycle = profile.success(&[
        "chat",
        "send",
        "--connected-folder",
        second,
        "--new",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "A settled Chat for lifecycle changes.",
    ])?;
    let chat = field(&lifecycle, "conversationId");
    profile.success(&[
        "chat",
        "wait",
        "--connected-folder",
        second,
        "--task",
        field(&lifecycle, "taskId"),
        "--timeout",
        "10",
    ])?;
    for (verb, extra) in [
        ("rename", &["--title", "New title"][..]),
        ("archive", &[]),
        ("resume", &[]),
        ("compact", &[]),
    ] {
        let mut args = vec![
            "chat",
            verb,
            "--connected-folder",
            second,
            "--conversation",
            chat,
        ];
        args.extend(extra);
        attributed(&profile, task, &args)?;
    }

    let file = profile.scratch.join("automation.json");
    let automation_id = "automation-12345678";
    fs::write(
        &file,
        serde_json::to_vec(&serde_json::json!({
            "kind":"amplefile.automation","version":6,"id":automation_id,
            "createdBy":"human","createdAt":"2026-01-01T00:00:00.000Z","title":"Test run",
            "trigger":{"kind":"manual"},"steps":[
              {"kind":"chat","id":"run","connectedFolder":second,"message":"Hold automation.","model":{"provider":"pi","id":"test/model"}}
            ]
        }))?,
    )?;
    attributed(
        &profile,
        task,
        &[
            "automations",
            "enable",
            "--proposal",
            file.to_str().unwrap(),
        ],
    )?;
    let run = attributed(
        &profile,
        task,
        &["automations", "run", "--automation", automation_id],
    )?;
    profile.wait_for_gate("automation.started")?;
    let timeout = cli_error(
        profile.cli(&[
            "automations",
            "wait",
            "--automation",
            automation_id,
            "--run",
            field(&run["run"], "runId"),
            "--timeout",
            "1",
        ])?,
        7,
        "timeout",
    );
    assert!(
        field(&timeout["error"], "message").starts_with("automations wait timed out after 1s.")
    );
    attributed(
        &profile,
        task,
        &["automations", "stop", "--automation", automation_id],
    )?;
    attributed(
        &profile,
        task,
        &["automations", "disable", "--automation", automation_id],
    )?;
    let waited = profile.cli(&[
        "automations",
        "wait",
        "--automation",
        automation_id,
        "--run",
        field(&run["run"], "runId"),
        "--timeout",
        "10",
    ])?;
    assert_eq!(
        serde_json::from_slice::<Value>(&waited.stdout)?["data"]["run"]["state"],
        "settled"
    );
    attributed(
        &profile,
        task,
        &["automations", "delete", "--automation", automation_id],
    )?;
    Ok(())
}

#[test]
fn receipt_flags_canonicalize_uuid_spelling_before_admission_and_lookup() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.start()?;
    let id = "f8aa6b93-9143-4223-8a70-46d31cbea142";
    let uppercase = id.to_ascii_uppercase();
    let spaced = format!("  \t{uppercase}  ");
    profile.success(&[
        "connected-folders",
        "create",
        "--name",
        "Once",
        "--request-id",
        &spaced,
    ])?;
    for spelling in [&uppercase, &spaced] {
        let receipt = profile.receipt(spelling)?;
        assert_eq!(receipt["requestId"], id);
        assert_eq!(receipt["state"], "ok");
    }
    let replay = profile.cli(&[
        "connected-folders",
        "create",
        "--name",
        "Replay",
        "--request-id",
        id,
    ])?;
    assert_eq!(replay.status.code(), Some(5));
    let folders = profile.success(&["connected-folders", "list"])?;
    assert_eq!(folders["total"], 1);
    for invalid in [
        uppercase.replace('-', ""),
        "anything".to_owned(),
        "settings:".to_owned(),
        format!("work-ui:{}", "x".repeat(256)),
    ] {
        let result = profile.cli(&["receipts", "show", "--id", &invalid])?;
        assert_eq!(result.status.code(), Some(2));
    }
    Ok(())
}

#[test]
fn preview_help_and_replay_recovery_name_the_preview_command() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.start()?;
    for (topic, verb) in [
        ("collaborate", "chat send"),
        ("receipts", "receipts show"),
        ("automations", "automations enable"),
    ] {
        let help = profile.success(&["help", topic])?;
        assert!(
            help["text"]
                .as_str()
                .unwrap()
                .contains(&format!("amplefile-native {verb}"))
        );
    }
    let id = Uuid::new_v4().to_string();
    let args = [
        "connected-folders",
        "create",
        "--name",
        "Once",
        "--request-id",
        &id,
    ];
    profile.success(&args)?;
    let replay = cli_error(profile.cli(&args)?, 5, "conflict");
    assert!(
        replay["error"]["message"]
            .as_str()
            .unwrap()
            .ends_with(&format!(
                "so it was not run again. 'amplefile-native receipts show --id {id}' shows its receipt; send the command with a new --request-id to run it again."
            ))
    );
    Ok(())
}

#[test]
fn readable_admission_protects_replay_without_typed_receipt_details() -> io::Result<()> {
    let mut profile = Profile::new()?;
    let id = Uuid::new_v4().to_string();
    fs::write(
        profile.state.join("cli/receipts/act.jsonl"),
        format!(
            "{{\"requestId\":\"{}\",\"outcome\":\"accepted\",\"command\":false}}\n",
            id.to_uppercase()
        ),
    )?;
    profile.start()?;
    assert_eq!(profile.receipt(&id)?["state"], "accepted");
    let output = profile.cli(&[
        "connected-folders",
        "create",
        "--name",
        "Must stay absent",
        "--request-id",
        &id,
    ])?;
    assert_eq!(output.status.code(), Some(5));
    assert_eq!(profile.success(&["connected-folders", "list"])?["total"], 0);
    Ok(())
}

#[test]
fn damaged_prior_native_journal_keeps_valid_rows_and_latest_rejection() -> io::Result<()> {
    let mut profile = Profile::new()?;
    let prior = profile.state.join("native-host");
    fs::DirBuilder::new().mode(0o700).create(&prior)?;
    let id = Uuid::new_v4().to_string();
    let row = |at: &str, detail: &str| {
        serde_json::json!({
            "at": at, "detail": detail, "requestId": id, "command": "files.add", "outcome": "rejected"
        })
    };
    fs::write(
        prior.join("act.1.jsonl"),
        format!("{}\n", row("2026-01-01T00:00:00Z", "First refusal")),
    )?;
    let live = format!(
        "damaged\n{}\nunfinished",
        row("2025-12-31T23:00:00Z", "Latest refusal")
    );
    fs::write(prior.join("act.jsonl"), &live)?;
    profile.start()?;
    let receipt = profile.receipt(&id)?;
    assert_eq!(receipt["journalSince"], "2026-01-01T00:00:00Z");
    assert_eq!(receipt["receipt"]["detail"], "Latest refusal");
    assert_eq!(fs::read_to_string(prior.join("act.jsonl"))?, live);
    Ok(())
}

#[test]
fn agent_defaults_follow_the_current_conversation() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    let host = profile.start()?;
    host.choose_model(
        Some("amplefile-agent"),
        None,
        Some(amplefile_engine::ModelChoice {
            id: amplefile_engine::Harness::Pi,
            model: "test/model".into(),
            thinking: None,
        }),
    )?;

    for verb in ["status", "result", "abort"] {
        let refusal = cli_error(profile.cli(&["agent", verb])?, 3, "notFound");
        assert_eq!(
            refusal["error"]["message"],
            "No AmpleFile Agent exists yet. Send a message to start one."
        );
    }
    let mut original = String::new();
    for text in ["Start the conversation.", "Continue the conversation."] {
        let sent = profile.success(&["agent", "send", "--message", text])?;
        let chat = field(&sent, "conversationId");
        if original.is_empty() {
            original = chat.to_owned();
        }
        assert_eq!(chat, original);
        profile.success(&[
            "agent",
            "wait",
            "--task",
            field(&sent, "taskId"),
            "--timeout",
            "10",
        ])?;
        let status = profile.success(&["agent", "status"])?;
        assert_eq!(status["conversation"]["id"], original);
        let result = profile.success(&["agent", "result"])?;
        assert_eq!(result["conversationId"], original);
        assert!(
            result["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["content"] == text)
        );
    }

    let sent = profile.success(&["agent", "send", "--new", "--message", "Hold parent."])?;
    let new_chat = field(&sent, "conversationId");
    assert_ne!(new_chat, original);
    profile.wait_for_gate("parent.started")?;
    let aborted = profile.success(&["agent", "abort"])?;
    assert_eq!(aborted["conversationId"], new_chat);
    assert_eq!(aborted["aborted"], true);
    Ok(())
}

#[test]
fn waits_bound_the_follow_and_resuming_can_return_the_result() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    profile.start()?;
    let sent = profile.success(&[
        "agent",
        "send",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "Hold parent.",
    ])?;
    profile.wait_for_gate("parent.started")?;
    let task = field(&sent, "taskId");
    let timeout = cli_error(
        profile.cli(&["agent", "wait", "--task", task, "--timeout", "1"])?,
        7,
        "timeout",
    );
    assert_eq!(
        timeout["error"]["message"],
        "agent wait timed out after 1s. Run the same wait again to keep following the work."
    );
    assert!(timeout.get("receiptId").is_none());
    fs::write(profile.scratch.join("parent.release"), "")?;
    let result = profile.success(&["agent", "wait", "--task", task])?;
    assert_eq!(result["task"]["taskId"], task);
    assert_eq!(result["task"]["state"], "succeeded");

    for mut args in [
        vec!["chat", "wait", "--connected-folder", "Test", "--task", task],
        vec!["agent", "wait", "--task", task],
        vec![
            "automations",
            "wait",
            "--automation",
            "Test",
            "--run",
            "Test",
        ],
    ] {
        args.extend(["--timeout", "2592001"]);
        let error = cli_error(profile.cli(&args)?, 2, "usage");
        assert_eq!(
            error["error"]["message"],
            "--timeout must be an integer between 1 and 2592000 seconds."
        );
    }
    Ok(())
}

#[test]
fn read_and_act_output_report_receipts_and_neutralize_controls() -> io::Result<()> {
    let mut profile = Profile::new()?;
    let cli = || profile.command(env!("CARGO_BIN_EXE_amplefile"));
    let output = cli().args(["--json"]).output()?;
    assert!(output.status.success() && output.stderr.is_empty());
    let raw = String::from_utf8(output.stdout).unwrap();
    let help: Value = serde_json::from_str(&raw)?;
    assert!(raw.lines().count() > 3);
    assert_eq!(help["command"], "help");

    let output = cli().args(["agent", "status", "--json"]).output()?;
    let unavailable = cli_error(output, 6, "unavailable");
    assert_eq!(
        unavailable["error"]["message"],
        "Open AmpleFile to run this command. Act commands need the AmpleFile app running."
    );
    let outside = cli().arg("context").output()?;
    assert!(outside.status.success() && outside.stderr.is_empty());
    assert!(String::from_utf8_lossy(&outside.stdout).ends_with("Connected Folder: none\n"));

    profile.start()?;
    let id = "934ad4e3-2542-4d8c-82f9-6b25d62c36ff";
    let compact = id.replace('-', "");
    for args in [
        vec!["files", "move", "--connected-folder", "Test", "--path", "A"],
        vec![
            "agent",
            "ask",
            "--task",
            id,
            "--question",
            "Next?",
            "--to",
            "parent",
        ],
        vec!["automations", "status", "--automation", "automation-test"],
        vec!["receipts", "show", "--id", id, "--request-id", id],
        vec![
            "connected-folders",
            "create",
            "--name",
            "Test",
            "--request-id",
            &compact,
        ],
        vec![
            "chat",
            "send",
            "--connected-folder",
            "Test",
            "--new",
            "--message",
            "Hello",
            "--attach",
            "fixture.txt",
        ],
    ] {
        let error = cli_error(profile.cli(&args)?, 2, "usage");
        assert!(
            error.get("receiptId").is_none(),
            "Unexpected receipt for {args:?}"
        );
    }
    let folder = profile.success(&["connected-folders", "create", "--name", "Test"])?;
    let id = field(&folder["connectedFolder"], "id");
    let receipt = Uuid::new_v4().to_string();
    let path = "Name\u{202e}Here";
    let output = profile
        .command(env!("CARGO_BIN_EXE_amplefile"))
        .args([
            "files",
            "mkdir",
            "--connected-folder",
            id,
            "--path",
            path,
            "--request-id",
            &receipt,
        ])
        .output()?;
    assert!(output.status.success() && output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("Created folder Name\u{fffd}Here in Test [{id}].\nReceipt: {receipt}\n")
    );
    assert_eq!(profile.receipt(&receipt)?["receipt"]["outcome"], "ok");
    let from = profile.scratch.join("Fixture.txt");
    fs::write(&from, "Fixture contents.")?;
    let add_id = Uuid::new_v4().to_string();
    let added = profile
        .command(env!("CARGO_BIN_EXE_amplefile"))
        .args([
            "files",
            "add",
            "--connected-folder",
            id,
            "--from",
            from.to_str().unwrap(),
            "--request-id",
            &add_id,
        ])
        .output()?;
    assert!(added.status.success() && added.stderr.is_empty());
    let added = String::from_utf8(added.stdout).unwrap();
    assert!(added.starts_with(&format!(
        "Added 1 item to Test [{id}]:\n- Fixture.txt\nRestore point: "
    )));
    assert!(added.ends_with(&format!("\nReceipt: {add_id}\n")));

    let root = PathBuf::from(field(&folder["connectedFolder"], "connectedFolderRoot"));
    std::os::unix::fs::symlink(&from, root.join("Fixture link.txt"))?;
    let deleted = profile
        .command(env!("CARGO_BIN_EXE_amplefile"))
        .args([
            "files",
            "delete",
            "--connected-folder",
            id,
            "--path",
            "Fixture link.txt",
        ])
        .output()?;
    assert!(deleted.status.success() && deleted.stderr.is_empty());
    let deleted = String::from_utf8(deleted.stdout).unwrap();
    assert!(deleted.starts_with(&format!(
        "Deleted file Fixture link.txt in Test [{id}].\nIt is in Recently Deleted until "
    )));
    assert!(deleted.contains(
        "1 file: Fixture link.txt (a link).\nPut it back with 'recently-deleted restore --entry "
    ));
    assert!(deleted.contains("or in Settings → Recently Deleted.\nReceipt: "));
    assert!(!root.join("Fixture link.txt").exists());
    assert_eq!(fs::read_to_string(from)?, "Fixture contents.");
    Ok(())
}

#[test]
fn a_transport_deadline_preserves_the_act_receipt_for_recovery() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    profile.start()?;
    let folder = profile.success(&["connected-folders", "create", "--name", "Deadline"])?;
    let owner = field(&folder["connectedFolder"], "id");
    let turn = profile.success(&[
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--new",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "Hold child.",
    ])?;
    let task = field(&turn, "taskId");
    profile.wait_for_gate("child.started")?;
    let job = profile.success(&[
        "jobs",
        "start",
        "--connected-folder",
        owner,
        "--task",
        task,
        "--command",
        "sleep 4; printf 'output after timeout\n'",
    ])?;
    let job = field(&job["job"], "jobId");
    let request_id = Uuid::new_v4().to_string();
    let output = profile
        .command(env!("CARGO_BIN_EXE_amplefile"))
        .env("AMPLEFILE_CLI_TIMEOUT_MS", "120")
        .args([
            "jobs",
            "output",
            "--connected-folder",
            owner,
            "--job",
            job,
            "--wait",
            "10",
            "--request-id",
            &request_id,
            "--json",
        ])
        .output()?;
    let timeout = cli_error(output, 124, "timeout");
    assert_eq!(
        timeout["error"]["message"],
        format!(
            "AmpleFile did not answer act {request_id} within 120 ms. 'amplefile-native receipts show --id {request_id}' tells whether it ran."
        )
    );
    assert!(timeout.get("receiptId").is_none());
    let deadline = Instant::now() + Duration::from_secs(12);
    while profile.receipt(&request_id)?["state"] != "ok" {
        assert!(Instant::now() < deadline, "The timed-out act never settled");
        thread::sleep(Duration::from_millis(100));
    }
    fs::write(profile.scratch.join("child.release"), "")?;
    Ok(())
}

#[test]
fn message_file_opening_and_validation_use_the_shim_exit_codes() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.start()?;
    fs::write(profile.scratch.join("invalid-utf8"), [0xff])?;
    fs::write(profile.scratch.join("nul"), b"draft\0text")?;
    let fifo = profile.scratch.join("fifo");
    assert!(Command::new("mkfifo").arg(&fifo).status()?.success());
    let oversized = fs::File::create(profile.scratch.join("oversized"))?;
    oversized.set_len(16 * 1024 * 1024 + 1)?;
    for (path, exit, code, message) in [
        ("missing", 1, "failure", "No such file or directory"),
        (
            "home",
            2,
            "usage",
            "--message-file must name a regular file.",
        ),
        ("invalid-utf8", 2, "usage", "--message-file must be UTF-8."),
        (
            "nul",
            2,
            "usage",
            "contains unsupported control characters.",
        ),
        (
            "fifo",
            2,
            "usage",
            "--message-file must name a regular file.",
        ),
        (
            "/dev/null",
            2,
            "usage",
            "--message-file must name a regular file.",
        ),
        (
            "oversized",
            2,
            "usage",
            "--message-file exceeds 16777216 bytes.",
        ),
    ] {
        let failure = cli_error(
            profile.cli(&["agent", "send", "--message-file", path])?,
            exit,
            code,
        );
        assert!(field(&failure["error"], "message").contains(message));
        assert!(failure.get("receiptId").is_none());
    }
    profile.pi()?;
    let message = "Use the file named dash. ".repeat(94_000);
    assert!(message.len() > 2 * 1024 * 1024);
    let message = message.trim_end();
    fs::write(profile.scratch.join("-"), message)?;
    let sent = profile.success(&[
        "agent",
        "send",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message-file",
        "-",
    ])?;
    profile.success(&[
        "agent",
        "wait",
        "--task",
        field(&sent, "taskId"),
        "--timeout",
        "10",
    ])?;
    let result = profile.success(&["agent", "result"])?;
    assert!(result["messages"][0]["content"].as_str() == Some(message));
    Ok(())
}

#[test]
fn the_cli_session_rejects_wrong_tokens_and_rotates_on_restart() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.start()?;
    #[cfg(target_os = "linux")]
    {
        let runtime = profile.scratch.join("amplefile-native");
        let recorded = fs::read_to_string(profile.state.join("native-host/socket-path"))?;
        assert_eq!(PathBuf::from(recorded).parent(), Some(runtime.as_path()));
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o720))?;
        let denied = profile.cli(&["agent", "list"]);
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700))?;
        let denied = cli_error(denied?, 4, "permissionDenied");
        assert!(
            field(&denied["error"], "message")
                .contains("needs a private directory owned by this user")
        );
        assert!(denied.get("receiptId").is_none());
    }
    let path = profile.state.join("native-host/cli-session");
    let original = fs::read_to_string(&path)?;
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    assert_eq!(original.len(), 64);
    assert!(original.bytes().all(|byte| byte.is_ascii_hexdigit()));

    for position in [0, 32, 63] {
        let mut wrong = original.clone().into_bytes();
        wrong[position] = if wrong[position] == b'0' { b'1' } else { b'0' };
        fs::write(&path, wrong)?;
        let rejected = cli_error(profile.cli(&["agent", "list"])?, 4, "permissionDenied");
        assert_eq!(rejected["error"]["message"], "Invalid Engine session");
        assert!(rejected.get("receiptId").is_none());
    }

    profile.stop()?;
    assert!(!path.exists());
    fs::write(&path, &original)?;
    let stale = cli_error(profile.cli(&["agent", "list"])?, 6, "unavailable");
    assert_eq!(
        stale["error"]["message"],
        "Open AmpleFile to run this command. Act commands need the AmpleFile app running."
    );
    profile.start()?;
    assert_ne!(fs::read_to_string(&path)?, original);
    assert_eq!(
        profile.success(&["agent", "list"])?["conversations"],
        serde_json::json!([])
    );
    Ok(())
}

#[test]
fn mutation_output_names_the_effect_and_links_to_its_receipt() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.start()?;
    let fixture = profile.scratch.join("Receipted Folder");
    fs::create_dir(&fixture)?;
    let registered = profile.success(&[
        "connected-folders",
        "register",
        "--path",
        fixture.to_str().unwrap(),
    ])?;
    let folder = field(&registered["connectedFolder"], "id");
    let name = format!("Receipted Folder [{folder}]");
    let created = profile.success(&["chat", "create", "--connected-folder", folder])?;
    let chat = field(&created["conversation"], "id");

    for (command, args, expected) in [
        (
            "connected-folders.role.set",
            vec![
                "connected-folders",
                "role",
                "set",
                "--connected-folder",
                folder,
                "--purpose",
                "Review drafts.",
            ],
            format!(
                "Saved the Role of {name} in .amplefile/role.json. The receipt keeps the previous Role."
            ),
        ),
        (
            "connected-folders.worker.instructions",
            vec![
                "connected-folders",
                "worker",
                "instructions",
                "--connected-folder",
                folder,
                "--instructions",
                "Check the facts.",
            ],
            format!("Saved Worker Instructions for {name}."),
        ),
        (
            "chat.archive",
            vec![
                "chat",
                "archive",
                "--connected-folder",
                folder,
                "--conversation",
                chat,
            ],
            format!(
                "Archived Chat \"{}\" [{chat}] in {name}. Restore it with 'chat resume'.",
                field(&created["conversation"], "title"),
            ),
        ),
    ] {
        let receipt = Uuid::new_v4().to_string();
        let out = profile
            .command(env!("CARGO_BIN_EXE_amplefile"))
            .args(args)
            .args(["--request-id", &receipt])
            .output()?;
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("{expected}\nReceipt: {receipt}\n")
        );
        let recorded = profile.receipt(&receipt)?;
        assert_eq!(recorded["receipt"]["outcome"], "ok");
        assert_eq!(recorded["receipt"]["command"], command);
    }

    assert_eq!(
        profile.success(&[
            "connected-folders",
            "role",
            "show",
            "--connected-folder",
            folder
        ])?["role"]["purpose"],
        "Review drafts."
    );
    assert_eq!(
        profile.success(&[
            "connected-folders",
            "worker",
            "show",
            "--connected-folder",
            folder
        ])?["instructions"],
        "Check the facts."
    );
    let status = profile.success(&[
        "chat",
        "status",
        "--connected-folder",
        folder,
        "--conversation",
        chat,
    ])?;
    assert!(status["conversation"]["archivedAt"].is_string());
    Ok(())
}

#[test]
fn chat_result_returns_more_than_sixteen_mib_through_the_host_socket() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.start()?;
    let folder = profile.success(&["connected-folders", "create", "--name", "Long Chat"])?;
    let id = field(&folder["connectedFolder"], "id");
    let root = PathBuf::from(field(&folder["connectedFolder"], "connectedFolderRoot"));
    let created = profile.success(&["chat", "create", "--connected-folder", id])?;
    let chat = field(&created["conversation"], "id");
    // Each durable message stays below the per-message limit. Together they
    // exceed the old wire limit without launching a real model.
    const MESSAGE_LEN: usize = 7 * 1024 * 1024;
    for (index, marker) in ["a", "b", "c"].into_iter().enumerate() {
        amplefile_core::append_chat_message_pinned(
            &root,
            id,
            chat,
            &amplefile_core::ChatMessage::turn(
                Uuid::new_v4().to_string(),
                "assistant",
                marker.repeat(MESSAGE_LEN),
                1_800_000_000_000 + index as u64,
            ),
        )?;
    }
    let result = profile.success(&[
        "chat",
        "result",
        "--connected-folder",
        id,
        "--conversation",
        chat,
        "--messages",
        "3",
    ])?;
    let messages = result["messages"].as_array().expect("Chat result messages");
    assert_eq!(messages.len(), 3);
    for (message, marker) in messages.iter().zip(b"abc".iter().copied()) {
        let content = field(message, "content");
        assert_eq!(content.len(), MESSAGE_LEN);
        assert!(content.bytes().all(|byte| byte == marker));
    }
    Ok(())
}

#[test]
fn connected_folder_selection_matches_on_trimmed_names_and_reports_conflicts() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.start()?;
    for parent in ["First", "Second"] {
        let folder = profile.scratch.join(parent).join("Photos");
        fs::create_dir_all(&folder)?;
        let connected = profile.success(&[
            "connected-folders",
            "register",
            "--path",
            folder.to_str().unwrap(),
        ])?;
        if parent == "First" {
            let result = profile.success(&["context", "--connected-folder", " Photos "])?;
            assert_eq!(
                result["connectedFolder"]["id"],
                connected["connectedFolder"]["id"]
            );
            let result = profile.success(&["chats", "list", "--connected-folder", " Photos "])?;
            assert_eq!(
                result["connectedFolder"]["id"],
                connected["connectedFolder"]["id"]
            );
        }
    }
    for args in [
        vec!["context", "--connected-folder", " Photos "],
        vec!["chats", "list", "--connected-folder", " Photos "],
    ] {
        let error = cli_error(profile.cli(&args)?, 5, "conflict");
        assert_eq!(
            error["error"]["message"],
            "Connected Folder name is ambiguous: Photos. Use an exact Connected Folder id."
        );
    }
    let path = profile.scratch.join("Missing");
    let error = cli_error(
        profile.cli(&["context", "--connected-folder", path.to_str().unwrap()])?,
        3,
        "notFound",
    );
    assert_eq!(
        error["error"]["message"],
        format!(
            "No Connected Folder is connected at {}. Name one by its id, its exact name, or its own folder's path.",
            path.display()
        )
    );
    Ok(())
}

#[test]
fn setup_families_use_the_released_unknown_command_path() -> io::Result<()> {
    let profile = Profile::new()?;
    for family in [
        "provider",
        "providers",
        "credentials",
        "token",
        "tokens",
        "settings",
    ] {
        let result = profile.cli(&[family, "set"])?;
        assert!(result.stdout.is_empty());
        let error = cli_error(result, 2, "usage");
        let message =
            format!("Unknown command: {family} set\nRun 'amplefile-native help' for usage.");
        assert_eq!(error["error"]["message"], message);
        assert!(error.get("receiptId").is_none());

        let human = profile
            .command(env!("CARGO_BIN_EXE_amplefile"))
            .args([family, "set"])
            .output()?;
        assert_eq!(human.status.code(), Some(2));
        assert!(human.stdout.is_empty());
        assert_eq!(human.stderr, format!("{message}\n").as_bytes());
    }
    Ok(())
}

#[test]
fn worktree_operations_have_receipted_act_envelopes() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    profile.start()?;
    let folder = profile.success(&["connected-folders", "create", "--name", "Working Copies"])?;
    let owner = field(&folder["connectedFolder"], "id");
    let turn = profile.success(&[
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--new",
        "--message",
        "Hold child.",
    ])?;
    profile.wait_for_gate("child.started")?;
    let task = field(&turn, "taskId");
    let receipt = Uuid::new_v4().to_string();
    let args = [
        "worktrees",
        "manage",
        "--action",
        "list",
        "--connected-folder",
        owner,
        "--task",
        task,
        "--request-id",
        &receipt,
    ];
    let listed = profile.cli(&args)?;
    assert!(
        listed.status.success() && listed.stderr.is_empty(),
        "{listed:?}"
    );
    let listed: Value = serde_json::from_slice(&listed.stdout)?;
    assert_eq!(
        listed,
        serde_json::json!({
            "ok": true, "command": "worktrees.manage", "data": {"worktrees": []},
            "receiptId": &receipt,
        })
    );
    assert_eq!(profile.receipt(&receipt)?["receipt"]["outcome"], "ok");
    let wrong_action = profile.cli(&[
        "worktrees",
        "manage",
        "--action",
        "archive",
        "--connected-folder",
        owner,
        "--task",
        task,
    ])?;
    assert!(
        cli_error(wrong_action, 2, "usage")
            .get("receiptId")
            .is_none()
    );
    fs::write(profile.scratch.join("child.release"), "")?;
    Ok(())
}

#[test]
fn host_death_after_act_admission_names_the_receipt_to_recover() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    profile.start()?;
    let folder = profile.success(&["connected-folders", "create", "--name", "Interrupted"])?;
    let owner = field(&folder["connectedFolder"], "id");
    let turn = profile.success(&[
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--new",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "Hold child.",
    ])?;
    profile.wait_for_gate("child.started")?;
    let job = profile.success(&[
        "jobs",
        "start",
        "--connected-folder",
        owner,
        "--task",
        field(&turn, "taskId"),
        "--command",
        "sleep 5",
    ])?;
    let job_id = field(&job["job"], "jobId");
    let started = Instant::now();
    let output = profile.success(&[
        "jobs",
        "output",
        "--connected-folder",
        owner,
        "--job",
        job_id,
        "--wait",
        "0.25",
    ])?;
    assert_eq!(output["job"]["state"], "running");
    assert!(started.elapsed() >= Duration::from_millis(225));
    let invalid = cli_error(
        profile.cli(&[
            "jobs",
            "output",
            "--connected-folder",
            owner,
            "--job",
            job_id,
            "--wait",
            "-0.25",
        ])?,
        2,
        "usage",
    );
    assert_eq!(
        invalid["error"]["message"],
        "--wait must be a number of seconds, 0 or more.\nRun 'amplefile-native help' for usage."
    );
    assert!(invalid.get("receiptId").is_none());

    let receipt = Uuid::new_v4().to_string();
    let cli = profile
        .command(env!("CARGO_BIN_EXE_amplefile"))
        .args([
            "jobs",
            "output",
            "--connected-folder",
            owner,
            "--job",
            job_id,
            "--wait",
            "10",
            "--request-id",
            &receipt,
            "--json",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut kill_after_admission = || -> io::Result<bool> {
        let deadline = Instant::now() + Duration::from_secs(3);
        let admitted = loop {
            if profile.receipt(&receipt)?["state"] == "accepted" {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            thread::sleep(Duration::from_millis(25));
        };
        let mut engine = profile.process.take().expect("Started test host");
        engine.kill().and(engine.wait().map(|_| ()))?;
        Ok(admitted)
    };
    let admitted = kill_after_admission();
    let output = cli.wait_with_output();
    let admitted = admitted?;
    let output = output?;
    assert!(admitted, "The jobs output act was never admitted.");
    let error = cli_error(output, 6, "unavailable");
    assert_eq!(
        error["error"]["message"],
        format!(
            "AmpleFile disconnected before answering act {receipt}. 'amplefile-native receipts show --id {receipt}' tells whether it ran."
        )
    );
    profile.start()?;
    assert_eq!(profile.receipt(&receipt)?["state"], "accepted");
    fs::write(profile.scratch.join("child.release"), "")?;
    Ok(())
}

#[test]
fn question_choices_refuse_duplicates_and_multiline_values_before_waiting() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    profile.start()?;
    let folder = profile.success(&["connected-folders", "create", "--name", "Question Test"])?;
    let owner = field(&folder["connectedFolder"], "id");
    let turn = profile.success(&[
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--new",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "Hold child.",
    ])?;
    let task = field(&turn, "taskId");
    profile.wait_for_gate("child.started")?;
    let args = [
        "chat",
        "ask",
        "--connected-folder",
        owner,
        "--task",
        task,
        "--question",
        "Which format?",
    ];
    for (choice, message) in [
        ("Text ", "A question offers the same choice twice."),
        ("Two\nlines", "A question choice must be one line."),
    ] {
        let rejected = cli_error(
            profile.cli(&[args.as_slice(), &["--option", "Text", "--option", choice]].concat())?,
            2,
            "usage",
        );
        assert_eq!(rejected["error"]["message"], message);
    }
    let accepted =
        profile.success(&[args.as_slice(), &["--option", " Text ", "--option", "PDF"]].concat())?;
    assert_eq!(
        accepted["question"]["options"],
        serde_json::json!(["Text", "PDF"])
    );
    Ok(())
}

#[test]
fn role_cli_reports_the_released_flag_and_storage_refusals() -> io::Result<()> {
    let mut profile = Profile::new()?;
    let host = profile.start()?;
    let root = profile.scratch.join("Workshop");
    fs::create_dir(&root)?;
    let connected = host.register(Uuid::new_v4(), &root, amplefile_host::Surface::Cli)?;
    let folder = connected["id"].as_str().expect("folder id");
    let role = root.join(".amplefile/role.json");
    let content = br#"{"version":2,"purpose":"Read with the newer app."}"#;
    fs::write(&role, content)?;
    let long_purpose = "a".repeat(281);
    let long_entry = "a".repeat(141);
    for (flags, expected, code, exit) in [
        (
            vec!["--purpose", long_purpose.as_str()],
            "--purpose must be at most 280 characters and one line.",
            "usage",
            2,
        ),
        (
            vec!["--accepts", long_entry.as_str()],
            "--accepts entries must each be at most 140 characters and one line.",
            "usage",
            2,
        ),
        (
            vec!["--purpose", "First\nSecond"],
            "--purpose must be at most 280 characters and one line.",
            "usage",
            2,
        ),
        (
            vec!["--purpose", "New value"],
            "This folder's Role was written by a newer version of AmpleFile, so this version will not change it. Update AmpleFile to edit it.",
            "conflict",
            5,
        ),
    ] {
        let mut args = vec![
            "connected-folders",
            "role",
            "set",
            "--connected-folder",
            folder,
        ];
        args.extend(flags);
        let output = profile.cli(&args)?;
        assert_eq!(output.status.code(), Some(exit), "{:?}", output);
        let error: Value = serde_json::from_slice(&output.stderr)?;
        assert_eq!(error["error"]["code"], code);
        assert_eq!(error["error"]["message"], expected);
        assert_eq!(fs::read(&role)?, content);
    }
    Ok(())
}

#[test]
fn legacy_snoozed_chat_can_be_listed_read_and_continued() -> io::Result<()> {
    let mut profile = Profile::new()?;
    profile.pi()?;
    profile.start()?;
    let folder = profile.success(&["connected-folders", "create", "--name", "Legacy"])?;
    let id = field(&folder["connectedFolder"], "id");
    let root = PathBuf::from(field(&folder["connectedFolder"], "connectedFolderRoot"));
    let logs = root.join(".amplefile/conversations");
    fs::create_dir_all(&logs)?;
    let log = logs.join("legacy.jsonl");
    let transcript = concat!(
        r#"{"role":"user","id":"original","content":"An existing message","createdAt":"2026-01-01T00:00:00Z"}"#,
        "\n",
        r#"{"role":"system","id":"lifecycle","kind":"conversation_lifecycle","content":"","createdAt":"2026-01-02T00:00:00Z","lifecycle":{"snoozedUntil":"2099-01-01T00:00:00Z"}}"#,
        "\n",
    );
    fs::write(&log, transcript)?;
    let listed = profile.success(&["chats", "list", "--connected-folder", id])?;
    let chat = &listed["conversations"][0];
    assert_eq!(chat["id"], "legacy");
    assert_eq!(chat["title"], "New Chat");
    assert_eq!(chat["archivedAt"], Value::Null);
    assert!(chat.get("snoozedUntil").is_none());
    let result = profile.success(&[
        "chat",
        "result",
        "--connected-folder",
        id,
        "--conversation",
        "legacy",
    ])?;
    assert_eq!(result["messages"][0]["content"], "An existing message");
    let sent = profile.success(&[
        "chat",
        "send",
        "--connected-folder",
        id,
        "--conversation",
        "legacy",
        "--harness",
        "pi",
        "--model",
        "test/model",
        "--message",
        "Continue this Chat.",
    ])?;
    profile.success(&[
        "chat",
        "wait",
        "--connected-folder",
        id,
        "--task",
        field(&sent, "taskId"),
        "--timeout",
        "10",
    ])?;
    assert!(fs::read_to_string(log)?.starts_with(transcript));
    let obsolete = cli_error(profile.cli(&["chat", "snooze"])?, 2, "usage");
    assert_eq!(
        obsolete["error"]["message"],
        "Unknown command: chat snooze\nRun 'amplefile-native help' for usage."
    );
    Ok(())
}

#[test]
fn removed_commands_report_usage_in_terminal_and_json() -> io::Result<()> {
    let profile = Profile::new()?;
    for (args, path) in [
        (&["chat", "list"][..], "chat list"),
        (
            &["harness", "probe", "--harness", "pi"][..],
            "harness probe",
        ),
    ] {
        let expected = format!("Unknown command: {path}\nRun 'amplefile-native help' for usage.");
        let reply = cli_error(profile.cli(args)?, 2, "usage");
        assert_eq!(reply["error"]["message"], expected);
        assert!(reply.get("receiptId").is_none());
        let human = profile
            .command(env!("CARGO_BIN_EXE_amplefile"))
            .args(args)
            .output()?;
        assert_eq!(human.status.code(), Some(2));
        assert!(human.stdout.is_empty());
        assert_eq!(human.stderr, format!("{expected}\n").as_bytes());
    }
    Ok(())
}

#[test]
fn parser_usage_stays_one_sentence_with_the_preview_help_hint() -> io::Result<()> {
    let profile = Profile::new()?;
    for (args, message) in [
        (
            &["unknown-fixture-command"][..],
            "Unknown command: unknown-fixture-command",
        ),
        (
            &["chat", "rename", "--title", "One", "--title", "Two"][..],
            "--title may be provided only once.",
        ),
        (
            &["chat", "send", "--title", "One"][..],
            "--title cannot be used with 'chat send'.",
        ),
    ] {
        let expected = format!("{message}\nRun 'amplefile-native help' for usage.");
        let reply = cli_error(profile.cli(args)?, 2, "usage");
        assert_eq!(reply["error"]["message"], expected);
        let human = profile
            .command(env!("CARGO_BIN_EXE_amplefile"))
            .args(args)
            .output()?;
        assert_eq!(human.status.code(), Some(2));
        assert!(human.stdout.is_empty());
        assert_eq!(human.stderr, format!("{expected}\n").as_bytes());
    }
    Ok(())
}

#[test]
fn pi_fixture_supports_a_direct_engine_probe() -> io::Result<()> {
    use amplefile_engine::{Engine, Harness, HarnessReadiness};
    let profile = Profile::new()?;
    profile.pi()?;
    let engine = Engine::open_with_programs(
        &profile.state,
        [(Harness::Pi, profile.scratch.join("bin/pi"))].into(),
    )?;
    let probe = engine.probe(Harness::Pi);
    assert_eq!(probe.harness, Harness::Pi);
    assert_eq!(probe.readiness, HarnessReadiness::ProtocolReady);
    Ok(())
}

#[test]
fn additional_commands_are_discoverable_in_help_and_skill() -> io::Result<()> {
    let profile = Profile::new()?;
    for (family, verb) in [("requests", "checklist"), ("automations", "restore")] {
        let help = profile.success(&["help", family, verb])?;
        assert!(field(&help, "text").contains("Preview addition."));
    }
    let terminal = profile.scratch.join("home/.local/bin");
    fs::create_dir_all(&terminal)?;
    let command = amplefile_core::identity::CLI_COMMAND;
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_amplefile"), terminal.join(command))?;
    let skill = profile.success(&["skill"])?;
    let skill = field(&skill, "text");
    for (verb, purpose) in [
        (
            "requests checklist --task",
            "updates your live task's checklist",
        ),
        (
            "automations restore --receipt",
            "restores a deleted Automation",
        ),
    ] {
        let arguments = format!(" {verb} ");
        assert!(
            skill.lines().any(|line| {
                line.contains(purpose)
                    && line
                        .split('`')
                        .nth(1)
                        .is_some_and(|example| example.contains(&arguments))
            }),
            "The Skill should show how to use {verb}"
        );
    }
    assert!(!skill.contains("Preview addition:"));
    Ok(())
}
