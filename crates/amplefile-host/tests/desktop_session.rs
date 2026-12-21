use amplefile_host::{FolderAct, HistoryAct, HostClient, Page, Surface, WindowAction};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
#[path = "../../amplefile-core/tests/support/recovery_metadata.rs"]
mod recovery_metadata;

#[test]
fn desktop_engine_readiness_starts_after_a_slow_login_shell() -> io::Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};

    const FIXTURE: &str = "AMPLEFILE_TEST_SLOW_LOGIN";
    if let Some(profile) = std::env::var_os(FIXTURE) {
        let profile = Path::new(&profile);
        amplefile_host::own_desktop_session(profile)?;
        let _desktop = HostClient::launch(profile)?;
        assert!(profile.join("shell-finished").is_file());
        HostClient::shutdown_desktop_for_restart(profile)?;
        assert_eq!(
            HostClient::launch(profile)
                .err()
                .expect("desktop is quitting")
                .kind(),
            io::ErrorKind::ConnectionAborted
        );
        return Ok(());
    }

    let scratch = tempfile::tempdir()?;
    let profile = scratch.path().join("profile");
    let home = scratch.path().join("home");
    fs::create_dir(&profile)?;
    fs::create_dir(&home)?;
    let shell = scratch.path().join("slow-shell");
    fs::write(
        &shell,
        "#!/bin/sh\nsleep 8.3\ntouch \"$AMPLEFILE_TEST_SLOW_LOGIN/shell-finished\"\nexec /bin/sh -c \"$2\"\n",
    )?;
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o700))?;
    let launcher = scratch.path().join("desktop-fixture");
    copy_desktop_fixture(&launcher)?;
    symlink(
        env!("CARGO_BIN_EXE_amplefile-engine"),
        scratch.path().join("amplefile-engine"),
    )?;
    let result = output_of(
        Command::new(launcher)
            .args([
                "--exact",
                "desktop_engine_readiness_starts_after_a_slow_login_shell",
            ])
            .env(FIXTURE, &profile)
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("SHELL", &shell)
            .env_remove("TERM")
            .env_remove("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV")
            .env_remove("AMPLEFILE_RESOLVING_LOGIN_SHELL")
            .env_remove("DBUS_SESSION_BUS_ADDRESS"),
    )?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

#[test]
fn concurrent_desktop_launches_share_one_failed_attempt() -> io::Result<()> {
    use std::{os::unix::fs::PermissionsExt, sync::Barrier};

    const FIXTURE: &str = "AMPLEFILE_TEST_FAILED_START";
    const TEST: &str = "concurrent_desktop_launches_share_one_failed_attempt";
    if let Some(profile) = std::env::var_os(FIXTURE) {
        let profile = Path::new(&profile);
        amplefile_host::own_desktop_session(profile)?;
        let arrive = Barrier::new(4);
        let failures = thread::scope(|scope| {
            let calls: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        arrive.wait();
                        HostClient::launch(profile)
                            .err()
                            .expect("fixture Engine never starts")
                    })
                })
                .collect();
            calls
                .into_iter()
                .map(|call| call.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert!(failures.iter().all(|error| {
            error.kind() == io::ErrorKind::TimedOut && error.to_string() == failures[0].to_string()
        }));
        assert_eq!(fs::read_to_string(profile.join("attempts"))?, "start\n");
        return Ok(());
    }

    let scratch = tempfile::tempdir()?;
    let profile = scratch.path().join("profile");
    let home = scratch.path().join("home");
    fs::create_dir(&profile)?;
    fs::create_dir(&home)?;
    let launcher = scratch.path().join("desktop-fixture");
    copy_desktop_fixture(&launcher)?;
    let engine = scratch.path().join("amplefile-engine");
    fs::write(
        &engine,
        "#!/bin/sh\nprintf 'start\\n' >> \"$2/attempts\"\nexit 1\n",
    )?;
    fs::set_permissions(&engine, fs::Permissions::from_mode(0o700))?;
    let result = output_of(
        Command::new(launcher)
            .args(["--exact", TEST])
            .env(FIXTURE, &profile)
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env_remove("DBUS_SESSION_BUS_ADDRESS"),
    )?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

/// Run a freshly written fixture executable. Another test thread may fork while the
/// copy is still open for writing; that child holds the handle until it execs, so
/// exec briefly fails with "text file busy". Retry only that error, for a bounded time.
fn output_of(command: &mut Command) -> io::Result<std::process::Output> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match command.output() {
            Err(error)
                if error.kind() == io::ErrorKind::ExecutableFileBusy
                    && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

fn copy_desktop_fixture(launcher: &Path) -> io::Result<()> {
    let executable = std::env::current_exe()?;
    fs::hard_link(&executable, launcher).or_else(|_| fs::copy(executable, launcher).map(drop))
}

struct Session {
    child: Child,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn start(
    profile: &Path,
    home: &Path,
    data: &Path,
) -> io::Result<(Session, HostClient, HostClient)> {
    spawn_engine(
        Command::new(env!("CARGO_BIN_EXE_amplefile-engine")),
        profile,
        home,
        data,
    )
}

fn spawn_engine(
    mut command: Command,
    profile: &Path,
    home: &Path,
    data: &Path,
) -> io::Result<(Session, HostClient, HostClient)> {
    let child = command
        .arg("--state-root")
        .arg(profile)
        .env("HOME", home)
        .env("XDG_DATA_HOME", data)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()?;
    let session = Session { child };
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let (Ok(desktop), Ok(cli)) = (
            HostClient::connect(profile),
            HostClient::connect_cli(profile),
        ) {
            return Ok((session, desktop, cli));
        }
        thread::sleep(Duration::from_millis(10));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "Test Engine did not start",
    ))
}
fn act(host: &HostClient, folder: &str, act: FolderAct) -> io::Result<Value> {
    host.act(Uuid::new_v4(), folder, act, Surface::Cli)
}
#[test]
fn damaged_automation_authority_leaves_the_host_available() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("state");
    let home = scratch.path().join("home");
    let folder = home.join("Content");
    let data = home.join("xdg-data");
    fs::create_dir_all(&folder)?;
    let connected = amplefile_core::Registry::connect(&state, &folder)?;
    fs::create_dir_all(state.join("automations"))?;
    let authority = state.join("automations/automations.json");
    fs::write(&authority, b"{")?;
    let (_session, window, cli) = start(&state, &home, &data)?;
    let expected = format!(
        "AmpleFile disabled automations: The automation store at {} is not readable JSON. Nothing is guessed from damaged authority state.",
        authority.display()
    );
    assert_eq!(
        window.automation_settings(None, None, true)?["authorityError"],
        expected
    );
    let error = cli
        .management(
            Uuid::new_v4(),
            amplefile_host::ManagementAct::ListAutomations,
            Surface::Cli,
        )
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotConnected);
    assert_eq!(error.to_string(), expected);
    let settings = window.automation_settings(None, None, false)?;
    assert!(settings["continuationsEnabled"].is_boolean());
    assert!(settings["automations"].is_null() && settings["proposals"].is_null());
    act(
        &cli,
        &connected.id,
        FolderAct::Create {
            path: "New Folder".into(),
            directory: true,
        },
    )?;
    assert!(folder.join("New Folder").is_dir());
    assert_eq!(fs::read(&authority)?, b"{");
    Ok(())
}
#[test]
fn content_acts_update_both_folder_timestamps_and_most_recent_order() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("state");
    let home = scratch.path().join("home");
    let root = home.join("First");
    let other = home.join("Second");
    fs::create_dir_all(&root)?;
    fs::create_dir(&other)?;
    let folder = amplefile_core::Registry::connect(&state, &root)?;
    std::thread::sleep(Duration::from_millis(10));
    let neighbor = amplefile_core::Registry::connect(&state, &other)?;
    assert_eq!(
        amplefile_core::Registry::load(&state)?.folders()[0].id,
        neighbor.id
    );
    let manifest = root.join(".amplefile/connected-folder.json");
    let mut portable: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    portable["extension"] = json!({"keep":true});
    fs::write(&manifest, serde_json::to_vec(&portable)?)?;
    let (_session, window, cli) = start(&state, &home, &home.join("data"))?;
    let created = WindowAction::Create {
        parent: root.clone(),
        name: "draft.txt".into(),
        directory: false,
    };
    window.window_action(created.clone())?;
    let check = |after: &str| -> io::Result<String> {
        let registry = amplefile_core::Registry::load(&state)?;
        let latest = &registry.folders()[0];
        assert_eq!(latest.id, folder.id);
        assert!(latest.updated_at.as_str() > after);
        let portable: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
        assert_eq!(portable["updatedAt"], latest.updated_at);
        assert_eq!(portable["extension"], json!({"keep":true}));
        assert_eq!(
            registry.select(&neighbor.id)?.updated_at,
            neighbor.updated_at
        );
        Ok(latest.updated_at.clone())
    };
    assert!(root.join("draft.txt").is_file());
    let created_at = check(&folder.updated_at)?;
    assert!(window.window_action(created).is_err());
    assert_eq!(
        amplefile_core::Registry::load(&state)?.folders()[0].updated_at,
        created_at
    );
    std::thread::sleep(Duration::from_millis(10));
    act(
        &cli,
        &folder.id,
        FolderAct::Rename {
            path: "draft.txt".into(),
            name: "notes.txt".into(),
        },
    )?;
    assert!(root.join("notes.txt").is_file());
    check(&created_at)?;
    Ok(())
}

#[test]
fn host_actions_repair_registered_manifest_and_keep_the_portable_id() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("state");
    let home = scratch.path().join("home");
    let folder = home.join("Content");
    fs::create_dir_all(&folder)?;
    let connected = amplefile_core::Registry::connect(&state, &folder)?;
    let manifest = folder.join(".amplefile/connected-folder.json");
    let (_session, window, cli) = start(&state, &home, &home.join("data"))?;

    fs::remove_file(&manifest)?;
    let cli_path = "cli-folder";
    act(
        &cli,
        &connected.id,
        FolderAct::Create {
            path: cli_path.into(),
            directory: true,
        },
    )?;
    assert!(folder.join(cli_path).is_dir());
    assert_eq!(
        amplefile_core::read_identity(&folder)?.unwrap().id,
        connected.id
    );

    fs::write(&manifest, b"{")?;
    let original = folder.join("notes");
    fs::write(&original, b"original bytes")?;
    window.window_action(WindowAction::Rename {
        path: original,
        name: "renamed".into(),
    })?;
    assert_eq!(fs::read(folder.join("renamed"))?, b"original bytes");
    assert_eq!(
        amplefile_core::read_identity(&folder)?.unwrap().id,
        connected.id
    );
    Ok(())
}

#[test]
fn reconnect_uses_the_registry_when_the_portable_id_was_replaced() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("state");
    let home = scratch.path().join("home");
    let root = home.join("Projects");
    fs::create_dir_all(&root)?;
    let connected = amplefile_core::Registry::connect(&state, &root)?;
    let manifest = root.join(".amplefile/connected-folder.json");
    let mut portable: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    portable["id"] = "space-1234567890abcdef".into();
    portable["futureOption"] = serde_json::json!({"color":"teal"});
    fs::write(&manifest, serde_json::to_vec(&portable)?)?;
    fs::write(root.join("note.txt"), "keep these bytes")?;
    let (_session, window, _) = start(&state, &home, &home.join("data"))?;

    let refusal = window
        .window_action(WindowAction::Rename {
            path: root.join("note.txt"),
            name: "unapproved.txt".into(),
        })
        .unwrap_err();
    assert_eq!(refusal.to_string(), "This Connected Folder changed.");
    let result = window.register(Uuid::new_v4(), &root, Surface::MainWindow)?;
    assert_eq!(result["id"], connected.id);
    let repaired: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    assert_eq!(repaired["id"], connected.id);
    assert_eq!(repaired["futureOption"], portable["futureOption"]);
    assert_eq!(
        fs::read_to_string(root.join("note.txt"))?,
        "keep these bytes"
    );
    assert!(!root.join("unapproved.txt").exists());
    assert_eq!(amplefile_core::Registry::load(&state)?.folders().len(), 1);
    Ok(())
}
#[test]
fn linked_disconnect_uses_the_registered_id_without_touching_portable_content() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("state");
    let home = scratch.path().join("home");
    let root = home.join("Projects");
    fs::create_dir_all(&root)?;
    fs::write(root.join("note.txt"), b"ordinary content")?;
    let first = amplefile_core::Registry::connect(&state, &root)?;
    let portable = root.join(".amplefile");
    let (_session, window, _) = start(&state, &home, &home.join("data"))?;

    fs::remove_dir_all(&portable)?;
    let removed = act(&window, &first.id, FolderAct::UnregisterFolder)?;
    assert_eq!(removed["removed"], true);
    assert!(!portable.exists(), "Disconnect recreated portable metadata");
    assert!(amplefile_core::Registry::load(&state)?.folders().is_empty());

    let second = amplefile_core::Registry::connect(&state, &root)?;
    let path = portable.join("connected-folder.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path)?)?;
    manifest["id"] = "space-1234567890abcdef".into();
    let foreign = serde_json::to_vec(&manifest)?;
    fs::write(&path, &foreign)?;
    let removed = act(&window, &second.id, FolderAct::UnregisterFolder)?;
    assert_eq!(removed["removed"], true);
    assert_eq!(fs::read(&path)?, foreign);
    assert_eq!(fs::read(root.join("note.txt"))?, b"ordinary content");
    assert!(amplefile_core::Registry::load(&state)?.folders().is_empty());
    Ok(())
}

