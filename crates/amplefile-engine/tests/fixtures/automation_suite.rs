use super::*;

pub(super) fn automation_suite() {
    let temp = tempfile::tempdir().unwrap();
    let dir = env::var_os("AMPLEFILE_TEST_AUTOMATIONS").map(std::path::PathBuf::from);
    let tmp_root = dir.as_deref().unwrap_or(temp.path());
    fs::create_dir_all(tmp_root).unwrap();
    let state = tmp_root.join("state");
    let one = tmp_root.join("input");
    let two = tmp_root.join("output");
    fs::create_dir(&one).unwrap();
    fs::create_dir(&two).unwrap();
    let a = amplefile_core::Registry::connect(&state, &one).unwrap();
    let b = amplefile_core::Registry::connect(&state, &two).unwrap();
    let paths = Harness::ALL
        .into_iter()
        .map(|h| (h, env::current_exe().unwrap()))
        .collect::<HashMap<_, _>>();
    let e = Engine::open_with_programs(&state, paths.clone()).unwrap();
    e.choose_model(
        None,
        None,
        Some(amplefile_engine::ModelChoice {
            id: Harness::Codex,
            model: "fast".into(),
            thinking: None,
        }),
    )
    .unwrap();
    let svc = amplefile_engine::Automations::open(&state, e.clone()).unwrap();
    let invalid = json!({"kind":"amplefile.automation","version":6,"id":"automation-nochanges","createdBy":"human",
        "createdAt":"2025-01-01T00:00:00.000Z","title":"Reminder",
        "trigger":{"kind":"interval","intervalMinutes":10},
        "steps":[{"kind":"agent","id":"notify","message":"Show {{trigger.changedFiles}}"}]});
    let error = svc
        .enable(Uuid::new_v4(), "cli", invalid, "unused")
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Automation step \"notify\" uses {{trigger.changedFiles}}, but the trigger is not a folder-change trigger."
    );
    assert!(svc.list().unwrap().is_empty());
    let id = "automation-12345678";
    let decl = json!({
        "kind": "amplefile.automation",
        "version": 6,
        "id": id,
        "createdBy": "human",
        "createdAt": "2025-01-01T00:00:00.000Z",
        "title": "Prepare meeting note",
        "trigger": {
            "kind": "manual"
        },
        "steps": [
            {
                "kind": "chat",
                "id": "write",
                "connectedFolder": a.id,
                "message": "make a meeting note",
                "model": {
                    "provider": "codex",
                    "id": "fast"
                }
            },
            {
                "kind": "agent",
                "id": "fixture-edit",
                "message": format!("Fixture edit after capture: {}",one.join("meeting.txt").display())
            },
            {
                "kind": "files",
                "id": "deliver",
                "fromConnectedFolder": a.id,
                "from": {
                    "kind": "step-created-files",
                    "step": "write",
                    "extensions": [".txt"],
                    "maxFiles": 5,
                    "maxTotalBytes": 1024
                },
                "toConnectedFolder": b.id,
                "to": "Inbox"
            },
            {
                "kind": "agent",
                "id": "notify",
                "message": "Delivered {{steps.write.createdFiles}}"
            }
        ]
    });
    fs::create_dir(two.join("Inbox")).unwrap();
    fs::write(one.join("preflight.txt"), "must stay in the source").unwrap();
    let check_id = "automation-model-pin";
    let mut check_pins = decl.clone();
    check_pins["id"] = check_id.into();
    check_pins["steps"] = json!([
        {"kind":"files","id":"copy","fromConnectedFolder":a.id,"from":{"kind":"paths","paths":["preflight.txt"]},"toConnectedFolder":b.id,"to":"Inbox"},
        {"kind":"agent","id":"notify","message":"Notify","model":{"provider":"codex","id":"fast"}}
    ]);
    let pinned = amplefile_engine::Automations::declaration(check_pins.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        check_pins,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let account = state.join("native-engine-v1/codex-discovery-account.json");
    fs::write(&account, r#"{"account":null,"requiresOpenaiAuth":true}"#).unwrap();
    e.model_catalog(true);
    let err = svc.run(Uuid::new_v4(), "cli", check_id).unwrap_err();
    assert!(
        err.to_string()
            .starts_with("Choose a Model. Step \"notify\": ")
    );
    assert_eq!(
        svc.details(check_id).unwrap()["modelProblem"],
        err.to_string()
    );
    assert!(
        svc.receipts(Some(check_id))
            .unwrap()
            .iter()
            .all(|r| r["scope"] == "automation")
    );
    assert!(!two.join("Inbox/preflight.txt").exists());
    fs::remove_file(&account).unwrap();
    fs::remove_file(one.join("preflight.txt")).unwrap();
    e.model_catalog(true);
    let pinned = amplefile_engine::Automations::declaration(decl.clone()).unwrap();
    assert!(
        svc.enable(Uuid::new_v4(), "cli", decl.clone(), "other")
            .is_err()
    );
    svc.enable(
        Uuid::new_v4(),
        "cli",
        decl.clone(),
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let receipt = Uuid::new_v4();
    let run = svc.run(receipt, "cli", id).unwrap();
    let rid = run["runId"].as_str().unwrap();
    fn settled(svc: &amplefile_engine::Automations, id: &str) -> Value {
        let start = Instant::now();
        loop {
            let r = svc.run_status(id).unwrap();
            if r["outcome"] != "accepted" {
                return r;
            }
            assert!(start.elapsed() < super::fixture_timeout());
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    let done = settled(&svc, rid);
    assert_eq!(done["outcome"], "succeeded", "{done}");
    assert_eq!(
        fs::read(two.join("Inbox/meeting.txt")).unwrap(),
        b"fixture meeting note"
    );
    assert_eq!(
        fs::read(one.join("meeting.txt")).unwrap(),
        b"edited after the source turn"
    );
    assert_eq!(svc.run(receipt, "cli", id).unwrap()["runId"], rid);
    let hops = svc
        .receipts(Some(id))
        .unwrap()
        .into_iter()
        .filter(|r| r["scope"] == "hop" && r["outcome"] == "succeeded")
        .collect::<Vec<_>>();
    assert_eq!(hops.len(), 4);
    for hop in hops
        .iter()
        .filter(|hop| matches!(hop["hopKind"].as_str(), Some("chat" | "agent")))
    {
        let request = e.request(hop["taskId"].as_str().unwrap()).unwrap();
        assert_eq!(request["record"]["kind"], "automation");
        assert_eq!(request["record"]["surface"], "system");
        assert_eq!(
            request["record"]["owner"]["conversationId"],
            hop["conversationId"]
        );
    }
    let chat = hops[0]["conversationId"].as_str().unwrap();
    let checkpoints = amplefile_core::list_checkpoints(&state, &one).unwrap();
    let pair = hops[0]["checkpointIds"].as_array().unwrap();
    assert_eq!(pair.len(), 2);
    assert_eq!(checkpoints.len(), 2);
    for (id, reason) in pair.iter().zip(["pre_turn", "post_turn"]) {
        assert!(
            checkpoints
                .iter()
                .any(|cp| id == &cp.checkpoint_id && cp.reason == reason)
        );
    }
    let messages = amplefile_core::read_chat(&one, chat).unwrap();
    assert_eq!(
        messages.iter().find(|m| m.role == "user").unwrap().content,
        "make a meeting note"
    );
    let gap_id = "automation-capturegap";
    let mut gap = decl.clone();
    gap["id"] = gap_id.into();
    std::os::unix::fs::symlink("meeting.txt", one.join("unrecorded.txt")).unwrap();
    let pinned = amplefile_engine::Automations::declaration(gap.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        gap,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let run = svc.run(Uuid::new_v4(), "cli", gap_id).unwrap();
    let failure = settled(&svc, run["runId"].as_str().unwrap());
    assert_eq!(failure["outcome"], "failed");
    assert!(failure["detail"].as_str().unwrap().contains(
        "pre-turn checkpoint skipped 1 file(s) matching this handoff (first: unrecorded.txt)"
    ));
    assert_eq!(fs::read_dir(two.join("Inbox")).unwrap().count(), 1);
    fs::remove_file(one.join("unrecorded.txt")).unwrap();
    let missing_id = "automation-missing01";
    let mut missing = decl.clone();
    missing["id"] = missing_id.into();
    missing["steps"] = json!([
        {"kind":"files","id":"pack","fromConnectedFolder":a.id,
            "from":{"kind":"paths","paths":["meeting.txt","absent/notes.txt"]},
            "toConnectedFolder":b.id,"to":"Inbox"},
        {"kind":"agent","id":"announce","message":"The notes are ready."}
    ]);
    let pinned = amplefile_engine::Automations::declaration(missing.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        missing,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let missing_run = svc.run(Uuid::new_v4(), "cli", missing_id).unwrap();
    let failed = settled(&svc, missing_run["runId"].as_str().unwrap());
    assert_eq!(failed["outcome"], "failed");
    let detail = failed["detail"].as_str().unwrap();
    assert!(
        detail.contains("pack") && detail.contains("absent/notes.txt"),
        "{detail}"
    );
    assert!(!detail.contains(one.to_str().unwrap()));
    assert_eq!(fs::read_dir(two.join("Inbox")).unwrap().count(), 1);
    let missing_receipts = svc.receipts(Some(missing_id)).unwrap();
    for outcome in ["accepted", "failed"] {
        let hop = missing_receipts
            .iter()
            .find(|r| r["hopId"] == "pack" && r["outcome"] == outcome)
            .unwrap();
        assert_eq!(hop["fromConnectedFolderId"], a.id);
        assert_eq!(hop["toConnectedFolderId"], b.id);
        assert!(hop.get("copiedPaths").is_none());
    }
    assert!(missing_receipts.iter().any(|r| r["hopId"] == "announce"
        && r["outcome"] == "skipped"
        && r["failedHopId"] == "pack"));
    let partial_id = "automation-partial01";
    let mut partial = decl.clone();
    partial["id"] = partial_id.into();
    partial["steps"] = json!([
        {
            "kind": "chat",
            "id": "write",
            "connectedFolder": a.id,
            "message": "finish on signal partial"
        }
    ]);
    let pinned = amplefile_engine::Automations::declaration(partial.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        partial,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let active = svc.run(Uuid::new_v4(), "cli", partial_id).unwrap();
    let until = Instant::now() + super::fixture_timeout();
    let turn =
        loop {
            if let Some(turn) = e.list(None).unwrap().into_iter().find(|turn| {
                turn.request.prompt == "finish on signal partial" && turn.reply == "Hel"
            }) {
                break turn;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(15));
        };
    let summary = "Saved the draft. The reference file was unavailable.";
    e.report(
        Uuid::new_v4(),
        Some(&a.id),
        turn.request.id,
        json!({
            "outcome":"partial","summary":summary
        }),
    )
    .unwrap();
    let signal = one.join("finish-turn");
    fs::write(&signal, "settle this turn").unwrap();
    let run = settled(&svc, active["runId"].as_str().unwrap());
    assert_eq!(run["outcome"], "succeeded");
    assert_eq!(run["partial"], true);
    let history = svc.settings_history(partial_id).unwrap();
    assert_eq!(history["runs"][0]["hops"][0]["detail"], summary);
    assert_eq!(history["runs"][0]["partial"], true);
    fs::remove_file(&signal).unwrap();
    let waiting_id = "automation-waiting01";
    let mut waiting = decl.clone();
    waiting["id"] = waiting_id.into();
    waiting["steps"][0]["message"] = "wait".into();
    let pinned = amplefile_engine::Automations::declaration(waiting.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        waiting,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let run = svc.run(Uuid::new_v4(), "cli", waiting_id).unwrap();
    let start = Instant::now();
    let asking = loop {
        if let Some(turn) = e
            .list(None)
            .unwrap()
            .into_iter()
            .find(|turn| turn.request.prompt == "wait" && turn.status == TurnStatus::Running)
        {
            break turn;
        }
        assert!(start.elapsed() < super::fixture_timeout());
        std::thread::sleep(Duration::from_millis(15));
    };
    e.ask(
        Uuid::new_v4(),
        Some(&a.id),
        asking.request.id,
        "Which file format?",
        &[],
        "person",
    )
    .unwrap();
    let failed = settled(&svc, run["runId"].as_str().unwrap());
    assert_eq!(failed["outcome"], "failed");
    assert_eq!(
        failed["detail"],
        "The Worker request needs an answer in its Chat. This Automation ended here. Answering does not replay later steps."
    );
    assert_eq!(
        e.request(asking.request_id.as_deref().unwrap()).unwrap()["record"]["state"],
        "waiting"
    );
    let receipts = svc.receipts(Some(waiting_id)).unwrap();
    for outcome in ["accepted", "failed"] {
        let hop = receipts
            .iter()
            .find(|r| r["hopId"] == "write" && r["outcome"] == outcome)
            .unwrap();
        assert_eq!(hop["connectedFolderId"], a.id);
        if outcome == "failed" {
            assert_eq!(hop["checkpointIds"].as_array().unwrap().len(), 2);
            assert_eq!(hop["conversationId"], asking.request.chat_id);
        }
    }
    for step in ["deliver", "notify"] {
        let entries = receipts
            .iter()
            .filter(|r| r["scope"] == "hop" && r["hopId"] == step)
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["outcome"], "skipped");
        assert_eq!(entries[0]["failedHopId"], "write");
        assert_eq!(
            entries[0]["detail"],
            "Hop \"write\" failed, so this hop did not run."
        );
    }
    let mut wait = decl.clone();
    wait["steps"][0]["message"] = "wait".into();
    let next = amplefile_engine::Automations::declaration(wait.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        wait,
        next["digest"].as_str().unwrap(),
    )
    .unwrap();
    let r = svc.run(Uuid::new_v4(), "cli", id).unwrap();
    let held = r["runId"].as_str().unwrap();
    let repeating = Uuid::new_v4();
    let skipped = svc.run(repeating, "cli", id).unwrap();
    assert_eq!(skipped["outcome"], "skipped");
    assert_eq!(
        skipped["detail"],
        "Another run of this automation is already pending or active."
    );
    assert_ne!(skipped["runId"], held);
    assert_eq!(svc.run(repeating, "cli", id).unwrap(), skipped);
    assert_eq!(svc.run_status(held).unwrap()["outcome"], "accepted");
    let initial = svc.show(id).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        initial["declaration"].clone(),
        initial["digest"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(svc.run_status(held).unwrap()["outcome"], "accepted");
    let mut replacement = initial["declaration"].clone();
    replacement["title"] = "Replacement grant".into();
    let updated = amplefile_engine::Automations::declaration(replacement.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        replacement,
        updated["digest"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(svc.run_status(held).unwrap()["outcome"], "stopped");
    assert!(!svc.has_unsettled_work(&a.id));
    let another = svc.run(Uuid::new_v4(), "cli", id).unwrap();
    let held = another["runId"].as_str().unwrap();
    let deadline = Instant::now() + super::fixture_timeout();
    let active_task = loop {
        if let Some(turn) = e.list(None).unwrap().into_iter().find(|turn| {
            turn.status == TurnStatus::Running
                && turn.request.prompt == "wait"
                && turn.reply == "Hel"
        }) {
            break turn.request.id;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(15));
    };
    svc.stop(Uuid::new_v4(), "cli", held).unwrap();
    let stopped = settled(&svc, held);
    assert_eq!(stopped["outcome"], "stopped");
    assert_eq!(stopped["stoppedHopTaskIds"], json!([active_task]));
    let receipts = svc.receipts(Some(id)).unwrap();
    let cancelled = receipts
        .iter()
        .find(|r| r["runId"] == held && r["hopId"] == "write" && r["outcome"] == "stopped")
        .unwrap();
    assert_eq!(cancelled["connectedFolderId"], a.id);
    assert_eq!(cancelled["checkpointIds"].as_array().unwrap().len(), 2);
    for step in ["deliver", "notify"] {
        let entries = receipts
            .iter()
            .filter(|r| r["runId"] == held && r["scope"] == "hop" && r["hopId"] == step)
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["outcome"], "skipped");
        assert_eq!(entries[0]["detail"], "The run was stopped before this hop.");
    }
    svc.disable(Uuid::new_v4(), "cli", id).unwrap();
    assert_eq!(
        svc.run(Uuid::new_v4(), "cli", id).unwrap_err().to_string(),
        "This automation is off; enable it again to run it."
    );
    let deleted = Uuid::new_v4();
    let d = svc.delete(deleted, "cli", id).unwrap();
    assert_eq!(d["deleted"], true);
    assert_eq!(svc.delete(deleted, "cli", id).unwrap(), d);
    assert!(svc.show(id).is_err());
    let restored = Uuid::new_v4();
    let r = svc.restore_deleted(restored, "cli", deleted).unwrap();
    assert_eq!(r["health"], "disabled");
    assert_eq!(svc.restore_deleted(restored, "cli", deleted).unwrap(), r);
    assert_eq!(svc.show(id).unwrap()["grants"], json!([]));
    assert!(svc.run(Uuid::new_v4(), "cli", id).is_err());
    assert!(svc.restore_deleted(Uuid::new_v4(), "cli", deleted).is_err());
    let mut watch = decl.clone();
    watch["id"] = "automation-watch123".into();
    watch["trigger"] = json!({
        "kind": "files-changed",
        "connectedFolder": a.id,
        "watch": {
            "kind": "tree",
            "path": "",
            "recursive": false,
            "extensions": [".md"]
        },
        "debounceSeconds": 1,
        "cooldownMinutes": 0
    });
    watch["trigger"]["ifMissed"] = "run".into();
    watch["steps"] =
        json!([{"kind":"agent","id":"notify","message":"Files: {{trigger.changedFiles}}."}]);
    let wd = amplefile_engine::Automations::declaration(watch.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        watch.clone(),
        wd["digest"].as_str().unwrap(),
    )
    .unwrap();
    assert!(svc.has_active_triggers());
    svc.tick().unwrap();
    let snapshot = state.join("automations/folder-snapshots/automation-watch123.json");
    let original = fs::read(&snapshot).unwrap();
    let captured: Value = serde_json::from_slice(&original).unwrap();
    assert_eq!(captured["kind"], "amplefile.automation-folder-snapshot");
    let unchanged = fs::metadata(&snapshot).unwrap().modified().unwrap();
    svc.tick().unwrap();
    assert_eq!(
        fs::metadata(&snapshot).unwrap().modified().unwrap(),
        unchanged
    );
    fs::write(one.join("ignored.bin"), "ignored").unwrap();
    svc.tick().unwrap();
    fs::write(one.join("inbox.md"), "watched").unwrap();
    svc.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    svc.tick().unwrap();
    let accepted = svc
        .receipts(Some("automation-watch123"))
        .unwrap()
        .into_iter()
        .find(|r| r["scope"] == "run" && r["outcome"] == "accepted")
        .unwrap();
    assert_eq!(accepted["cause"]["changedPaths"], json!(["inbox.md"]));
    assert_eq!(
        settled(&svc, accepted["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    fs::rename(one.join("inbox.md"), one.join("renamed.md")).unwrap();
    svc.tick().unwrap();
    svc.disable(Uuid::new_v4(), "cli", "automation-watch123")
        .unwrap();
    assert!(svc.file_watch_status("automation-watch123").is_none());
    let watch_id = "automation-watch-state";
    let mut watched_subfolder = wd["declaration"].clone();
    watched_subfolder["id"] = json!(watch_id);
    watched_subfolder["trigger"]["watch"]["path"] = json!("Watched");
    fs::create_dir(one.join("Watched")).unwrap();
    let declaration =
        amplefile_engine::Automations::declaration(watched_subfolder.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        watched_subfolder,
        declaration["digest"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(
        svc.file_watch_status(watch_id).unwrap()["state"],
        "watching"
    );
    fs::rename(one.join("Watched"), one.join("Moved")).unwrap();
    assert!(svc.tick().is_err());
    let failed = svc.file_watch_status(watch_id).unwrap();
    assert_eq!(failed["state"], "error");
    assert!(failed["detail"].is_string());
    fs::rename(one.join("Moved"), one.join("Watched")).unwrap();
    svc.tick().unwrap();
    assert_eq!(
        svc.file_watch_status(watch_id).unwrap()["state"],
        "watching"
    );
    svc.disable(Uuid::new_v4(), "cli", watch_id).unwrap();
    assert!(!svc.has_active_triggers());
    // The enabled setting may be restored from the released store. A snapshot taken
    // before turn-off contains an ordinary metadata map from the same selector.
    fs::write(one.join("while-away.md"), "catch up").unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        watch.clone(),
        wd["digest"].as_str().unwrap(),
    )
    .unwrap();
    svc.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    svc.tick().unwrap();
    let catch_up = svc
        .receipts(Some("automation-watch123"))
        .unwrap()
        .into_iter()
        .find(|r| {
            r["scope"] == "run" && r["outcome"] == "accepted" && !r["cause"]["catchUp"].is_null()
        })
        .unwrap();
    assert_eq!(catch_up["cause"]["changedPaths"], json!(["while-away.md"]));
    assert_eq!(catch_up["cause"]["catchUp"]["reason"], "off");
    assert_eq!(
        settled(&svc, catch_up["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    let displayed = svc.settings_history("automation-watch123").unwrap();
    assert_eq!(
        displayed["lastCatchUp"]["count"],
        catch_up["cause"]["catchUp"]["count"]
    );
    assert_eq!(displayed["lastCatchUp"]["at"], catch_up["at"]);
    // Simulate a crash before the post-run observer could save and clear the marker.
    assert!(snapshot.with_extension("running").exists());
    svc.disable(Uuid::new_v4(), "cli", "automation-watch123")
        .unwrap();
    fs::write(
        one.join("interrupted-output.md"),
        "placed by the interrupted run",
    )
    .unwrap();
    svc.enable(Uuid::new_v4(), "cli", watch, wd["digest"].as_str().unwrap())
        .unwrap();
    svc.tick().unwrap();
    assert!(!snapshot.with_extension("running").exists());
    let saved: Value = serde_json::from_slice(&fs::read(&snapshot).unwrap()).unwrap();
    assert!(saved["owed"].is_null());
    assert!(saved["snapshot"]["entries"]["interrupted-output.md"].is_string());
    svc.disable(Uuid::new_v4(), "cli", "automation-watch123")
        .unwrap();
    assert!(snapshot.is_file());
    svc.delete(Uuid::new_v4(), "cli", "automation-watch123")
        .unwrap();
    assert!(!snapshot.exists());
    assert!(!snapshot.with_extension("running").exists());
    println!(
        "PASS released folder-snapshot format, catch-up after turn-off, idle ticks without a disk write, and suppression of interrupted run output."
    );
    let mut pw = wd["declaration"].clone();
    pw["id"] = "automation-lineage01".into();
    let sum = amplefile_engine::Automations::declaration(pw.clone()).unwrap();
    svc.enable(Uuid::new_v4(), "cli", pw, sum["digest"].as_str().unwrap())
        .unwrap();
    svc.tick().unwrap();
    let mut writes = decl.clone();
    writes["id"] = "automation-recorded01".into();
    writes["steps"] = json!([
        {
            "kind": "chat",
            "id": "write",
            "connectedFolder": a.id,
            "message": "write two files and report one"
        }
    ]);
    let sum = amplefile_engine::Automations::declaration(writes.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        writes,
        sum["digest"].as_str().unwrap(),
    )
    .unwrap();
    let run_files = svc
        .run(Uuid::new_v4(), "cli", "automation-recorded01")
        .unwrap();
    assert_eq!(
        settled(&svc, run_files["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    fs::rename(one.join("generated.md"), one.join("renamed-output.md")).unwrap();
    svc.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    svc.tick().unwrap();
    let follow = svc
        .receipts(Some("automation-lineage01"))
        .unwrap()
        .into_iter()
        .find(|r| r["scope"] == "run" && r["outcome"] == "accepted")
        .unwrap();
    assert_eq!(follow["cause"]["changedPaths"], json!(["outside.md"]));
    assert_eq!(follow["cause"]["followUp"]["count"], 1);
    assert_eq!(
        settled(&svc, follow["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    svc.disable(Uuid::new_v4(), "cli", "automation-lineage01")
        .unwrap();
    println!(
        "PASS a renamed file produced by the harness does not retrigger the watch; unreported files produce one follow-up."
    );
    let watched_name = one.join("vacated.md");
    let safe_save = one.join("safe-save.md");
    fs::write(&watched_name, b"move this out of the watch").unwrap();
    fs::write(&safe_save, b"ordinary document").unwrap();
    fs::create_dir(one.join("Archive")).unwrap();
    let mut vacated_watch = wd["declaration"].clone();
    vacated_watch["id"] = "automation-vacated01".into();
    let pinned = amplefile_engine::Automations::declaration(vacated_watch.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        vacated_watch,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let mut mover = decl.clone();
    mover["id"] = "automation-mover001".into();
    mover["steps"] = json!([{"kind":"chat","id":"work","connectedFolder":a.id,"message":"finish on signal vacate"}]);
    let pinned = amplefile_engine::Automations::declaration(mover.clone()).unwrap();
    svc.enable(
        Uuid::new_v4(),
        "cli",
        mover,
        pinned["digest"].as_str().unwrap(),
    )
    .unwrap();
    let active = svc
        .run(Uuid::new_v4(), "cli", "automation-mover001")
        .unwrap();
    let deadline = Instant::now() + super::fixture_timeout();
    let task =
        loop {
            if let Some(turn) = e.list(None).unwrap().into_iter().find(|turn| {
                turn.request.prompt == "finish on signal vacate" && turn.reply == "Hel"
            }) {
                break turn.request.id;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(15));
        };
    let moved =
        amplefile_core::move_entry(&state, &a, Path::new("vacated.md"), Path::new("Archive"))
            .unwrap();
    svc.note_moved_files(&a.id, Some(task), &[one.join(moved.path)]);
    fs::write(&watched_name, b"unattributed arrival").unwrap();
    fs::write(one.join("safe-save.tmp"), b"new bytes in the same document").unwrap();
    fs::rename(one.join("safe-save.tmp"), &safe_save).unwrap();
    fs::write(&signal, b"done").unwrap();
    assert_eq!(
        settled(&svc, active["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    fs::remove_file(&signal).unwrap();
    svc.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1050));
    svc.tick().unwrap();
    let follow = svc
        .receipts(Some("automation-vacated01"))
        .unwrap()
        .into_iter()
        .find(|receipt| receipt["scope"] == "run" && receipt["outcome"] == "accepted")
        .unwrap();
    assert_eq!(follow["cause"]["changedPaths"], json!(["vacated.md"]));
    assert_eq!(follow["cause"]["followUp"]["count"], 1);
    assert_eq!(
        settled(&svc, follow["runId"].as_str().unwrap())["outcome"],
        "succeeded"
    );
    assert_eq!(
        fs::read(one.join("Archive/vacated.md")).unwrap(),
        b"move this out of the watch"
    );
    assert_eq!(fs::read(&watched_name).unwrap(), b"unattributed arrival");
    svc.disable(Uuid::new_v4(), "cli", "automation-vacated01")
        .unwrap();
    let mut once = decl.clone();
    once["id"] = "automation-onetime1".into();
    once["steps"] = json!([{"id":"notify","kind":"agent","message":"One time"}]);
    for days in [-1, 11 * 366] {
        let at = chrono::Utc::now() + chrono::Duration::days(days);
        once["trigger"] = json!({"kind":"at","at":at.to_rfc3339(),"ifMissed":"run"});
        let sum = amplefile_engine::Automations::declaration(once.clone()).unwrap();
        assert_eq!(
            svc.enable(
                Uuid::new_v4(),
                "cli",
                once.clone(),
                sum["digest"].as_str().unwrap()
            )
            .unwrap_err()
            .to_string(),
            "Automation one-time trigger must be in the future, and at most ten years ahead, when it is enabled."
        );
    }
    let scheduled = chrono::Utc::now() + chrono::Duration::seconds(2);
    once["trigger"] = json!({"kind":"at","at":scheduled.to_rfc3339(),"ifMissed":"run"});
    let sum = amplefile_engine::Automations::declaration(once.clone()).unwrap();
    svc.enable(Uuid::new_v4(), "cli", once, sum["digest"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        svc.details("automation-onetime1").unwrap()["nextScheduledAt"].as_str(),
        Some(
            scheduled
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                .as_str()
        )
    );
    while chrono::Utc::now() < scheduled {
        std::thread::sleep(Duration::from_millis(15));
    }
    svc.tick().unwrap();
    let claim = svc.show("automation-onetime1").unwrap()["atOccurrence"]["runId"]
        .as_str()
        .unwrap()
        .to_owned();
    let terminal = settled(&svc, &claim);
    assert_eq!(terminal["outcome"], "succeeded");
    let occurrence =
        svc.show("automation-onetime1").unwrap()["atOccurrence"]["occurrenceId"].clone();
    assert!(occurrence.is_string());
    assert_eq!(terminal["occurrenceId"], occurrence);
    let check_completion = |service: &amplefile_engine::Automations| {
        let rows = service.receipts(Some("automation-onetime1")).unwrap();
        let completed = rows
            .iter()
            .filter(|r| r["scope"] == "automation" && r["outcome"] == "completed")
            .collect::<Vec<_>>();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0]["scheduledRunId"], claim);
        assert_eq!(completed[0]["occurrenceId"], occurrence);
    };
    check_completion(&svc);
    assert_eq!(
        svc.run(Uuid::new_v4(), "cli", "automation-onetime1")
            .unwrap_err()
            .to_string(),
        "This one-time automation is completed; its scheduled occurrence has already been consumed."
    );
    let summaries = svc.settings_summaries().unwrap();
    let finished = summaries
        .iter()
        .find(|row| row["automationId"] == "automation-onetime1")
        .unwrap();
    assert!(finished.get("nextScheduledAt").is_none());
    assert_eq!(finished["health"], "completed");
    assert_eq!(finished["lastRun"]["outcome"], "succeeded");
    assert!(finished["lastRun"]["startedAt"].is_string());
    assert!(finished["nextScheduledAt"].is_null());
    svc.tick().unwrap();
    assert_eq!(
        svc.receipts(Some("automation-onetime1"))
            .unwrap()
            .iter()
            .filter(|r| r["scope"] == "run" && r["outcome"] == "accepted")
            .count(),
        1
    );
    println!(
        "PASS top-level file watch, extension filter, debounced exact changed path, one-time occurrence claim and manual-only scheduler idle."
    );
    svc.shutdown();
    e.shutdown();
    drop(svc);
    drop(e);
    let journal = state.join("automations/receipts.jsonl");
    // Simulate losing only the lifecycle receipt. One restart repairs it,
    // the next leaves it alone. Neither can execute the scheduled task.
    let before_completion = fs::read_to_string(&journal)
        .unwrap()
        .lines()
        .filter(|line| serde_json::from_str::<Value>(line).unwrap()["scheduledRunId"] != claim)
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&journal, format!("{before_completion}\n")).unwrap();
    for _ in 0..2 {
        let engine = Engine::open_with_programs(&state, paths.clone()).unwrap();
        let service = amplefile_engine::Automations::open(&state, engine.clone()).unwrap();
        service.tick().unwrap();
        check_completion(&service);
        assert_eq!(
            service
                .receipts(Some("automation-onetime1"))
                .unwrap()
                .iter()
                .filter(|row| row["scope"] == "run" && row["outcome"] == "accepted")
                .count(),
            1
        );
        service.shutdown();
        engine.shutdown();
    }
    // Rewind to a crash just after the scheduled run's accepted receipt was
    // written, before the schedule claim and before the first hop.
    let journal_before_claim = fs::read_to_string(&journal)
        .unwrap()
        .lines()
        .filter(|line| {
            let row: Value = serde_json::from_str(line).unwrap();
            row["runId"] != claim || (row["scope"] == "run" && row["outcome"] == "accepted")
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&journal, format!("{journal_before_claim}\n")).unwrap();
    let mut resume = run;
    resume["runId"] = "run-interrupted".into();
    resume["outcome"] = "accepted".into();
    writeln!(
        fs::OpenOptions::new().append(true).open(journal).unwrap(),
        "{resume}"
    )
    .unwrap();
    let storage = state.join("automations/automations.json");
    let mut before_claim: Value = serde_json::from_slice(&fs::read(&storage).unwrap()).unwrap();
    let item = before_claim["automations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["declaration"]["id"] == "automation-onetime1")
        .unwrap();
    item["health"] = "enabled".into();
    item.as_object_mut().unwrap().remove("atOccurrence");
    fs::write(&storage, serde_json::to_vec(&before_claim).unwrap()).unwrap();
    let e = Engine::open_with_programs(&state, paths).unwrap();
    let s = amplefile_engine::Automations::open(&state, e.clone()).unwrap();
    assert_eq!(
        s.run_status("run-interrupted").unwrap()["outcome"],
        "interrupted"
    );
    assert_eq!(s.run_status(&claim).unwrap()["outcome"], "interrupted");
    let recovered = s.show("automation-onetime1").unwrap();
    assert_eq!(recovered["health"], "completed");
    assert_eq!(recovered["atOccurrence"]["runId"], claim);
    assert!(recovered["atOccurrence"]["finishedAt"].is_string());
    s.tick().unwrap();
    let recovered_receipts = s.receipts(Some("automation-onetime1")).unwrap();
    check_completion(&s);
    assert_eq!(
        recovered_receipts
            .iter()
            .filter(|r| r["scope"] == "run" && r["outcome"] == "accepted")
            .count(),
        1
    );
    assert!(recovered_receipts.iter().all(|r| r["scope"] != "hop"));
    let removal = "automation-removal01";
    let mut uses_b = decl;
    uses_b["id"] = removal.into();
    uses_b["steps"][0]["message"] = "wait".into();
    let sum = amplefile_engine::Automations::declaration(uses_b.clone()).unwrap();
    s.enable(
        Uuid::new_v4(),
        "cli",
        uses_b,
        sum["digest"].as_str().unwrap(),
    )
    .unwrap();
    let running = s.run(Uuid::new_v4(), "cli", removal).unwrap();
    let run_id = running["runId"].as_str().unwrap();
    let deadline = Instant::now() + super::fixture_timeout();
    loop {
        let waiting = e.list(None).unwrap().into_iter().any(|turn| {
            turn.status == TurnStatus::Running
                && turn.request.prompt == "wait"
                && turn.reply == "Hel"
        });
        if waiting {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(!e.has_unsettled_work(&b.id));
    s.with_folder_removal(&b.id, || {
        amplefile_core::unregister_folder(&state, &b).map_err(std::io::Error::from)
    })
    .unwrap();
    assert_eq!(s.run_status(run_id).unwrap()["outcome"], "stopped");
    let suspended = s.show(removal).unwrap();
    assert_eq!(suspended["health"], "suspended");
    assert_eq!(
        s.run(Uuid::new_v4(), "cli", removal)
            .unwrap_err()
            .to_string(),
        "This automation is suspended because a referenced Connected Folder was removed; enable it again to resume."
    );
    assert_eq!(
        suspended["suspension"]["missingConnectedFolderIds"],
        json!([b.id])
    );
    assert!(
        amplefile_core::Registry::load(&state)
            .unwrap()
            .select(&b.id)
            .is_err()
    );
    assert!(two.join("Inbox/meeting.txt").is_file());
    let returned = amplefile_core::Registry::connect(&state, &two).unwrap();
    assert_eq!(returned.id, b.id);
    s.note_folder_registered(&returned.id).unwrap();
    s.note_folder_registered(&returned.id).unwrap();
    let projection = s.show(removal).unwrap();
    assert_eq!(projection["health"], "suspended");
    assert_eq!(
        projection["suspension"]["reRegisteredConnectedFolderIds"],
        json!([b.id])
    );
    assert_eq!(
        s.receipts(Some(removal))
            .unwrap()
            .iter()
            .filter(|row| row["outcome"] == "re-registered")
            .count(),
        1
    );
    assert!(s.run(Uuid::new_v4(), "cli", removal).is_err());
    s.shutdown();
    e.shutdown();
    println!(
        "PASS digest-pinned Automation, ordered Worker/file/Agent steps, additive History-pinned handoff, dedup, stop and interrupted restart."
    );
}