#[test]
fn startup_settles_released_requests_and_allows_deleting_their_chats() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let root = home.join("Projects");
    fs::create_dir_all(&root)?;
    let folder = amplefile_core::Registry::connect(&state, &root)?;
    fs::create_dir_all(state.join("requests"))?;
    fs::create_dir_all(state.join("turns"))?;
    let original = "2026-01-05T10:20:30.000Z";
    let inputs = [
        (
            "req-20260105102030-02020202",
            "chat-interrupted",
            "turn-old-running",
        ),
        (
            "req-20260105102030-03030303",
            "chat-completed",
            "turn-old-completed",
        ),
    ];
    let mut requests = String::new();
    for (request, chat, task) in inputs {
        amplefile_core::append_chat_message_pinned(
            &root,
            &folder.id,
            chat,
            &amplefile_core::ChatMessage::turn(
                "question".into(),
                "user",
                "Keep this transcript.".into(),
                1,
            ),
        )?;
        requests.push_str(&format!("{}\n", serde_json::json!({
            "schema":"amplefile.request.v1","requestId":request,"kind":"connected-folder",
            "rootId":request,"parentRequestId":null,"parentTaskId":null,"depth":0,
            "owner":{"connectedFolderId":folder.id,"conversationId":chat},"surface":"main-window",
            "createdAt":original,"updatedAt":original,"settledAt":null,"deadline":null,
            "state":"working","turns":[{"taskId":task,"state":"running","role":"origin",
                "acceptedAt":original,"settledAt":null,"messageId":null,"error":null}],
            "childRequestIds":[],"questionIds":[],"results":[],
            "usage":{"turns":0,"inputTokens":0,"outputTokens":0,"amountUsdComplete":true},
            "continuationCount":0,"deliveredChildTaskIds":[],"continuationState":null,
            "stopRequestedAt":null,"limitHit":null,"reconciledAt":null,
            "content":"Keep this transcript.","attachments":[]
        })));
    }
    fs::write(state.join("requests/requests.jsonl"), requests)?;
    fs::write(
        state.join("turns/turns.jsonl"),
        format!(
            "{}\n",
            serde_json::json!({
                "schema":"amplefile.turn.v1","turnId":inputs[1].2,"requestId":"released-act",
                "requestDigest":"fixture","connectedFolderId":folder.id,"conversationId":inputs[1].1,
                "status":"succeeded","userMessageId":"question","userMessageCreatedAt":original,
                "userMessagePersisted":true,"acceptedAt":original,"updatedAt":original,
                "messageId":"completed-reply","assistantText":"Done.","actorKind":"person"
            })
        ),
    )?;

    let (_session, window, _) = start(&state, &home, &home.join("data"))?;
    let read = |id| window.request_read(Uuid::new_v4(), &home, Some(id));
    let interrupted = read(inputs[0].0)?;
    assert_eq!(interrupted["request"]["state"], "failed");
    assert!(interrupted["request"]["reconciledAt"].is_string());
    assert_eq!(interrupted["request"]["turns"][0]["state"], "interrupted");
    assert_eq!(
        interrupted["request"]["turns"][0]["error"],
        "AmpleFile closed before this turn finished."
    );
    let completed = read(inputs[1].0)?;
    assert_eq!(completed["request"]["state"], "done");
    assert_eq!(completed["request"]["turns"][0]["state"], "succeeded");
    assert!(
        window.list(None)?.is_empty(),
        "startup dispatched an old request"
    );
    let result = window.act(
        Uuid::new_v4(),
        &folder.id,
        FolderAct::ChatEdit(amplefile_host::ChatEdit::Delete(inputs[0].1.into())),
        Surface::MainWindow,
    )?;
    assert!(result["recentlyDeleted"]["entryId"].is_string());
    assert!(
        !root
            .join(".amplefile/conversations")
            .join(format!("{}.jsonl", inputs[0].1))
            .exists()
    );
    Ok(())
}

#[test]
fn window_delete_records_one_recoverable_receipt_per_selected_row() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let root = home.join("Projects");
    fs::create_dir_all(&root)?;
    let folder = amplefile_core::Registry::connect(&state, &root)?;
    let ordinary = root.join("notes.txt");
    let link = root.join("note-link");
    fs::write(&ordinary, "original notes")?;
    let preserve = recovery_metadata::needs_original(&ordinary)?;
    std::os::unix::fs::symlink("notes.txt", &link)?;
    let (_session, window, cli) = start(&state, &home, &home.join("data"))?;

    let batch = Uuid::new_v4();
    let action = WindowAction::Trash {
        paths: vec![ordinary.clone(), link.clone()],
    };
    let result = window.window_action_with_id(batch, action.clone())?;
    assert_eq!(result["partial"], false);
    let rows = result["recoveries"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let report = |row: &Value| -> io::Result<Value> {
        let id = row["receiptId"].as_str().unwrap();
        let read = cli.receipt(Uuid::new_v4(), id)?;
        assert_eq!(read["state"], "ok");
        assert_eq!(read["command"], "files.delete");
        assert_eq!(read["receipt"]["surface"], "main-window");
        assert_eq!(read["receipt"]["connectedFolderId"], folder.id);
        assert_eq!(read["receipt"]["checkpointId"], row["safetyCheckpointId"]);
        let undo = &read["receipt"]["undoRef"];
        let kind = if undo["kind"] == "recently-deleted-entry" {
            "trash"
        } else {
            "checkpoint"
        };
        assert_eq!(
            read["receipt"]["detail"],
            format!(
                "Connected Folder {}; {kind} {}",
                folder.id,
                undo["value"].as_str().unwrap()
            )
        );
        Ok(read["receipt"]["undoRef"].clone())
    };
    assert_ne!(rows[0]["receiptId"], rows[1]["receiptId"]);
    assert_eq!(
        report(&rows[0])?,
        if preserve {
            json!({"kind":"recently-deleted-entry","value":rows[0]["recovery"]["entryId"]})
        } else {
            serde_json::json!({
                "kind":"safety-checkpoint","value":rows[0]["safetyCheckpointId"]
            })
        }
    );
    assert_eq!(
        report(&rows[1])?,
        serde_json::json!({
            "kind":"recently-deleted-entry","value":rows[1]["recovery"]["entryId"]
        })
    );
    let records = amplefile_core::list_recently_deleted(&state)?;
    assert_eq!(records.entries.len(), 1 + usize::from(preserve));
    for row in &rows[usize::from(!preserve)..] {
        assert!(
            records
                .entries
                .iter()
                .any(|entry| entry["receiptId"] == row["receiptId"])
        );
    }
    assert!(!ordinary.exists());
    assert!(!link.is_symlink());

    fs::write(&ordinary, "a new occupant")?;
    assert!(window.window_action_with_id(batch, action).is_err());
    assert_eq!(fs::read_to_string(&ordinary)?, "a new occupant");
    let duplicate = Uuid::new_v4();
    let error = cli
        .act(
            duplicate,
            &folder.id,
            FolderAct::Create {
                path: "notes.txt".into(),
                directory: false,
            },
            Surface::Cli,
        )
        .unwrap_err();
    let failed = cli.receipt(Uuid::new_v4(), duplicate)?;
    assert_eq!(failed["state"], "error");
    assert_eq!(failed["receipt"]["detail"], error.to_string());
    Ok(())
}

#[test]
fn role_editor_guards_changed_fields_and_clears_one_list_without_losing_other_edits()
-> io::Result<()> {
    use amplefile_core::RoleFields;

    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let root = home.join("Projects");
    fs::create_dir_all(&root)?;
    let folder = amplefile_core::Registry::connect(&state, &root)?;
    let (_session, window, cli) = start(&state, &home, &home.join("data"))?;
    let initial = RoleFields {
        purpose: Some("Summarize notes".into()),
        produces: Some(vec!["Briefs".into()]),
        ..Default::default()
    };
    act(&cli, &folder.id, FolderAct::RoleSet(initial.clone()))?;
    act(
        &cli,
        &folder.id,
        FolderAct::RoleSet(RoleFields {
            purpose: Some("Review notes".into()),
            ..Default::default()
        }),
    )?;
    let save = |original, fields| {
        window.act(
            Uuid::new_v4(),
            &folder.id,
            FolderAct::RoleEdit { original, fields },
            Surface::MainWindow,
        )
    };
    let manifest = root.join(".amplefile/role.json");
    let before = fs::read(&manifest)?;
    let error = save(
        initial.clone(),
        RoleFields {
            purpose: Some("Write notes".into()),
            ..initial.clone()
        },
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(
        error.to_string(),
        "The purpose changed since you began editing. Copy any edits you want to keep, then cancel and reopen the Role to see the current value."
    );
    assert_eq!(fs::read(&manifest)?, before);

    save(
        initial.clone(),
        RoleFields {
            produces: Some(vec![]),
            ..initial
        },
    )?;
    let saved: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    assert_eq!(saved["purpose"], "Review notes");
    assert!(saved.get("produces").is_none());
    Ok(())
}

#[test]
fn search_continues_only_with_its_unmodified_cursor_in_the_same_engine_session() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let profile = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let data = home.join("data");
    let root = home.join("Projects");
    fs::create_dir_all(&root)?;
    let scope = amplefile_core::Registry::connect(&profile, &root)?.id;
    fs::write(root.join("alpha.txt"), "quasar one\nquasar two\n")?;
    fs::write(root.join("beta.txt"), "quasar three\nquasar four\n")?;
    let search = |client: &HostClient, cursor: Option<String>| {
        act(
            client,
            &scope,
            FolderAct::Search {
                scope: "files".into(),
                ranked: false,
                query: "quasar".into(),
                path: None,
                cursor,
                limit: Some(1),
            },
        )
    };
    let assert_expired = |error: io::Error| {
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            error.to_string(),
            "This continuation cursor is invalid or expired. Start the retrieval again."
        );
    };
    let cursor = {
        let (_session, _window, cli) = start(&profile, &home, &data)?;
        let first = search(&cli, None)?;
        let cursor = first["nextCursor"].as_str().unwrap().to_owned();
        let next = search(&cli, Some(cursor.clone()))?;
        assert_ne!(first["files"], next["files"]);
        let mut altered = cursor.clone().into_bytes();
        altered[0] = if altered[0] == b'A' { b'B' } else { b'A' };
        assert_expired(search(&cli, Some(String::from_utf8(altered).unwrap())).unwrap_err());
        cursor
    };
    let (_session, _window, cli) = start(&profile, &home, &data)?;
    assert_expired(search(&cli, Some(cursor)).unwrap_err());
    assert!(!search(&cli, None)?["files"].as_array().unwrap().is_empty());
    Ok(())
}

#[test]
fn startup_recovers_a_released_managed_folder_claim() -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    fs::create_dir_all(&state)?;
    fs::create_dir_all(&home)?;
    let folder = amplefile_core::create_managed_folder(&state, "Recovered notes")?;
    fs::write(folder.root.join("notes"), b"release data")?;
    let before = amplefile_core::save_checkpoint(&state, &folder, Some("Before deletion"))?;
    let original = fs::metadata(&folder.root)?;
    let base = state.join("spaces");
    let transaction = Uuid::new_v4();
    let claim = base.join(format!(".space-removal-{transaction}"));
    fs::rename(&folder.root, &claim)?;
    fs::create_dir(&folder.root)?;
    fs::write(folder.root.join("unrelated"), b"new occupant")?;
    let registry = state.join("connected-folder-registry.json");
    let mut record: Value = serde_json::from_slice(&fs::read(&registry)?)?;
    record["pendingRemovals"] = serde_json::json!([{
        "transactionId":format!("space-removal_{transaction}"),
        "connectedFolderId":folder.id, "connectedFolderRoot":folder.root,
        "storage":"managed", "managedBase":base,
        "managedRootIdentity":{"realPath":folder.root, "managedBaseRealPath":base,
            "device":original.dev().to_string(), "inode":original.ino().to_string()},
        "managedRootClaimed":true, "phase":"requested", "requestedAt":"2026-12-01T00:00:00.000Z"
    }]);
    fs::write(&registry, serde_json::to_vec(&record)?)?;

    let (_session, _window, cli) = start(&state, &home, &home.join("data"))?;
    let entries = amplefile_core::list_recently_deleted(&state)?;
    assert!(entries.damaged.is_empty());
    assert_eq!(entries.entries.len(), 1);
    assert_eq!(entries.entries[0]["restorable"], "in-place");
    assert_eq!(entries.entries[0]["connectedFolderId"], folder.id);
    assert!(!claim.exists());
    assert_eq!(fs::read(folder.root.join("unrelated"))?, b"new occupant");
    let record: Value = serde_json::from_slice(&fs::read(&registry)?)?;
    assert_eq!(record["pendingRemovals"], serde_json::json!([]));
    assert_eq!(record["connectedFolders"], serde_json::json!([]));
    let id = entries.entries[0]["id"].as_str().unwrap();
    cli.management(
        Uuid::new_v4(),
        amplefile_host::ManagementAct::RestoreRecentlyDeleted { id: id.into() },
        Surface::Cli,
    )?;
    let registry = amplefile_core::Registry::load(&state)?;
    let restored = registry.select(&folder.id)?;
    assert_eq!(fs::read(restored.root.join("notes"))?, b"release data");
    assert_eq!(
        amplefile_core::list_checkpoints(&state, &restored.root)?[0].checkpoint_id,
        before.checkpoint.checkpoint_id
    );
    assert_eq!(fs::read(folder.root.join("unrelated"))?, b"new occupant");
    Ok(())
}
#[test]
fn agent_chat_delete_and_release_recovery_keep_the_exact_transcript() -> io::Result<()> {
    use amplefile_host::ManagementAct;
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let chat = "conversation-handoff";
    let name = format!("{chat}.jsonl");
    let relative = format!(".amplefile/conversations/{name}");
    let transcript = state.join("management").join(&relative);
    let text = b"{\"id\":\"user-1\",\"role\":\"user\",\"content\":\"Prepare notes\",\"createdAt\":\"2026-12-01T00:00:00.000Z\"}\n";
    let legacy_id = "trash-20261201000000-aabbccdd";
    let entry = state.join("recently-deleted/entries").join(legacy_id);
    fs::create_dir_all(entry.join("payload"))?;
    fs::write(entry.join("payload").join(&name), text)?;
    fs::write(
        entry.join("manifest.json"),
        serde_json::to_vec(&serde_json::json!({
            "version":1,"id":legacy_id,"kind":"file","reason":"agent.chat.delete",
            "connectedFolderId":"amplefile-agent","connectedFolderName":"AmpleFile Agent",
            "originalPath":relative,"displayName":"Prepare notes","sizeBytes":text.len(),
            "deletedAt":"2026-12-01T00:00:00.000Z","restoreBy":"2099-01-01T00:00:00.000Z",
            "receiptId":null,"payload":{"kind":"tree","name":name},"complete":true
        }))?,
    )?;
    fs::create_dir_all(&home)?;
    let (_session, window, cli) = start(&state, &home, &home.join("data"))?;
    let restore = |id: &str| {
        cli.management(
            Uuid::new_v4(),
            ManagementAct::RestoreRecentlyDeleted { id: id.into() },
            Surface::Cli,
        )
    };
    assert_eq!(
        amplefile_core::list_recently_deleted(&state)?.entries[0]["restorable"],
        "in-place"
    );
    fs::create_dir_all(transcript.parent().unwrap())?;
    fs::write(&transcript, b"newer Chat")?;
    assert!(restore(legacy_id).is_err());
    assert_eq!(fs::read(&transcript)?, b"newer Chat");
    fs::remove_file(&transcript)?;
    let restored = restore(legacy_id)?;
    let chat_restore = serde_json::json!({
        "kind":"chat","conversationId":chat,"recoveryRetained":false
    });
    assert_eq!(restored["restored"], chat_restore);
    assert_eq!(fs::read(&transcript)?, text);
    assert!(!entry.exists());
    let delete = || ManagementAct::DeleteAgentChat { chat: chat.into() };
    assert_eq!(
        cli.management(Uuid::new_v4(), delete(), Surface::Cli)
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    let deleted = window.management(Uuid::new_v4(), delete(), Surface::Popover)?;
    let id = deleted["recentlyDeleted"]["entryId"].as_str().unwrap();
    assert!(!transcript.exists());
    let rows = amplefile_core::list_recently_deleted(&state)?.entries;
    assert_eq!(rows[0]["reason"], "agent.chat.delete");
    assert_eq!(rows[0]["id"], id);
    assert_eq!(restore(id)?["restored"], chat_restore);
    assert_eq!(fs::read(&transcript)?, text);
    assert!(
        amplefile_core::list_recently_deleted(&state)?
            .entries
            .is_empty()
    );
    Ok(())
}
#[test]
fn new_session_keeps_receipts_and_reversible_file_effects() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("state");
    let home = scratch.path().join("home");
    let folder = home.join("My files");
    let data = home.join("xdg-data");
    fs::create_dir_all(&folder)?;
    fs::create_dir_all(state.join("requests"))?;
    let prior = serde_json::json!({
        "version": 1,
        "lastPurgeAt": chrono::Utc::now().to_rfc3339(),
        "continuationsEnabled": true
    });
    fs::write(
        state.join("requests/settings.json"),
        serde_json::to_vec(&prior)?,
    )?;
    let (mut session, window, cli) = start(&state, &home, &data)?;
    // The CLI token is also the one shell-capable Workers can use. Setup
    // and credentials belong exclusively to the interactive desktop session.
    assert!(window.harness_setup_states()?.is_empty());
    assert!(window.harness_updates(false)?.is_empty());
    for result in [
        cli.harness_updates(true).map(|_| ()),
        cli.image_settings().map(|_| ()),
        cli.continuation_settings().map(|_| ()),
        cli.management(
            Uuid::new_v4(),
            amplefile_host::ManagementAct::SetContinuations { enabled: false },
            Surface::Cli,
        )
        .map(|_| ())
        .map_err(amplefile_host::HostError::from),
        cli.set_image_model(None)
            .map_err(amplefile_host::HostError::from),
        cli.set_image_provider_key("openai".into(), Some("unused-test-value".into())),
        cli.change_image_provider_key("openai".into(), None, "missing".into())
            .map(|_| ()),
        cli.computer_control(amplefile_host::ComputerControlAction::Status)
            .map(|_| ())
            .map_err(amplefile_host::HostError::from),
        cli.add_generated_image("example", "example").map(|_| ()),
        cli.generated_image_placement("example", "example")
            .map(|_| ())
            .map_err(amplefile_host::HostError::from),
        cli.harness_tool(
            Uuid::new_v4(),
            Uuid::new_v4(),
            "folder_context".into(),
            serde_json::json!({}),
        )
        .map(|_| ()),
        HostClient::for_harness(&state, &"a".repeat(64))?
            .harness_setup_states()
            .map(|_| ()),
        HostClient::for_harness(&state, &"b".repeat(64))?
            .harness_tool(
                Uuid::new_v4(),
                Uuid::new_v4(),
                "folder_context".into(),
                serde_json::json!({}),
            )
            .map(|_| ()),
        cli.harness_setup_states().map(|_| ()),
        cli.harness_setup(
            amplefile_engine::Harness::Codex,
            amplefile_engine::SetupRequest::Install,
        )
        .map(|_| ())
        .map_err(amplefile_host::HostError::from),
        cli.harness_setup(
            amplefile_engine::Harness::Antigravity,
            amplefile_engine::SetupRequest::SubmitCode {
                id: Uuid::new_v4(),
                code: "synthetic-unused-code".into(),
            },
        )
        .map(|_| ())
        .map_err(amplefile_host::HostError::from),
    ] {
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }
    let settings = state.join("requests/settings.json");
    let before: Value = serde_json::from_slice(&fs::read(&settings)?)?;
    assert_eq!(
        window.continuation_settings()?["continuationsEnabled"],
        true
    );
    for enabled in [false, true] {
        let id = Uuid::new_v4();
        window.management(
            id,
            amplefile_host::ManagementAct::SetContinuations { enabled },
            Surface::MainWindow,
        )?;
        assert_eq!(
            window.continuation_settings()?["continuationsEnabled"],
            enabled
        );
        let stored: Value = serde_json::from_slice(&fs::read(&settings)?)?;
        assert_eq!(stored["lastPurgeAt"], before["lastPurgeAt"]);
        assert_eq!(stored["version"], 1);
        assert_eq!(
            window.receipt(Uuid::new_v4(), id)?["receipt"]["command"],
            "requests.continuations"
        );
    }
    let receipt = Uuid::new_v4();
    let registration = cli.register(receipt, &folder, Surface::Cli)?;
    let id = registration["id"].as_str().unwrap();
    assert_eq!(
        cli.register(receipt, &folder, Surface::Cli)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(
        cli.window_action(WindowAction::ListTrash)
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        cli.shutdown().unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        cli.list(None).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        cli.register(Uuid::new_v4(), &folder, Surface::MainWindow)
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    act(
        &cli,
        id,
        FolderAct::Create {
            path: "hello.txt".into(),
            directory: false,
        },
    )?;
    fs::write(folder.join("hello.txt"), b"first bytes\n")?;
    act(
        &cli,
        id,
        FolderAct::History(HistoryAct::Save(Some("Original".into()))),
    )?;
    let versions = act(
        &cli,
        id,
        FolderAct::History(HistoryAct::Versions {
            path: "hello.txt".into(),
            page: Page::default(),
        }),
    )?;
    let hash = versions["versions"][0]["hashSha256"].as_str().unwrap();
    fs::write(folder.join("hello.txt"), b"second bytes\n")?;
    let restored = act(
        &cli,
        id,
        FolderAct::History(HistoryAct::RestoreFile {
            path: "hello.txt".into(),
            version: hash.into(),
        }),
    )?;
    assert!(restored["safetyCheckpointId"].is_string());
    assert_eq!(fs::read(folder.join("hello.txt"))?, b"first bytes\n");
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    let (mut session, window2, cli2) = start(&state, &home, &data)?;
    assert_eq!(
        cli.receipt(Uuid::new_v4(), receipt).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        window.list(None).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(cli2.receipt(Uuid::new_v4(), receipt)?["state"], "ok");
    let pages = act(
        &cli2,
        id,
        FolderAct::History(HistoryAct::List(Page {
            limit: Some(1),
            cursor: None,
        })),
    )?;
    assert_eq!(pages["checkpoints"].as_array().unwrap().len(), 1);
    let cursor = pages["nextCursor"].as_str().unwrap();
    let changed = act(
        &cli2,
        id,
        FolderAct::History(HistoryAct::List(Page {
            limit: Some(1),
            cursor: Some(format!("{cursor}x")),
        })),
    )
    .unwrap_err();
    assert_eq!(changed.kind(), io::ErrorKind::WouldBlock);
    window2.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}
#[cfg(target_os = "linux")]
#[test]
fn put_back_preserves_the_new_occupant_and_uses_the_released_copy_name() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let home = scratch.path().join("home");
    let plain = home.join("ordinary");
    let data = scratch.path().join("xdg-data");
    let state = scratch.path().join("state");
    fs::create_dir_all(&plain)?;
    let (mut session, window, _) = start(&state, &home, &data)?;
    let path = plain.join("original");
    fs::write(&path, b"from the system Trash")?;
    let response = window.window_action(WindowAction::Trash {
        paths: vec![path.clone()],
    })?;
    assert_eq!(response["trashed"][0], serde_json::json!(path));
    assert!(!path.exists());
    assert!(data.join("Trash/info/original.trashinfo").is_file());
    let list = window.window_action(WindowAction::ListTrash)?;
    let item = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["originalPath"] == serde_json::json!(path))
        .unwrap();
    let id = item["id"].as_str().unwrap();
    fs::write(&path, b"new occupant")?;
    let placed = window.window_action(WindowAction::PutBack { id: id.into() })?;
    assert_eq!(placed["renamed"], true);
    assert_eq!(
        placed["path"],
        serde_json::json!(plain.join("original copy"))
    );
    assert_eq!(fs::read(&path)?, b"new occupant");
    assert_eq!(
        fs::read(plain.join("original copy"))?,
        b"from the system Trash"
    );
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn move_to_trash_accepts_a_legacy_home_trash_with_readable_directories() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let scratch = tempfile::tempdir()?;
    let home = scratch.path().join("home");
    let data = scratch.path().join("xdg-data");
    let state = scratch.path().join("state");
    let files = data.join("Trash/files");
    let info = data.join("Trash/info");
    fs::create_dir_all(&files)?;
    fs::create_dir_all(&info)?;
    for path in [data.join("Trash"), files.clone(), info.clone()] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    fs::create_dir(&home)?;
    let source = home.join("report.txt");
    fs::write(&source, b"recoverable bytes")?;
    let (mut session, window, _) = start(&state, &home, &data)?;
    window.window_action(WindowAction::Trash {
        paths: vec![source.clone()],
    })?;
    assert!(!source.exists());
    assert_eq!(fs::read(files.join("report.txt"))?, b"recoverable bytes");
    assert!(info.join("report.txt.trashinfo").is_file());

    fs::set_permissions(&files, fs::Permissions::from_mode(0o777))?;
    fs::write(&source, b"keep original")?;
    let refused = window.window_action(WindowAction::Trash {
        paths: vec![source.clone()],
    });
    assert!(refused.is_err());
    assert_eq!(fs::read(&source)?, b"keep original");
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn system_trash_connected_put_back_records_the_first_recreated_parent() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let home = scratch.path().join("home");
    let data = scratch.path().join("xdg-data");
    let state = scratch.path().join("state");
    let folder = home.join("working");
    let old_parent = folder.join("archive/notes");
    fs::create_dir_all(&old_parent)?;
    let (mut session, window, _) = start(&state, &home, &data)?;
    let source = old_parent.join("note.txt");
    fs::write(&source, b"ordinary source")?;
    window.window_action(WindowAction::Trash {
        paths: vec![source.clone()],
    })?;
    let items = window.window_action(WindowAction::ListTrash)?;
    let id = items["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["originalPath"] == serde_json::json!(source))
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    fs::remove_dir(&old_parent)?;
    fs::remove_dir(folder.join("archive"))?;
    let connected = amplefile_core::Registry::connect(&state, &folder)?;
    let placed = window.window_action(WindowAction::PutBack { id })?;
    assert_eq!(fs::read(&source)?, b"ordinary source");
    assert_eq!(
        placed["recreatedFolders"],
        serde_json::json!([folder.join("archive"), old_parent])
    );
    assert_eq!(placed["restorePoint"]["connectedFolderId"], connected.id);
    let checkpoint = placed["restorePoint"]["checkpointId"].as_str().unwrap();
    let info = amplefile_core::list_checkpoints(&state, &connected.root)?;
    assert!(
        info.iter()
            .any(|r| r.checkpoint_id == checkpoint && r.reason == "pre_put_back")
    );
    amplefile_core::restore_checkpoint(&state, &connected, checkpoint)?;
    assert!(!folder.join("archive").exists());
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}

#[test]
fn desktop_import_refuses_unsupported_presets_without_changing_appearance() -> io::Result<()> {
    use amplefile_host::AppearanceAct;
    #[cfg(not(target_os = "macos"))]
    use rustix::fs::{CWD, Mode, mkfifoat};
    use serde_json::json;

    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("profile");
    let folder = dir.path().join("Files");
    fs::create_dir_all(&folder)?;
    let (_session, desktop, _) = start(&profile, dir.path(), &dir.path().join("data"))?;
    let record = desktop.register(Uuid::new_v4(), &folder, Surface::MainWindow)?;
    let id = record["id"].as_str().unwrap();
    let import = |path: &Path| {
        desktop.act(
            Uuid::new_v4(),
            id,
            FolderAct::Appearance(AppearanceAct::Import(path.to_owned())),
            Surface::MainWindow,
        )
    };
    let base = json!({
        "kind": "amplefile.connected-folder-appearance",
        "version": 1,
        "name": "Release Appearance",
        "customization": { "iconName": "archive-restore" },
    });
    let proposal = dir.path().join("appearance-without-an-extension");
    fs::write(&proposal, serde_json::to_vec(&base)?)?;
    import(&proposal)?;
    let before = amplefile_core::read_appearance(&profile, id)?;
    assert_eq!(before["iconName"], "archive-restore");

    let symlink = dir.path().join("link");
    std::os::unix::fs::symlink(&proposal, &symlink)?;
    let fifo = dir.path().join("fifo");
    #[cfg(target_os = "macos")]
    assert!(
        Command::new("/usr/bin/mkfifo")
            .args(["-m", "600"])
            .arg(&fifo)
            .status()?
            .success()
    );
    #[cfg(not(target_os = "macos"))]
    mkfifoat(CWD, &fifo, Mode::RUSR | Mode::WUSR)?;
    let big = dir.path().join("too-large");
    fs::File::create(&big)?.set_len(850_001)?;

    let mut refusals = vec![
        ("oversized", big, "Appearance proposal is too large."),
        ("symlink", symlink, "Choose a regular file."),
        ("FIFO", fifo, "Choose a regular file."),
    ];
    for (label, field, replacement, message) in [
        (
            "wrong kind",
            "kind",
            json!("other"),
            "This appearance proposal uses an unsupported format.",
        ),
        (
            "wrong version",
            "version",
            json!(2),
            "This appearance proposal uses an unsupported format.",
        ),
        (
            "missing name",
            "name",
            Value::Null,
            "An appearance proposal name is required.",
        ),
        (
            "unknown icon",
            "customization",
            json!({"iconName": "invented-symbol"}),
            "The proposal does not contain a supported appearance.",
        ),
    ] {
        let file = dir.path().join(label);
        let mut data = base.clone();
        if replacement.is_null() {
            data.as_object_mut().unwrap().remove(field);
        } else {
            data[field] = replacement;
        }
        fs::write(&file, serde_json::to_vec(&data)?)?;
        refusals.push((label, file, message));
    }
    for (label, file, expected) in refusals {
        let error = import(&file).expect_err(label);
        assert!(error.to_string().contains(expected), "{label}: {error}");
        assert_eq!(
            amplefile_core::read_appearance(&profile, id)?,
            before,
            "{label}"
        );
    }
    let mut mixed = base;
    mixed["customization"] = json!({"iconName":"invented-symbol","color":"#388ea5"});
    fs::write(&proposal, serde_json::to_vec(&mixed)?)?;
    import(&proposal)?;
    let applied = amplefile_core::read_appearance(&profile, id)?;
    assert!(applied["iconName"].is_null());
    assert_eq!(applied["primary"]["referenceHex"], "#388ea5");
    Ok(())
}

#[test]
fn appearance_and_setup_share_the_native_session_and_keep_undo() -> io::Result<()> {
    use amplefile_host::{AppearanceAct, ManagementAct};
    let dir = tempfile::tempdir()?;
    let profile = dir.path().join("profile");
    let home = dir.path().join("home");
    let folder = home.join("Test Folder");
    fs::create_dir_all(&folder)?;
    let (_session, window, cli) = start(&profile, &home, &home.join("xdg"))?;
    let f = cli.register(Uuid::new_v4(), &folder, Surface::Cli)?;
    let id = f["id"].as_str().unwrap();
    let edit = |action| act(&cli, id, FolderAct::Appearance(action));
    let set = edit(AppearanceAct::Apply {
        proposal: None,
        color: Some("#E45475".into()),
        icon: Some("notebook".into()),
        banner_image: None,
    })?;
    assert_eq!(set["applied"], true);
    let appearance = amplefile_core::read_appearance(&profile, id)?;
    assert_eq!(appearance["primary"]["referenceHex"], "#e45475");
    assert_eq!(
        set["appearanceRef"],
        serde_json::json!(amplefile_core::appearance_ref(&appearance))
    );
    assert_eq!(
        edit(AppearanceAct::Reset)?["priorAppearanceRef"],
        set["appearanceRef"]
    );
    assert_eq!(
        edit(AppearanceAct::Undo)?["restoredAppearanceRef"],
        set["appearanceRef"]
    );
    let proposal = dir.path().join("proposal.json");
    fs::write(&proposal,br#"{"kind":"amplefile.connected-folder-appearance","version":1,"name":"Wrong target","target":{"connectedFolderId":"different"},"customization":{"iconName":"star"}}"#)?;
    assert!(
        edit(AppearanceAct::Apply {
            proposal: Some(proposal.clone()),
            color: None,
            icon: None,
            banner_image: None
        })
        .is_err()
    );
    assert_eq!(amplefile_core::read_appearance(&profile, id)?, appearance);
    let import = |path| {
        window.act(
            Uuid::new_v4(),
            id,
            FolderAct::Appearance(AppearanceAct::Import(path)),
            Surface::MainWindow,
        )
    };
    assert!(import(proposal.clone())?["applied"] == true);
    assert_eq!(
        amplefile_core::read_appearance(&profile, id)?["iconName"],
        "star"
    );
    assert!(edit(AppearanceAct::Undo)?["restored"] == true);
    assert_eq!(amplefile_core::read_appearance(&profile, id)?, appearance);
    fs::write(&proposal, br#"{"kind":"amplefile.connected-folder-appearance","version":1,"name":"Empty","customization":{"css":"invalid"}}"#)?;
    let error = import(proposal.clone()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("The appearance proposal is empty.")
    );
    assert_eq!(amplefile_core::read_appearance(&profile, id)?, appearance);
    assert_eq!(
        cli.management(
            Uuid::new_v4(),
            ManagementAct::InstallCommandLine { targets: vec![] },
            Surface::Cli
        )
        .unwrap_err()
        .kind(),
        io::ErrorKind::PermissionDenied
    );
    let choices = window.management(
        Uuid::new_v4(),
        ManagementAct::FolderAutomationSuggestions { folder: id.into() },
        Surface::MainWindow,
    )?;
    assert_eq!(choices["suggestions"].as_array().unwrap().len(), 4);
    assert!(
        choices["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["enabled"] == false)
    );
    for template in choices["suggestions"].as_array().unwrap() {
        let template_id = template["templateId"].as_str().unwrap();
        let automation_id = template["automationId"].as_str().unwrap();
        window.management(
            Uuid::new_v4(),
            ManagementAct::SetTemplateEnabled {
                folder: id.into(),
                template: template_id.into(),
                enabled: true,
            },
            Surface::MainWindow,
        )?;
        let saved = cli.management(
            Uuid::new_v4(),
            ManagementAct::ShowAutomation {
                id: automation_id.into(),
            },
            Surface::Cli,
        )?;
        assert_eq!(saved["automation"]["health"], "enabled");
        let refused = cli
            .management(
                Uuid::new_v4(),
                ManagementAct::DeleteAutomation {
                    id: automation_id.into(),
                },
                Surface::Cli,
            )
            .unwrap_err();
        assert!(refused.to_string().contains("Disable"));
        window.management(
            Uuid::new_v4(),
            ManagementAct::SetTemplateEnabled {
                folder: id.into(),
                template: template_id.into(),
                enabled: false,
            },
            Surface::MainWindow,
        )?;
        let deleted = Uuid::new_v4();
        cli.management(
            deleted,
            ManagementAct::DeleteAutomation {
                id: automation_id.into(),
            },
            Surface::Cli,
        )?;
        assert!(
            cli.management(
                Uuid::new_v4(),
                ManagementAct::ShowAutomation {
                    id: automation_id.into()
                },
                Surface::Cli
            )
            .is_err()
        );
        cli.management(
            Uuid::new_v4(),
            ManagementAct::RestoreAutomation {
                deleted_by: deleted,
            },
            Surface::Cli,
        )?;
        let restored = cli.management(
            Uuid::new_v4(),
            ManagementAct::ShowAutomation {
                id: automation_id.into(),
            },
            Surface::Cli,
        )?;
        assert_eq!(restored["automation"]["health"], "disabled");
    }
    window.management(
        Uuid::new_v4(),
        ManagementAct::SetRetention { days: 47 },
        Surface::MainWindow,
    )?;
    let listing = cli.management(
        Uuid::new_v4(),
        ManagementAct::ListRecentlyDeleted,
        Surface::Cli,
    )?;
    assert_eq!(listing["retentionDays"], 47);
    assert!(
        cli.management(
            Uuid::new_v4(),
            ManagementAct::SetRetention { days: 1 },
            Surface::Cli
        )
        .is_err()
    );
    let chat = act(
        &cli,
        id,
        FolderAct::ChatEdit(amplefile_host::ChatEdit::Create),
    )?;
    let chat = chat["conversation"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        act(
            &cli,
            id,
            FolderAct::ChatEdit(amplefile_host::ChatEdit::Rename {
                chat: chat.clone(),
                title: "Meeting notes".into()
            })
        )?["priorTitle"],
        "New Chat"
    );
    assert!(
        act(
            &cli,
            id,
            FolderAct::ChatEdit(amplefile_host::ChatEdit::Archive(chat.clone()))
        )?["conversation"]["archivedAt"]
            .is_string()
    );
    assert!(
        act(
            &cli,
            id,
            FolderAct::ChatEdit(amplefile_host::ChatEdit::Resume(chat))
        )?["conversation"]["archivedAt"]
            .is_null()
    );
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn window_pins_conflict_choices_and_trash_deletion() -> io::Result<()> {
    use serde_json::json;
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let data = home.join("xdg");
    let state = tmp.path().join("state");
    let from = home.join("from");
    let to = home.join("to");
    fs::create_dir_all(&from)?;
    fs::create_dir_all(&to)?;
    let input = from.join("notes");
    let output = to.join("notes");
    let neighbor = to.join("neighbor");
    fs::write(&input, b"chosen")?;
    fs::write(&output, b"prior")?;
    fs::write(&neighbor, b"leave me")?;
    let (mut child, win, cli) = start(&state, &home, &data)?;
    let review = || {
        win.window_action(WindowAction::ReviewTransfer {
            sources: vec![input.clone()],
            destination: to.clone(),
            cut: false,
        })
    };
    let replace = |v: &Value| WindowAction::ResolveTransfer {
        sources: vec![input.clone()],
        destination: to.clone(),
        cut: false,
        token: v["token"].as_str().unwrap().into(),
        policy: json!({"apply":"replace"}),
    };
    let first = review()?;
    assert_eq!(first["conflicts"][0]["name"], "notes");
    fs::write(&output, b"another occupant")?;
    assert!(win.window_action(replace(&first)).is_err());
    assert_eq!(fs::read(&output)?, b"another occupant");
    let fresh = review()?;
    assert_eq!(
        cli.window_action(replace(&fresh)).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    let applied = win.window_action(replace(&fresh))?;
    assert_eq!(applied["partial"], false);
    assert_eq!(fs::read(&output)?, b"chosen");
    assert_eq!(fs::read(&input)?, b"chosen");
    let trash = win.window_action(WindowAction::ListTrash)?;
    let item = &trash["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["originalPath"] == json!(output))
        .unwrap()["id"];
    let id = item.as_str().unwrap().to_string();
    let orphan = data.join("Trash/files/orphan");
    fs::create_dir_all(&orphan)?;
    symlink(&neighbor, orphan.join("link"))?;
    let list = win.window_action(WindowAction::ListTrash)?;
    let orphan_id = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "orphan")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deleted = win.window_action(WindowAction::DeleteTrashItems {
        ids: vec![orphan_id],
    })?;
    assert_eq!(deleted["removed"].as_array().unwrap().len(), 1);
    assert!(!orphan.exists());
    assert_eq!(fs::read(&neighbor)?, b"leave me");
    fs::rename(&output, to.join("current"))?;
    win.window_action(WindowAction::PutBack { id })?;
    assert_eq!(fs::read(output)?, b"another occupant");
    win.shutdown()?;
    assert!(child.child.wait()?.success());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn trash_stop_preserves_the_unfinished_items_and_reports_the_partial_result() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("profile");
    let home = temp.path().join("home");
    let data = home.join("data");
    let files = data.join("Trash/files");
    fs::create_dir_all(&files)?;
    fs::create_dir_all(data.join("Trash/info"))?;
    // A directory takes long enough to observe the second item through IPC.
    // Explicit selection means this test can only delete its own three items.
    let prefix = Uuid::new_v4().to_string();
    let names = ["first", "second", "last"].map(|suffix| format!("{prefix}-{suffix}"));
    fs::write(files.join(&names[0]), "first")?;
    let directory = files.join(&names[1]);
    fs::create_dir(&directory)?;
    for index in 0..2048 {
        fs::write(directory.join(index.to_string()), [])?;
    }
    fs::write(files.join(&names[2]), "keep me")?;
    let (mut session, window, cli) = start(&profile, &home, &data)?;
    let list: amplefile_platform::system_trash::Listing =
        serde_json::from_value(window.window_action(WindowAction::ListTrash)?)?;
    let ids = names
        .iter()
        .map(|name| {
            list.items
                .iter()
                .find(|row| &row.name == name)
                .unwrap()
                .id
                .clone()
        })
        .collect::<Vec<_>>();
    let id = Uuid::new_v4();
    let selected = ids.clone();
    let result = thread::scope(|scope| -> io::Result<Value> {
        let client = HostClient::connect(&profile)?;
        let task = scope.spawn(move || {
            client.window_action_with_id(id, WindowAction::DeleteTrashItems { ids: selected })
        });
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until && !task.is_finished() {
            if let Some(status) = window.file_operation_status(id)?
                && status.current.as_deref() == Some(&names[1])
            {
                assert_eq!(status.stage, "removing");
                assert_eq!((status.items_done, status.total_items), (1, Some(3)));
                assert_eq!(
                    window.window_action(WindowAction::StopOperation { operation: id })?["stopping"],
                    true
                );
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        task.join().unwrap()
    })?;
    assert_eq!(result["cancelled"], true);
    assert_eq!(result["removed"], serde_json::json!(&ids[..2]));
    assert_eq!(result["notDone"], serde_json::json!(&ids[2..]));
    assert_eq!(fs::read(files.join(&names[2]))?, b"keep me");
    assert!(!directory.exists() && !files.join(&names[0]).exists());
    assert!(window.file_operation_status(id)?.is_none());
    assert_eq!(cli.receipt(Uuid::new_v4(), id)?["state"], "not_found");
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}

#[test]
fn transfer_stop_during_publication_keeps_the_move_and_settles_its_receipt() -> io::Result<()> {
    use rustix::fs::{FlockOperation, flock};

    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("profile");
    let home = temp.path().join("home");
    let source_dir = home.join("Source");
    let destination = home.join("Destination");
    fs::create_dir_all(&source_dir)?;
    fs::create_dir_all(&destination)?;
    let source = source_dir.join("notes");
    let target = destination.join("notes");
    fs::write(&source, "incoming")?;
    fs::write(&target, "original")?;
    let folder = amplefile_core::Registry::connect(&profile, &destination)?;
    amplefile_core::save_checkpoint(&profile, &folder, Some("Before replacement"))?;
    let (mut session, window, cli) = start(&profile, &home, &home.join("data"))?;
    let review = window.window_action(WindowAction::ReviewTransfer {
        sources: vec![source.clone()],
        destination: destination.clone(),
        cut: true,
    })?;
    let action = WindowAction::ResolveTransfer {
        sources: vec![source.clone()],
        destination: destination.clone(),
        cut: true,
        token: review["token"].as_str().expect("review token").into(),
        policy: json!({"apply":"replace"}),
    };

    // The destination History lock holds the replacement after staging while
    // the incoming move and prior occupant are both still recoverable.
    let history = fs::read_dir(profile.join("state/connected-folders"))?
        .next()
        .expect("destination folder state")?
        .path()
        .join("history");
    let held = fs::File::open(history)?;
    flock(&held, FlockOperation::LockExclusive)?;
    let id = Uuid::new_v4();
    let result = thread::scope(|scope| -> io::Result<(Value, Value)> {
        let job = scope.spawn(|| window.window_action_with_id(id, action));
        let observed = (|| -> io::Result<_> {
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline && !job.is_finished() {
                if let Some(status) = window.file_operation_status(id)?
                    && status.stage == "finishing"
                {
                    let rows = fs::read_to_string(profile.join("cli/receipts/act.jsonl"))?;
                    let accepted: Value = rows
                        .lines()
                        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                        .find(|row| row["command"] == "files.move" && row["outcome"] == "accepted")
                        .expect("per-item departure receipt");
                    let staged = !source.exists() && fs::read(&target)? == b"original";
                    let stop =
                        window.window_action(WindowAction::StopOperation { operation: id })?;
                    return Ok((staged, status.items_done, accepted, stop));
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(io::Error::other(
                "Move did not reach replacement publication",
            ))
        })();
        drop(held);
        let (staged, done, accepted, stop) = observed?;
        assert!(staged);
        assert_eq!(done, 1);
        assert_eq!(accepted["outcome"], "accepted");
        assert_eq!(stop["stopping"], false);
        Ok((job.join().expect("move thread panicked")?, accepted))
    })?;
    let (result, accepted) = result;
    assert_eq!(result["partial"], false);
    assert!(result["failed"].is_null() && result["stopped"].is_null());
    assert_eq!(result["moves"], json!([{"from":source,"to":target}]));
    assert_eq!(result["restorePoints"][0]["connectedFolderId"], folder.id);
    assert!(!source.exists());
    assert_eq!(fs::read(&target)?, b"incoming");
    assert!(
        fs::read_dir(profile.join("native-transfer-recovery"))?
            .next()
            .is_none()
    );
    assert_eq!(cli.receipt(Uuid::new_v4(), id)?["state"], "not_found");
    let receipt = cli.receipt(Uuid::new_v4(), accepted["requestId"].as_str().unwrap())?;
    assert_eq!(receipt["command"], "files.move");
    assert_eq!(receipt["state"], "ok");
    let replaced = result["replaced"][0]["receiptId"].as_str().unwrap();
    let deletion = cli.receipt(Uuid::new_v4(), replaced)?;
    assert_eq!(deletion["command"], "files.delete");
    assert_eq!(deletion["receipt"]["connectedFolderId"], folder.id);
    assert!(window.file_operation_status(id)?.is_none());
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}

#[test]
fn receipt_lookup_normalizes_a_target_sent_directly_to_the_host() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let home = temp.path().join("home");
    let folder = home.join("Notes");
    fs::create_dir_all(&folder)?;
    let (_session, window, cli) = start(&state, &home, &home.join("data"))?;
    let receipt = Uuid::new_v4();
    window.register(receipt, &folder, Surface::MainWindow)?;
    let saved = cli.receipt(Uuid::new_v4(), receipt)?;
    assert_eq!(saved["requestId"], receipt.to_string());
    assert_eq!(saved["command"], "connected-folders.register");
    assert_eq!(saved["state"], "ok");
    let mixed_case = format!("  {}  ", receipt.to_string().to_ascii_uppercase());
    assert_eq!(cli.receipt(Uuid::new_v4(), mixed_case)?, saved);
    for invalid_target in [
        "00000000-0000-0000-0000-000000000000",
        "01010101-0101-4101-7101-010101010101",
        "01010101-0101-9101-8101-010101010101",
    ] {
        assert!(
            cli.receipt(Uuid::new_v4(), invalid_target).is_err(),
            "{invalid_target}"
        );
    }
    window.shutdown()?;
    Ok(())
}

#[test]
fn window_archives_are_cancellable_while_streaming() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let home = temp.path().join("home");
    let data = home.join("xdg");
    let doc = home.join("work");
    fs::create_dir_all(&doc)?;
    let (_session, window, cli) = start(&state, &home, &data)?;
    let file = doc.join("note.md");
    fs::write(&file, "portable")?;
    let copied = window.window_action(WindowAction::Compress {
        paths: vec![file.clone()],
    })?;
    let archive = doc.join("note.md.zip");
    assert_eq!(copied["path"], archive.to_str().unwrap());
    assert!(copied.get("receiptId").is_none());
    let review = window.window_action(WindowAction::ReviewExtract {
        path: archive.clone(),
    })?;
    let answer = window.window_action(WindowAction::Extract {
        path: archive,
        token: review["token"].as_str().unwrap().into(),
        policy: serde_json::json!({}),
    })?;
    assert_eq!(fs::read(doc.join("note copy.md"))?, b"portable");
    assert!(answer["failed"].is_null());
    let large = doc.join("large.bin");
    fs::File::create(&large)?.set_len(128 * 1024 * 1024)?;
    let id = Uuid::new_v4();
    thread::scope(|scope| -> io::Result<()> {
        let job = scope.spawn(|| {
            window.window_action_with_id(id, WindowAction::Compress { paths: vec![large] })
        });
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until {
            if window
                .file_operation_status(id)?
                .is_some_and(|s| s.bytes_done > 0)
            {
                let result = window.window_action(WindowAction::StopOperation { operation: id })?;
                assert_eq!(result["stopping"], true);
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(job.join().unwrap()?["cancelled"], true);
        Ok(())
    })?;
    assert!(!doc.join("large.bin.zip").exists());
    assert!(cli.file_operation_status(id).is_err());
    Ok(())
}

#[test]
fn window_search_settings_write_the_released_marker_and_resume_its_index() -> io::Result<()> {
    let t = tempfile::tempdir()?;
    let state = t.path().join("state");
    let home = t.path().join("home");
    let folder = home.join("work");
    fs::create_dir_all(&folder)?;
    let (_s, window, cli) = start(&state, &home, &home.join("xdg"))?;
    let registered = window.register(Uuid::new_v4(), &folder, Surface::MainWindow)?;
    let id = registered["connectedFolder"]["id"]
        .as_str()
        .or_else(|| registered["id"].as_str())
        .unwrap();
    let config = window.window_action(WindowAction::ConfigureSmartSearch {
        folder: id.into(),
        mode: Some(amplefile_core::SmartSearchMode::On),
        pictures: Some(false),
    })?;
    assert_eq!(config["pictures"], false);
    assert_eq!(config["mode"], "on");
    let stopped = window.window_action(WindowAction::SetSmartSearchMaster { enabled: false })?;
    assert_eq!(stopped["enabled"], false);
    assert!(state.join("search-index-off").exists());
    assert!(
        cli.window_action(WindowAction::SetSmartSearchMaster { enabled: true })
            .is_err()
    );
    let resumed = window.window_action(WindowAction::SetSmartSearchMaster { enabled: true })?;
    assert_eq!(resumed["enabled"], true);
    assert!(!state.join("search-index-off").exists());
    let info = amplefile_core::smart_search_status(
        &state,
        amplefile_core::Registry::load(&state)?.select(id)?,
    )?;
    assert!(info.enabled && !info.pictures);
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn grouping_siblings_is_one_window_change_with_undo_and_redo() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let state = tmp.path().join("state");
    let plain = home.join("standard");
    let connected = home.join("connected");
    for path in [&plain, &connected] {
        fs::create_dir_all(path.join("Subfolder"))?;
        fs::write(path.join("first.txt"), "first")?;
        fs::write(path.join("Subfolder/second.txt"), "second")?;
    }
    let (_engine, win, _) = start(&state, &home, &home.join("xdg"))?;
    win.register(Uuid::new_v4(), &connected, Surface::MainWindow)?;
    let reverse = |result: &Value| {
        let token = result["fileUndo"]["token"]
            .as_str()
            .unwrap_or_else(|| panic!("Missing inverse: {result}"));
        win.window_action(WindowAction::ReverseFileChange {
            token: Uuid::parse_str(token).unwrap(),
        })
    };
    for parent in [&plain, &connected] {
        let paths = vec![parent.join("first.txt"), parent.join("Subfolder")];
        let request = WindowAction::NewFolderWithSelection {
            paths: paths.clone(),
        };
        let group = parent.join("New Folder With Items");
        assert!(
            win.window_action(WindowAction::NewFolderWithSelection {
                paths: vec![paths[0].clone(), parent.join("Subfolder/second.txt")],
            })
            .is_err()
        );
        assert!(!group.exists());
        fs::create_dir(&group)?;
        assert!(win.window_action(request.clone()).is_err());
        assert!(paths.iter().all(|path| path.exists()));
        fs::remove_dir(&group)?;
        let id = Uuid::new_v4();
        let created = win.window_action_with_id(id, request.clone())?;
        assert!(created.get("receiptId").is_none());
        assert_eq!(created["path"], serde_json::json!(group));
        assert_eq!(created["moves"].as_array().unwrap().len(), 2);
        assert_eq!(
            win.window_action_with_id(id, request).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(paths.iter().all(|path| !path.exists()));
        assert_eq!(fs::read_to_string(group.join("first.txt"))?, "first");
        assert_eq!(
            fs::read_to_string(group.join("Subfolder/second.txt"))?,
            "second"
        );
        let undone = reverse(&created)?;
        assert!(!group.exists());
        assert_eq!(fs::read_to_string(paths[0].as_path())?, "first");
        assert_eq!(fs::read_to_string(paths[1].join("second.txt"))?, "second");
        let redone = reverse(&undone)?;
        assert!(paths.iter().all(|path| !path.exists()));
        assert_eq!(
            fs::read_to_string(group.join("Subfolder/second.txt"))?,
            "second"
        );
        fs::write(group.join("later.txt"), "keep")?;
        let partial = reverse(&redone)?;
        assert_eq!(partial["partial"], true);
        assert_eq!(fs::read_to_string(group.join("later.txt"))?, "keep");
        assert_eq!(fs::read_to_string(paths[0].as_path())?, "first");
    }
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn window_undo_redo_preserves_exact_plain_and_connected_items() -> io::Result<()> {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir()?;
    let home = tmp.path().join("home");
    let data = home.join("xdg");
    let state = tmp.path().join("state");
    let plain = home.join("standard");
    let connected = home.join("connected");
    let destination = home.join("other");
    for p in [&plain, &connected, &destination] {
        fs::create_dir_all(p)?;
    }
    let (mut child, win, cli) = start(&state, &home, &data)?;
    let token = |v: &Value| -> Uuid {
        Uuid::parse_str(
            v["fileUndo"]["token"]
                .as_str()
                .unwrap_or_else(|| panic!("Missing inverse: {v}")),
        )
        .unwrap()
    };
    let reverse =
        |v: &Value| win.window_action(WindowAction::ReverseFileChange { token: token(v) });
    let make = |root: &Path, name: &str| {
        win.window_action(WindowAction::Create {
            parent: root.into(),
            name: name.into(),
            directory: false,
        })
    };
    let register = |root: &Path| win.register(Uuid::new_v4(), root, Surface::MainWindow);

    let initial = make(&plain, "notes")?;
    assert!(
        cli.window_action(WindowAction::ReverseFileChange {
            token: token(&initial)
        })
        .is_err()
    );
    let absent = reverse(&initial)?;
    assert!(!plain.join("notes").exists());
    assert!(reverse(&initial).is_err());
    let again = reverse(&absent)?;
    assert!(plain.join("notes").is_file());
    fs::write(plain.join("notes"), b"subsequent user edit")?;
    assert!(reverse(&again).is_err());
    assert_eq!(fs::read(plain.join("notes"))?, b"subsequent user edit");

    let prior = plain.join("notes");
    let renamed = plain.join("named");
    let rename = win.window_action(WindowAction::Rename {
        path: prior.clone(),
        name: "named".into(),
    })?;
    let redo = reverse(&rename)?;
    assert!(prior.exists());
    assert!(!renamed.exists());
    let _ = reverse(&redo)?;
    assert_eq!(fs::read(&renamed)?, b"subsequent user edit");
    let collision = win.window_action(WindowAction::Rename {
        path: renamed.clone(),
        name: "final".into(),
    })?;
    fs::write(&renamed, b"a new item in the original place")?;
    assert!(reverse(&collision).is_err());
    assert!(plain.join("final").exists());
    assert_eq!(fs::read(&renamed)?, b"a new item in the original place");

    let f = register(&connected)?;
    // Recreating a connected file from its History snapshot changes its inode.
    // Only the host's exact withdrawal and matching restoration can rebind a later Rename.
    let first = make(&connected, "queued")?;
    let second = win.window_action(WindowAction::Rename {
        path: connected.join("queued"),
        name: "queued-done".into(),
    })?;
    let redo_rename = reverse(&second)?;
    let redo_create = reverse(&first)?;
    let re_created = reverse(&redo_create)?;
    let re_named = reverse(&redo_rename)?;
    assert_eq!(fs::read(connected.join("queued-done"))?, b"");
    assert!(!connected.join("queued").exists());
    let external = reverse(&re_named)?;
    let _retired = reverse(&re_created)?;
    fs::write(connected.join("queued"), b"separate replacement")?;
    assert!(reverse(&external).is_err());
    assert_eq!(fs::read(connected.join("queued"))?, b"separate replacement");
    let created = make(&connected, "memo")?;
    let redo = reverse(&created)?;
    assert!(!connected.join("memo").exists());
    let again = reverse(&redo)?;
    assert!(connected.join("memo").exists());
    fs::write(connected.join("memo"), b"personal update")?;
    assert!(reverse(&again).is_err());
    assert_eq!(fs::read(connected.join("memo"))?, b"personal update");
    let trash = win.window_action(WindowAction::Trash {
        paths: vec![connected.join("memo")],
    })?;
    let redo = reverse(&trash)?;
    assert_eq!(fs::read(connected.join("memo"))?, b"personal update");
    reverse(&redo)?;
    assert!(!connected.join("memo").exists());

    let source = connected.join("link");
    symlink(&renamed, &source)?;
    let deleted = win.window_action(WindowAction::Trash {
        paths: vec![source.clone()],
    })?;
    let redo = reverse(&deleted)?;
    assert_eq!(fs::read_link(&source)?, renamed);
    let undo = reverse(&redo)?;
    assert!(!source.exists());
    reverse(&undo)?;
    assert_eq!(fs::read_link(&source)?, renamed);

    let moved = win.window_action(WindowAction::Paste {
        sources: vec![source.clone()],
        destination: destination.clone(),
        cut: true,
    })?;
    let dest = destination.join("link");
    assert_eq!(fs::read_link(&dest)?, renamed);
    let journal = state.join("cli/receipts/act.jsonl");
    let offset = fs::metadata(&journal)?.len() as usize;
    let redo = reverse(&moved)?;
    assert_eq!(fs::read_link(&source)?, renamed);
    assert!(!dest.exists());
    reverse(&redo)?;
    assert_eq!(fs::read_link(&dest)?, renamed);
    assert!(!source.exists());
    let rows: Vec<Value> = fs::read_to_string(journal)?[offset..]
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(
        rows.iter()
            .filter(|row| row["outcome"] == "ok")
            .map(|row| row["command"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["files.move", "files.delete"]
    );
    assert!(
        rows.iter()
            .filter(|row| row["outcome"] == "ok")
            .all(|row| row["checkpointId"].is_string())
    );
    let copy = win.window_action(WindowAction::Paste {
        sources: vec![renamed.clone()],
        destination: destination.clone(),
        cut: false,
    })?;
    let back = reverse(&copy)?;
    assert!(!destination.join("named").exists());
    reverse(&back)?;
    assert_eq!(
        fs::read(destination.join("named"))?,
        b"a new item in the original place"
    );

    // A replacement has two dependent effects: withdraw the new arrival and restore the held original.
    let incoming = plain.join("replace-me");
    let replaced = connected.join("replace-me");
    for previous_was_link in [false, true] {
        fs::write(&incoming, b"new bytes")?;
        if previous_was_link {
            symlink(&renamed, &replaced)?;
        } else {
            fs::write(&replaced, b"older bytes")?;
        }
        let review = win.window_action(WindowAction::ReviewTransfer {
            sources: vec![incoming.clone()],
            destination: connected.clone(),
            cut: false,
        })?;
        let overwrite = win.window_action(WindowAction::ResolveTransfer {
            sources: vec![incoming.clone()],
            destination: connected.clone(),
            cut: false,
            token: review["token"].as_str().unwrap().into(),
            policy: serde_json::json!({"apply":"replace"}),
        })?;
        assert_eq!(fs::read(&replaced)?, b"new bytes");
        let redo = reverse(&overwrite)?;
        assert_ne!(redo["partial"], true, "{redo}");
        if previous_was_link {
            assert_eq!(fs::read_link(&replaced)?, renamed);
        } else {
            assert_eq!(fs::read(&replaced)?, b"older bytes");
        }
        let undo = reverse(&redo)?;
        assert_ne!(undo["partial"], true, "{undo}");
        assert_eq!(fs::read(&replaced)?, b"new bytes");
        fs::remove_file(&replaced)?;
    }
    let saved = act(
        &win,
        f["id"].as_str().unwrap(),
        FolderAct::History(HistoryAct::Save(Some("Before revisions".into()))),
    )?;
    fs::write(connected.join("post.txt"), b"later bytes")?;
    let hist = win.window_action(WindowAction::RestoreHistory {
        folder: f["id"].as_str().unwrap().into(),
        version: saved["checkpoint"]["checkpointId"].as_str().unwrap().into(),
        path: None,
    })?;
    assert!(!connected.join("post.txt").exists());
    let redo = reverse(&hist)?;
    assert_eq!(fs::read(connected.join("post.txt"))?, b"later bytes");
    fs::write(
        connected.join("someone-elses-work.md"),
        b"independent edits",
    )?;
    assert!(reverse(&redo).is_err());
    assert_eq!(
        fs::read(connected.join("someone-elses-work.md"))?,
        b"independent edits"
    );
    // The other item in a multi-move can still be put back if one landing
    // was replaced. The reverse token describes only the successful part.
    let old = plain.join("missing-parents/level");
    fs::create_dir_all(&old)?;
    let a = old.join("one");
    let b = old.join("two");
    fs::write(&a, b"one")?;
    fs::write(&b, b"two")?;
    let multi = win.window_action(WindowAction::Paste {
        sources: vec![a.clone(), b.clone()],
        destination: destination.clone(),
        cut: true,
    })?;
    fs::remove_dir(&old)?;
    fs::remove_dir(old.parent().unwrap())?;
    let redo = reverse(&multi)?;
    assert_ne!(redo["partial"], true, "{redo}");
    assert_eq!(fs::read(&a)?, b"one");
    assert_eq!(fs::read(&b)?, b"two");
    let undone_again = reverse(&redo)?;
    fs::rename(destination.join("two"), destination.join("old-two"))?;
    fs::write(destination.join("two"), b"different occupant")?;
    let partial = reverse(&undone_again)?;
    assert_eq!(partial["partial"], true);
    assert_eq!(partial["completed"], 1);
    assert_eq!(fs::read(&a)?, b"one");
    assert!(!b.exists());
    assert_eq!(fs::read(destination.join("two"))?, b"different occupant");
    reverse(&partial)?;
    assert!(!a.exists());

    let sub = plain.join("guarded-parent");
    fs::create_dir(&sub)?;
    let file = sub.join("third");
    fs::write(&file, b"unmoved")?;
    let move_again = win.window_action(WindowAction::Paste {
        sources: vec![file],
        destination: destination.clone(),
        cut: true,
    })?;
    fs::remove_dir(&sub)?;
    symlink(&connected, &sub)?;
    assert!(reverse(&move_again).is_err());
    assert!(!connected.join("third").exists());
    assert_eq!(fs::read(destination.join("third"))?, b"unmoved");

    // Merge moves retain the preexisting destination folder and its unrelated files.
    let merged_source = plain.join("library");
    let merged_target = connected.join("library");
    fs::create_dir(&merged_source)?;
    fs::create_dir(&merged_target)?;
    fs::write(merged_source.join("arrived"), b"theirs")?;
    fs::write(merged_target.join("stayed"), b"mine")?;
    let review = win.window_action(WindowAction::ReviewTransfer {
        sources: vec![merged_source.clone()],
        destination: connected.clone(),
        cut: true,
    })?;
    let combined = win.window_action(WindowAction::ResolveTransfer {
        sources: vec![merged_source.clone()],
        destination: connected.clone(),
        cut: true,
        token: review["token"].as_str().unwrap().into(),
        policy: serde_json::json!({"apply":"merge"}),
    })?;
    assert!(merged_target.join("arrived").is_file());
    let redo = reverse(&combined)?;
    assert_eq!(fs::read(merged_source.join("arrived"))?, b"theirs");
    assert_eq!(fs::read(merged_target.join("stayed"))?, b"mine");
    reverse(&redo)?;
    assert_eq!(fs::read(merged_target.join("arrived"))?, b"theirs");
    let future = make(&plain, "ownership")?;
    register(&plain)?;
    assert!(reverse(&future).is_err());
    assert!(plain.join("ownership").exists());
    assert!(f["id"].is_string());
    win.shutdown()?;
    assert!(child.child.wait()?.success());
    Ok(())
}

#[test]
fn file_version_restore_and_undo_wait_for_work_and_consume_tokens() -> io::Result<()> {
    use amplefile_engine::{Harness, TurnRequest, TurnStatus};
    use std::os::unix::fs::PermissionsExt;

    let scratch = tempfile::tempdir()?;
    let home = scratch.path().join("home");
    let state = scratch.path().join("state");
    let data = home.join("data");
    let folder = home.join("Notes");
    let bin = home.join("bin");
    fs::create_dir_all(&folder)?;
    fs::create_dir_all(&bin)?;
    let harness = bin.join("claude");
    // A local protocol peer holds the accepted turn until the Engine sends Stop.
    fs::write(
        &harness,
        r#"#!/bin/sh
case "${1:-}" in
    auth) printf '{"loggedIn":true}\n'; exit ;;
    --version) printf 'test\n'; exit ;;
esac
while IFS= read -r line; do
    case "$line" in
        *'"request_id":"amplefile-permission-bypassPermissions"'*)
            printf '{"type":"control_response","response":{"request_id":"amplefile-permission-bypassPermissions","subtype":"success"}}\n' ;;
        *'"type":"user"'*) : > "$HOME/worker-ready" ;;
        *'amplefile-stop'*) exit ;;
    esac
done
"#,
    )?;
    fs::set_permissions(&harness, fs::Permissions::from_mode(0o700))?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_amplefile-engine"));
    command.env("CLAUDE_CONFIG_DIR", home.join(".claude")).env(
        "PATH",
        std::env::join_paths([bin.as_path(), Path::new("/usr/bin")]).unwrap(),
    );
    let (_engine, window, cli) = spawn_engine(command, &state, &home, &data)?;
    let registration = window.register(Uuid::new_v4(), &folder, Surface::MainWindow)?;
    let folder_id = registration["id"].as_str().unwrap();
    let path = Path::new("example.txt");
    let file = folder.join(path);
    fs::write(&file, "Saved text\n")?;
    act(
        &window,
        folder_id,
        FolderAct::History(HistoryAct::Save(Some("Saved version".into()))),
    )?;
    let versions = act(
        &window,
        folder_id,
        FolderAct::History(HistoryAct::Versions {
            path: path.to_owned(),
            page: Page::default(),
        }),
    )?;
    let saved = versions["versions"][0]["hashSha256"].as_str().unwrap();
    fs::write(&file, "Current text\n")?;
    let restore = || {
        window.window_action(WindowAction::RestoreHistory {
            folder: folder_id.to_owned(),
            version: saved.to_owned(),
            path: Some(path.to_owned()),
        })
    };
    let reverse = |token| window.window_action(WindowAction::ReverseFileChange { token });
    let token = |response: &Value| {
        Uuid::parse_str(response["fileUndo"]["token"].as_str().unwrap()).unwrap()
    };
    let assert_busy = |error: io::Error| {
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            error.to_string(),
            "This Connected Folder has unfinished work."
        );
    };
    let start_worker = || -> io::Result<Uuid> {
        let marker = home.join("worker-ready");
        if marker.exists() {
            fs::remove_file(&marker)?;
        }
        let id = Uuid::new_v4();
        window.start_worker(
            TurnRequest {
                id,
                chat_id: id.to_string(),
                cwd: folder.clone(),
                harness: Harness::ClaudeCode,
                prompt: "Hold this turn for the restore test".into(),
                model: Some("sonnet".into()),
            },
            folder_id,
        )?;
        wait_for_worker_state(|| {
            let status = window.get(id)?;
            assert_eq!(status.status, TurnStatus::Running, "{:?}", status.error);
            Ok(marker.exists())
        })?;
        Ok(id)
    };
    let stop_worker = |id| -> io::Result<()> {
        window.stop(id)?;
        wait_for_worker_state(|| Ok(window.get(id)?.status == TurnStatus::Stopped))
    };

    let deleted_link = folder.join("saved-link");
    std::os::unix::fs::symlink(path, &deleted_link)?;
    let removed = act(
        &cli,
        folder_id,
        FolderAct::Delete {
            path: "saved-link".into(),
        },
    )?;
    let recovery_id = removed["recovery"]["entryId"].as_str().unwrap().to_owned();

    let worker = start_worker()?;
    let deletion = window
        .window_action(WindowAction::Trash {
            paths: vec![file.clone()],
        })
        .unwrap_err();
    assert_eq!(deletion.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(
        deletion.to_string(),
        "Finish or stop this Connected Folder's outstanding work before deleting."
    );
    let plain = home.join("Plain Destination");
    fs::create_dir(&plain)?;
    let departure = window
        .window_action(WindowAction::Paste {
            sources: vec![file.clone()],
            destination: plain.clone(),
            cut: true,
        })
        .unwrap_err();
    assert_eq!(departure.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(
        departure.to_string(),
        "Finish or stop Notes’s outstanding work before moving items out of it."
    );
    assert_eq!(fs::read(&file)?, b"Current text\n");
    assert!(!plain.join(path).exists());
    assert_busy(restore().unwrap_err());
    assert_busy(act(&cli, folder_id, FolderAct::UnregisterFolder).unwrap_err());
    let checkpoints = amplefile_core::list_checkpoints(&state, &folder)?.len();
    assert_busy(
        window
            .window_action(WindowAction::NewFolderWithSelection {
                paths: vec![file.clone()],
            })
            .unwrap_err(),
    );
    assert_eq!(
        amplefile_core::list_checkpoints(&state, &folder)?.len(),
        checkpoints
    );
    assert_eq!(
        fs::symlink_metadata(folder.join("New Folder With Items"))
            .unwrap_err()
            .kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(window.get(worker)?.status, TurnStatus::Running);
    let recovered = cli.management(
        Uuid::new_v4(),
        amplefile_host::ManagementAct::RestoreRecentlyDeleted { id: recovery_id },
        Surface::Cli,
    )?;
    assert_eq!(recovered["restored"]["path"], "saved-link");
    assert_eq!(fs::read_link(&deleted_link)?, path);
    assert_eq!(window.get(worker)?.status, TurnStatus::Running);
    assert!(
        amplefile_core::Registry::load(&state)?
            .select(folder_id)
            .is_ok()
    );
    assert_eq!(fs::read_to_string(&file)?, "Current text\n");
    fs::write(folder.join("name.txt"), b"rename me during this turn")?;
    let renamed = act(
        &cli,
        folder_id,
        FolderAct::Rename {
            path: "name.txt".into(),
            name: "cli-name.txt".into(),
        },
    )?;
    assert!(renamed["safetyCheckpointId"].is_string());
    let renamed = window.window_action(WindowAction::Rename {
        path: folder.join("cli-name.txt"),
        name: "window-name.txt".into(),
    })?;
    assert!(renamed["safetyCheckpointId"].is_string());
    assert_eq!(
        fs::read(folder.join("window-name.txt"))?,
        b"rename me during this turn"
    );
    let sub = folder.join("Inbox");
    fs::create_dir(&sub)?;
    let moved = act(
        &cli,
        folder_id,
        FolderAct::Move {
            path: "window-name.txt".into(),
            to: "Inbox".into(),
        },
    )?;
    assert!(moved["safetyCheckpointId"].is_string());
    let placed = sub.join("window-name.txt");
    let moved = window.window_action(WindowAction::Paste {
        sources: vec![placed.clone()],
        destination: folder.clone(),
        cut: true,
    })?;
    assert_eq!(
        moved["moved"],
        serde_json::json!([folder.join("window-name.txt")])
    );
    assert!(!placed.exists());
    let departure = window
        .window_action(WindowAction::Paste {
            sources: vec![folder.join("window-name.txt")],
            destination: home.clone(),
            cut: true,
        })
        .unwrap_err();
    assert_eq!(departure.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(
        departure.to_string(),
        "Finish or stop Notes’s outstanding work before moving items out of it."
    );
    assert!(folder.join("window-name.txt").is_file());
    assert!(!home.join("window-name.txt").exists());
    assert_eq!(window.get(worker)?.status, TurnStatus::Running);
    stop_worker(worker)?;

    let original = token(&restore()?);
    assert_eq!(fs::read_to_string(&file)?, "Saved text\n");
    let worker = start_worker()?;
    let retry = reverse(original)?;
    assert_eq!(retry["completed"], 0);
    assert_eq!(retry["retry"], true);
    assert_eq!(retry["error"], "This Connected Folder has unfinished work.");
    let replacement = token(&retry);
    assert_ne!(original, replacement);
    assert!(reverse(original).is_err());
    assert_eq!(fs::read_to_string(&file)?, "Saved text\n");
    stop_worker(worker)?;

    assert_eq!(reverse(replacement)?["completed"], 1);
    assert!(reverse(replacement).is_err());
    assert_eq!(fs::read_to_string(&file)?, "Current text\n");
    Ok(())
}

fn wait_for_worker_state(mut ready: impl FnMut() -> io::Result<bool>) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready()? {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Test Worker did not change state",
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn worker_handoff_recovers_a_lost_reply_over_a_fresh_mcp_connection() -> io::Result<()> {
    use amplefile_engine::{Harness, TurnRequest, TurnStatus};
    use std::os::unix::fs::PermissionsExt;

    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let parent = home.join("Parent");
    let child = home.join("Child");
    let bin = home.join("bin");
    for dir in [&parent, &child, &bin] {
        fs::create_dir_all(dir)?;
    }
    let source = amplefile_core::Registry::connect(&state, &parent)?;
    let destination = amplefile_core::Registry::connect(&state, &child)?;
    let pi = bin.join("pi");
    fs::write(&pi, include_bytes!("fixtures/amplefile_call_pi.py"))?;
    fs::set_permissions(&pi, fs::Permissions::from_mode(0o700))?;
    let mut engine = Command::new(env!("CARGO_BIN_EXE_amplefile-engine"));
    engine
        .env(
            "PATH",
            std::env::join_paths([&bin, Path::new("/usr/bin")]).map_err(io::Error::other)?,
        )
        .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
        .env("AF_CALL_TEST_DEST", &destination.id)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"));
    let (_session, window, _cli) = spawn_engine(engine, &state, &home, &home.join("data"))?;
    let turn = window.start_worker(
        TurnRequest {
            id: Uuid::new_v4(),
            chat_id: "replay".into(),
            cwd: parent.clone(),
            harness: Harness::Pi,
            prompt: "Check the lost reply".into(),
            model: Some("fixture/small".into()),
        },
        &source.id,
    )?;
    wait_for_worker_state(|| Ok(window.get(turn.request.id)?.status.is_terminal()))?;
    let settled = window.get(turn.request.id)?;
    assert_eq!(
        settled.status,
        TurnStatus::Succeeded,
        "{settled:?}\n{}",
        fs::read_to_string(parent.join("fixture-error.log")).unwrap_or_default(),
    );
    assert_eq!(settled.reply, "Retrieved the first handoff receipt");
    let result: Value = serde_json::from_slice(&fs::read(parent.join("mcp-receipt.json"))?)?;
    let calls = window
        .list(None)?
        .into_iter()
        .filter(|record| record.connected_folder_id.as_deref() == Some(&destination.id))
        .collect::<Vec<_>>();
    assert_eq!(calls.len(), 1);
    assert_eq!(result["taskId"], calls[0].request.id.to_string());
    let receipt = window.receipt(Uuid::new_v4(), calls[0].request.id)?;
    assert_eq!(receipt["state"], "ok");
    assert_eq!(receipt["receipt"]["command"], "harness.chat_handoff");
    let chat = amplefile_core::read_chat(&child, &calls[0].request.chat_id)?;
    assert_eq!(chat.iter().filter(|row| row.role == "user").count(), 1);
    assert_eq!(chat[0].content, "Prepare a result");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires AMPLEFILE_TEST_SHARE_HELPER pointing to the built Engine harness_protocols binary"]
fn chat_and_folder_removal_release_the_work_fence_before_sharing_stops() -> io::Result<()> {
    use amplefile_engine::{Harness, TurnRequest, TurnStatus};
    use amplefile_host::{ChatEdit, ComputerControlAction, ManagementAct};
    use sha2::{Digest, Sha256};
    use std::{os::unix::fs::PermissionsExt, path::PathBuf, sync::mpsc};

    let helper = PathBuf::from(
        std::env::var_os("AMPLEFILE_TEST_SHARE_HELPER")
            .expect("set AMPLEFILE_TEST_SHARE_HELPER to the harness_protocols executable"),
    );
    let fixture = tempfile::tempdir()?;
    let install = fixture.path();
    let engine = install.join("engine");
    let place_binary =
        |from: &Path, to: &Path| fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(drop));
    place_binary(Path::new(env!("CARGO_BIN_EXE_amplefile-engine")), &engine)?;
    place_binary(&helper, &install.join("amplefile-wayland"))?;
    let mut digest = Sha256::new();
    io::copy(&mut fs::File::open(&helper)?, &mut digest)?;
    fs::write(
        install.join("wayland-helper.json"),
        serde_json::to_vec(&json!({
            "schema": "amplefile.wayland-helper-source.v1",
            "protocolVersion": 1,
            "target": "x86_64-unknown-linux-gnu",
            "binarySha256": format!("{:x}", digest.finalize()),
        }))?,
    )?;
    let state = install.join("state");
    let home = install.join("home");
    let folder = home.join("Workbench");
    let sibling = home.join("Independent");
    let data = home.join("data");
    let bin = home.join("bin");
    fs::create_dir_all(&folder)?;
    fs::create_dir(&sibling)?;
    fs::create_dir(&bin)?;
    let harness = bin.join("claude");
    fs::write(
        &harness,
        r#"#!/bin/sh
case "${1:-}" in
    auth) printf '{"loggedIn":true}\n'; exit ;;
    --version) printf '1.0.0\n'; exit ;;
esac
while IFS= read -r line; do
    case "$line" in
        *'"request_id":"amplefile-permission-bypassPermissions"'*)
            printf '{"type":"control_response","response":{"request_id":"amplefile-permission-bypassPermissions","subtype":"success"}}\n' ;;
        *'"type":"user"'*)
            touch "$HOME/worker-ready"
            while [ ! -f "$HOME/finish-turn" ]; do sleep 0.03; done
            printf '{"type":"result","subtype":"success","result":"Done","session_id":"fixture"}\n'
            exit ;;
    esac
done
"#,
    )?;
    fs::set_permissions(&harness, fs::Permissions::from_mode(0o700))?;
    let mut command = Command::new(engine);
    command
        .current_dir(install)
        .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
        .env(
            "PATH",
            std::env::join_paths([bin.as_path(), Path::new("/usr/bin")]).unwrap(),
        )
        .env("XDG_SESSION_TYPE", "wayland")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    let (mut session, window, _) = spawn_engine(command, &state, &home, &data)?;
    let register = window.register(Uuid::new_v4(), &folder, Surface::MainWindow)?;
    let folder_id = register["id"].as_str().expect("Connected Folder id");
    fs::write(install.join("release-end"), [])?;
    let status = || window.computer_control(ComputerControlAction::Status);
    for action in ["archive", "worker-delete", "agent-delete", "disconnect"] {
        let id = Uuid::new_v4();
        let chat = format!("share-{action}");
        let request = TurnRequest {
            id,
            chat_id: chat.clone(),
            cwd: folder.clone(),
            harness: Harness::ClaudeCode,
            prompt: "Wait for the fixture signal".into(),
            model: Some("sonnet".into()),
        };
        if action == "agent-delete" {
            window.start_agent(request)?;
        } else {
            window.start_worker(request, folder_id)?;
        }
        let ready = home.join("worker-ready");
        wait_for_worker_state(|| Ok(ready.is_file()))?;
        window.computer_control(ComputerControlAction::StartSharing)?;
        let roots = window.harness_tool(
            id,
            Uuid::new_v4(),
            "find_roots".into(),
            json!({"kind":"shared_screen"}),
        )?;
        assert_eq!(roots["structuredContent"]["totalMatches"], 1);
        let finish = home.join("finish-turn");
        fs::write(&finish, [])?;
        wait_for_worker_state(|| {
            Ok(window.get(id)?.status == TurnStatus::Succeeded
                && status()?["computerSession"]["controlInUse"] == false)
        })?;
        assert_eq!(status()?["computerSession"]["state"], "active");

        let release = install.join("release-helper");
        let stopping = install.join("helper-stopping");
        thread::scope(|scope| -> io::Result<()> {
            let change = scope.spawn(|| match action {
                "archive" => act(
                    &window,
                    folder_id,
                    FolderAct::ChatEdit(ChatEdit::Archive(chat.clone())),
                ),
                "worker-delete" => act(
                    &window,
                    folder_id,
                    FolderAct::ChatEdit(ChatEdit::Delete(chat.clone())),
                ),
                "agent-delete" => window.management(
                    Uuid::new_v4(),
                    ManagementAct::DeleteAgentChat { chat: chat.clone() },
                    Surface::MainWindow,
                ),
                _ => act(&window, folder_id, FolderAct::UnregisterFolder),
            });
            let admitted = (|| -> io::Result<_> {
                wait_for_worker_state(|| Ok(stopping.is_file()))?;
                assert_eq!(status()?["computerSession"]["state"], "idle");
                let placed = format!("Independent {action}.txt");
                let parent = sibling.clone();
                let (send, receive) = mpsc::channel();
                let client = &window;
                let name = placed.clone();
                scope.spawn(move || {
                    let reply = client.window_action(WindowAction::Create {
                        parent,
                        name,
                        directory: false,
                    });
                    let _ = send.send(reply);
                });
                let reply = receive.recv_timeout(Duration::from_secs(2));
                Ok((reply, placed, !change.is_finished()))
            })();
            fs::write(&release, [])?;
            change.join().unwrap()?;
            let (reply, placed, still_stopping) = admitted?;
            reply.unwrap_or_else(|error| panic!("{action} held the work fence: {error}"))?;
            assert!(
                still_stopping,
                "{action} finished before the helper was released"
            );
            assert!(sibling.join(placed).is_file());
            Ok(())
        })?;
        match action {
            "archive" => assert!(
                amplefile_core::chat_summary(&folder, &chat)?
                    .archived_at
                    .is_some()
            ),
            "worker-delete" => assert!(amplefile_core::chat_summary(&folder, &chat).is_err()),
            "agent-delete" => {
                assert!(amplefile_core::chat_summary(&state.join("management"), &chat).is_err())
            }
            _ => assert!(
                amplefile_core::Registry::load(&state)?
                    .select(folder_id)
                    .is_err()
            ),
        }
        assert_eq!(status()?["computerSession"]["state"], "idle");
        fs::remove_file(release)?;
        fs::remove_file(stopping)?;
        fs::remove_file(ready)?;
        fs::remove_file(finish)?;
    }
    window.shutdown()?;
    assert!(session.child.wait()?.success());
    Ok(())
}

#[test]
fn a_cut_out_of_a_connected_folder_receipts_each_departure_and_refusal() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let scratch = tempfile::tempdir()?;
    let profile = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let project = home.join("Project");
    let locked = project.join("Locked");
    let target = home.join("Target");
    fs::create_dir_all(&locked)?;
    fs::create_dir(&target)?;
    let folder = amplefile_core::Registry::connect(&profile, &project)?;
    let paths = [
        project.join("first"),
        locked.join("retained"),
        project.join("last"),
    ];
    for path in &paths {
        fs::write(path, path.file_name().unwrap().as_encoded_bytes())?;
    }
    let (_session, window, _) = start(&profile, &home, &home.join("data"))?;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o500))?;
    let cut = window.window_action(WindowAction::Paste {
        sources: paths.to_vec(),
        destination: target.clone(),
        cut: true,
    });
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700))?;
    let result = cut?;
    assert_eq!(result["partial"], true);
    assert_eq!(result["failedPath"], serde_json::json!(&paths[1]));
    assert_eq!(fs::read(target.join("first"))?, b"first");
    assert_eq!(fs::read(target.join("last"))?, b"last");
    assert_eq!(fs::read(&paths[1])?, b"retained");

    let rows: Vec<Value> = fs::read_to_string(profile.join("cli/receipts/act.jsonl"))?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let departures: Vec<_> = rows
        .iter()
        .filter(|row| {
            row["command"] == "files.delete"
                && row["surface"] == "main-window"
                && row["outcome"] != "accepted"
        })
        .collect();
    assert_eq!(departures.len(), 3);
    assert_eq!(
        departures
            .iter()
            .map(|row| row["outcome"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["ok", "error", "ok"]
    );
    assert_eq!(
        departures
            .iter()
            .filter(|row| row["connectedFolderId"] == folder.id)
            .count(),
        3
    );
    assert!(
        departures[1]["detail"]
            .as_str()
            .unwrap()
            .contains("retained")
    );
    for row in departures {
        assert!(
            rows.iter()
                .any(|admission| admission["outcome"] == "accepted"
                    && admission["requestId"] == row["requestId"])
        );
    }
    Ok(())
}

#[test]
fn nested_connect_refuses_hidden_and_owned_locations_in_the_parent_window() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let parent = home.join("Parent");
    let child = parent.join("Nested");
    fs::create_dir_all(child.join("Inside"))?;
    fs::create_dir(parent.join(".pi"))?;
    fs::create_dir(parent.join("New"))?;
    let folder = amplefile_core::Registry::connect(&state, &parent)?;
    amplefile_core::Registry::connect(&state, &child)?;
    let (_session, window, _) = start(&state, &home, &home.join("data"))?;
    for (relative, message) in [
        (".pi", "That folder is hidden AmpleFile or Pi data."),
        ("Nested", "Nested already has its own Worker."),
        (
            "Nested/Inside",
            "Nested/Inside belongs to the Nested Connected Folder. Open that Connected Folder to do this.",
        ),
    ] {
        let path = parent.join(relative);
        assert_eq!(
            window
                .register_nested(Uuid::new_v4(), folder.id.clone(), &path)
                .unwrap_err()
                .to_string(),
            message
        );
    }
    let registered = window.register_nested(Uuid::new_v4(), folder.id, &parent.join("New"))?;
    assert_eq!(registered["name"], "New");
    assert!(!child.join("Inside/.amplefile").exists());
    Ok(())
}

#[test]
fn plain_copy_and_system_trash_actions_leave_the_act_journals_untouched() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let from = home.join("First");
    let to = home.join("Second");
    fs::create_dir_all(&from)?;
    fs::create_dir(&to)?;
    let source = from.join("file");
    fs::write(&source, b"contents")?;
    let (_session, window, _) = start(&state, &home, &home.join("data"))?;
    let journals = || {
        ["act.jsonl", "act-reads.jsonl"]
            .map(|file| fs::read(state.join("cli/receipts").join(file)).unwrap_or_default())
    };
    let initial = journals();
    window.window_action(WindowAction::ReviewTransfer {
        sources: vec![source.clone()],
        destination: to.clone(),
        cut: false,
    })?;
    let copy = window.window_action(WindowAction::Paste {
        sources: vec![source],
        destination: to.clone(),
        cut: false,
    })?;
    assert!(copy.get("receiptId").is_none());
    let copied = to.join("file");
    assert_eq!(fs::read(&copied)?, b"contents");
    window.window_action(WindowAction::ListTrash)?;
    #[cfg(target_os = "linux")]
    {
        let removed = window.window_action(WindowAction::Trash {
            paths: vec![copied.clone()],
        })?;
        assert!(!copied.exists());
        let id = removed["recoveries"][0]["trashId"]
            .as_str()
            .unwrap()
            .to_owned();
        window.window_action(WindowAction::PutBack { id })?;
        assert_eq!(fs::read(&copied)?, b"contents");
    }
    assert_eq!(journals(), initial);
    Ok(())
}

#[test]
fn a_three_row_delete_has_one_restore_point_for_all_three_originals() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let home = scratch.path().join("home");
    let project = home.join("Project");
    fs::create_dir_all(&project)?;
    let folder = amplefile_core::Registry::connect(&state, &project)?;
    let paths = ["one", "two", "three"].map(|name| project.join(name));
    for path in &paths {
        fs::write(path, path.file_name().unwrap().as_encoded_bytes())?;
    }
    let preserve = recovery_metadata::needs_original(&paths[0])?;
    let (_session, window, _) = start(&state, &home, &home.join("data"))?;
    let deleted = window.window_action(WindowAction::Trash {
        paths: paths.to_vec(),
    })?;
    assert!(paths.iter().all(|path| !path.exists()));
    let checkpoints = amplefile_core::list_checkpoints(&state, &project)?;
    assert_eq!(checkpoints.len(), 1);
    let id = &checkpoints[0].checkpoint_id;
    let rows = deleted["recoveries"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row["safetyCheckpointId"] == *id));
    if preserve {
        for row in rows {
            assert_eq!(row["recovery"]["kind"], "recently-deleted");
            amplefile_core::restore_recently_deleted(
                &state,
                row["recovery"]["entryId"].as_str().unwrap(),
            )?;
        }
    } else {
        window.window_action(WindowAction::RestoreHistory {
            folder: folder.id,
            version: id.clone(),
            path: None,
        })?;
    }
    for path in &paths {
        assert_eq!(
            fs::read(path)?,
            path.file_name().unwrap().as_encoded_bytes()
        );
    }

    // History restores deletions with owner-only modes. Recreate the
    // original permissions so this selection also uses History for every row.
    use std::os::unix::fs::PermissionsExt;
    for path in &paths {
        fs::set_permissions(path, fs::Permissions::from_mode(0o644))?;
    }
    let again = window.window_action(WindowAction::Trash {
        paths: paths.to_vec(),
    })?;
    let token = again["fileUndo"]["token"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let undo = window.window_action(WindowAction::ReverseFileChange { token })?;
    assert_eq!(undo["completed"], if preserve { paths.len() } else { 1 });
    assert_ne!(undo["partial"], true);
    assert!(paths.iter().all(|path| path.is_file()));
    Ok(())
}

#[test]
fn automatic_suggestions_only_send_context_to_the_saved_worker_model() -> io::Result<()> {
    use amplefile_engine::{Harness, ModelChoice};
    use std::{os::unix::fs::PermissionsExt, sync::atomic::AtomicBool};

    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("state");
    let home = scratch.path().join("home");
    let bin = home.join("bin");
    fs::create_dir_all(&bin)?;
    // Both providers are ready. Pi rejects the prompt, and Claude returns only
    // Automation recommendations. Only inference calls record their input.
    let pi = bin.join("pi");
    fs::write(
        &pi,
        r#"#!/bin/sh
while IFS= read -r line; do
    case "$line" in
        *get_state*) echo '{"type":"response","id":"probe","success":true,"data":{}}' ;;
        *get_available_models*) echo '{"type":"response","id":"models","success":true,"data":{"models":[{"provider":"test","id":"small"}]}}' ;;
        *prompt*) printf '%s\n' "$line" >> "$HOME/pi-input"
            echo '{"type":"response","success":false}' ;;
    esac
done
"#,
    )?;
    let claude = bin.join("claude");
    fs::write(
        &claude,
        r#"#!/bin/sh
case "$1" in
    auth) echo '{"loggedIn":true}'; exit ;;
    --version) echo test; exit ;;
esac
case "$*" in
    *stream-json*) echo '{"type":"control_response","response":{"request_id":"models","subtype":"success","response":{"models":[{"value":"small","resolvedModel":"test-small"}]}}}' ;;
    *) cat >> "$HOME/claude-input"
       echo '{"type":"result","structured_output":{"suggestions":[],"templateIds":["weekly-tidy"]}}' ;;
esac
"#,
    )?;
    for file in [pi, claude] {
        fs::set_permissions(file, fs::Permissions::from_mode(0o700))?;
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_amplefile-engine"));
    command
        .env(
            "PATH",
            std::env::join_paths([bin.as_path(), Path::new("/usr/bin")]).unwrap(),
        )
        .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
        .env("CLAUDE_CONFIG_DIR", home.join(".claude"));
    let (_engine, window, _) = spawn_engine(command, &state, &home, &home.join("data"))?;
    let connect = |marker: &str| -> io::Result<String> {
        let folder = home.join(marker);
        fs::create_dir(&folder)?;
        fs::write(folder.join("notes.txt"), marker)?;
        let registration = window.register(Uuid::new_v4(), &folder, Surface::MainWindow)?;
        Ok(registration["id"].as_str().unwrap().to_owned())
    };
    let a = connect("orchard")?;
    let b = connect("market")?;
    let read = |folder: &String| {
        window.folder_suggestions(
            folder.clone(),
            Default::default(),
            vec![],
            &AtomicBool::new(false),
        )
    };
    let choice = |id, model: &str| {
        Some(ModelChoice {
            id,
            model: model.into(),
            thinking: None,
        })
    };
    assert_eq!(read(&a)?, Default::default());
    assert!(!home.join("pi-input").exists());
    assert!(!home.join("claude-input").exists());

    window.choose_model(None, None, choice(Harness::Pi, "test/small"))?;
    for folder in [&a, &b] {
        assert_eq!(read(folder)?, Default::default());
    }
    let sent = fs::read_to_string(home.join("pi-input"))?;
    assert!(sent.contains("orchard") && sent.contains("market"));
    assert!(!home.join("claude-input").exists());

    window.choose_model(Some(&b), None, choice(Harness::ClaudeCode, "small"))?;
    let answer = read(&b)?;
    assert!(answer.suggestions.is_empty());
    assert_eq!(answer.template_ids.unwrap(), ["weekly-tidy"]);
    let sent = fs::read_to_string(home.join("claude-input"))?;
    assert!(sent.contains("market") && !sent.contains("orchard"));
    Ok(())
}
