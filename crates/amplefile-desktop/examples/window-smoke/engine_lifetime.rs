//! Exercise the Engine process and kernel-held desktop ownership independently
//! of display timing. Only the owners and providers in this fixture are killed.
use super::*;
use amplefile_engine::{EngineOperation, Harness, TurnRequest, TurnStatus};
use amplefile_host::{HostClient, ManagementAct, Surface};

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn hold(state: &Path, ready: &Path, launch: bool) -> Result<()> {
    amplefile_host::own_desktop_session(state)?;
    if launch {
        HostClient::launch(state)?;
    }
    fs::write(ready, "ready")?;
    loop {
        thread::park();
    }
}

fn owner(state: &Path, marker: &Path) -> Result<Process> {
    let child = Process(
        Command::new(env::current_exe()?)
            .arg("--hold-test-desktop")
            .arg(state)
            .arg(marker)
            .spawn()?,
    );
    wait_until(|| marker.is_file(), "private desktop acquired its lease")?;
    Ok(child)
}

fn host(binary: &Path, root: &Path, managed: bool) -> Result<(Process, HostClient)> {
    let state = root.join("state");
    let mut cmd = fixture_command(binary, root)?;
    cmd.arg(if managed {
        "--desktop-state-root"
    } else {
        "--state-root"
    })
    .arg(&state);
    let child = Process(cmd.spawn()?);
    wait_until(
        || HostClient::connect(&state).is_ok(),
        "private Engine ready",
    )?;
    Ok((child, HostClient::connect(&state)?))
}

fn fixture_command(binary: &Path, root: &Path) -> Result<Command> {
    let mut cmd = Command::new(binary);
    cmd.env("HOME", root.join("home"))
        .env(
            "PATH",
            env::join_paths([root.join("bin"), PathBuf::from("/usr/bin")])?,
        )
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY");
    Ok(cmd)
}

fn race_reopen(binary: &Path, root: &Path, state: &Path) -> Result<()> {
    let helper = root.join("bin/desktop-fixture");
    fs::copy(env::current_exe()?, &helper)?;
    symlink(binary.canonicalize()?, root.join("bin/amplefile-engine"))?;
    let mut owner = owner(state, &root.join("race-original"))?;
    let (mut original, _) = host(binary, root, true)?;
    for round in 0..5 {
        let next = root.join(format!("racing-owner-{round}"));
        drop(owner);
        // Simultaneously retiring and reopening can reuse the old server or
        // start another. In both orders the real launch path must answer.
        owner = Process(
            fixture_command(&helper, root)?
                .arg("--hold-test-desktop")
                .arg(state)
                .arg(&next)
                .arg("--launch")
                .spawn()?,
        );
        wait_until(|| next.exists(), "reopening app reached the Engine")?;
        HostClient::connect(state)?;
    }
    drop(owner);
    wait_until(
        || !state.join("native-host/session").exists(),
        "final racing host releases its profile",
    )?;
    retired(&mut original, state)?;
    Ok(())
}

fn retired(child: &mut Process, state: &Path) -> Result<()> {
    wait_until(
        || child.0.try_wait().ok().flatten().is_some(),
        "idle Engine retirement",
    )?;
    assert!(child.0.wait()?.success());
    assert!(!state.join("native-host/session").exists());
    assert!(!state.join("native-host/cli-session").exists());
    Ok(())
}

fn enable(
    window: &HostClient,
    root: &Path,
    folder: &str,
    id: &str,
    trigger: Value,
    message: &str,
) -> Result<()> {
    let proposal = root.join(format!("{id}.json"));
    let decl = json!({"kind":"amplefile.automation","version":6,"id":id,"createdBy":"human","createdAt":"2025-01-01T00:00:00.000Z","title":"Fixture run","trigger":trigger,"steps":[{"kind":"chat","id":"work","connectedFolder":folder,"message":message,"model":{"provider":"claudeAgent","id":"smoke-model"}}]});
    fs::write(&proposal, serde_json::to_vec(&decl)?)?;
    window.management(
        Uuid::new_v4(),
        ManagementAct::EnableAutomation { proposal },
        Surface::Cli,
    )?;
    Ok(())
}

fn health(window: &HostClient, id: &str) -> Result<String> {
    let value = window.management(
        Uuid::new_v4(),
        ManagementAct::ShowAutomation { id: id.into() },
        Surface::Cli,
    )?;
    Ok(value["automation"]["health"]
        .as_str()
        .ok_or_else(|| format!("No automation health: {value}"))?
        .into())
}

// A disk can recover after the desktop is gone. Interrupt two distinct
// settlement writes, repair them, then verify the exact result after restart.
fn recover_storage(
    binary: &Path,
    root: &Path,
    state: &Path,
    folder: &Path,
    folder_id: &str,
) -> Result<()> {
    let desktop = owner(state, &root.join("storage-owner"))?;
    let (mut engine, app) = host(binary, root, true)?;
    let gate = root.join("home/release-turn");
    fs::remove_file(&gate)?;
    let id = Uuid::new_v4();
    let chat = "chat-save-after-crash";
    let turn = app.start_worker(
        TurnRequest {
            id,
            chat_id: chat.into(),
            cwd: folder.into(),
            harness: Harness::ClaudeCode,
            prompt: "Wait across closed windows".into(),
            model: Some("smoke-model".into()),
        },
        folder_id,
    )?;
    let marker = state.join("native-engine-v1/running").join(id.to_string());
    fs::remove_file(&marker)?;
    fs::create_dir(&marker)?;
    let journal = state.join("requests/requests.jsonl");
    let backup = root.join("request-journal-backup");
    fs::rename(&journal, &backup)?;
    fs::create_dir(&journal)?;
    drop(desktop);
    fs::write(gate, b"release")?;
    let reply = "The native window received this reply.";
    wait_until(
        || {
            app.get(id).is_ok_and(|r| {
                r.status == TurnStatus::Running
                    && r.reply == reply
                    && r.error.as_deref().is_some_and(|e| e.contains("Retrying"))
            })
        },
        "result waiting for durable storage",
    )?;
    thread::sleep(Duration::from_millis(750));
    assert!(engine.0.try_wait()?.is_none());
    fs::remove_dir(marker)?;
    let pending = state.join("native-engine-v1/request-transaction.json");
    wait_until(
        || pending.is_file(),
        "request update journaled before its failing append",
    )?;
    fs::remove_dir(&journal)?;
    fs::rename(backup, &journal)?;
    retired(&mut engine, state)?;
    assert!(!pending.exists());
    let (mut next, app) = host(binary, root, false)?;
    let saved = app.get(id)?;
    assert_eq!(saved.status, TurnStatus::Succeeded);
    assert_eq!(saved.reply, reply);
    assert!(saved.error.is_none());
    let request = app.request_read(Uuid::new_v4(), root, turn.request_id.as_deref())?;
    assert_eq!(request["request"]["state"], "done", "{request}");
    let messages = amplefile_core::read_chat(folder, chat)?;
    assert_eq!(
        messages
            .iter()
            .filter(|m| m.role == "assistant" && m.content == reply)
            .count(),
        1
    );
    let terminal = fs::read_to_string(state.join("turns/turns.jsonl"))?;
    let rows = terminal
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    assert_eq!(
        rows.iter()
            .filter(|r| r["turnId"] == id.to_string() && r["status"] == "succeeded")
            .count(),
        1
    );
    app.shutdown()?;
    retired(&mut next, state)?;
    Ok(())
}

pub fn scenario(binary: &Path, root: &Path) -> Result<()> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let state = root.join("state");
    let folder = root.join("Working Folder");
    // A used directory may contain a different person's profile.
    for p in [&state, &folder, &root.join("bin"), &root.join("home")] {
        fs::create_dir(p)?;
    }
    let reference = amplefile_core::Registry::connect(&state, &folder)?;
    symlink(env::current_exe()?, root.join("bin/claude"))?;
    let owner_a = owner(&state, &root.join("owner-a"))?;
    let owner_b = owner(&state, &root.join("owner-b"))?;
    let (mut initial, window) = host(binary, &root, true)?;
    let original_session = fs::read(state.join("native-host/session"))?;
    drop(owner_a);
    thread::sleep(Duration::from_millis(400));
    assert!(initial.0.try_wait()?.is_none());
    let request = TurnRequest {
        id: Uuid::new_v4(),
        chat_id: "chat-crash-drain".into(),
        cwd: folder.clone(),
        harness: Harness::ClaudeCode,
        prompt: "Wait across closed windows".into(),
        model: Some("smoke-model".into()),
    };
    let parent = window.start_worker(request, &reference.id)?;
    let run=window.engine_operation(Uuid::new_v4(),Some(&reference.id),EngineOperation::JobStart {
        task:parent.request.id, command:"while test ! -f finish-job; do sleep 0.05; done; printf 'background result'; printf done > completed.txt".into(),name:Some("Fixture job".into()),cwd:None,timeout:Some(30),interactive:false,service:false,
    })?;
    let job = run["job"]["jobId"]
        .as_str()
        .ok_or("Missing job ID")?
        .to_owned();
    let scheduled = "automation-87654321";
    let due = chrono::Utc::now() + chrono::Duration::seconds(2);
    enable(
        &window,
        &root,
        &reference.id,
        scheduled,
        json!({"kind":"at","at":due.to_rfc3339(),"ifMissed":"run"}),
        "Record a scheduled delivery",
    )?;
    drop(owner_b);
    fs::write(root.join("home/release-turn"), "")?;
    wait_until(
        || {
            window
                .get(parent.request.id)
                .is_ok_and(|r| r.status == TurnStatus::Succeeded)
        },
        "parent completes after both desktop owners die",
    )?;
    thread::sleep(Duration::from_millis(400));
    assert!(
        initial.0.try_wait()?.is_none(),
        "background job lost its Engine"
    );
    // The two-second scheduler must pass the due slot while there is no owner.
    let after_tick = due + chrono::Duration::milliseconds(2200);
    thread::sleep(
        (after_tick - chrono::Utc::now())
            .to_std()
            .unwrap_or_default(),
    );
    assert_eq!(health(&window, scheduled)?, "enabled");
    let replacement = owner(&state, &root.join("owner-replacement"))?;
    assert_eq!(
        original_session,
        fs::read(state.join("native-host/session"))?
    );
    assert_eq!(
        HostClient::connect(&state)?.get(parent.request.id)?.status,
        TurnStatus::Succeeded
    );
    wait_until(
        || health(&window, scheduled).is_ok_and(|h| h == "completed"),
        "reattached scheduler admits the missed occurrence",
    )?;
    drop(replacement);
    fs::write(folder.join("finish-job"), "")?;
    retired(&mut initial, &state)?;
    assert_eq!(fs::read(folder.join("completed.txt"))?, b"done");
    let third = owner(&state, &root.join("owner-third"))?;
    let (mut next, app) = host(binary, &root, true)?;
    assert_ne!(
        original_session,
        fs::read(state.join("native-host/session"))?
    );
    let job_result = app.engine_operation(
        Uuid::new_v4(),
        Some(&reference.id),
        EngineOperation::JobShow { job },
    )?;
    assert_eq!(job_result["job"]["exitCode"], 0);
    assert_eq!(job_result["job"]["history"]["status"], "captured");
    assert_eq!(job_result["job"]["delivery"]["by"], "follow_up");
    let turns = app.list(Some("chat-crash-drain"))?;
    assert_eq!(
        turns.len(),
        2,
        "one parent turn and exactly one continuation"
    );
    assert!(
        turns
            .iter()
            .all(|r| r.status == TurnStatus::Succeeded && !r.reply.is_empty())
    );
    fs::remove_file(root.join("home/release-turn"))?;
    let automation = "automation-12345678";
    enable(
        &app,
        &root,
        &reference.id,
        automation,
        json!({"kind":"manual"}),
        "Wait across closed windows",
    )?;
    let run = app.management(
        Uuid::new_v4(),
        ManagementAct::RunAutomation {
            id: automation.into(),
        },
        Surface::Cli,
    )?;
    let run_id = run["run"]["runId"]
        .as_str()
        .ok_or_else(|| format!("No accepted run: {run}"))?
        .to_owned();
    drop(third);
    thread::sleep(Duration::from_millis(350));
    assert!(next.0.try_wait()?.is_none());
    fs::write(root.join("home/release-turn"), "")?;
    retired(&mut next, &state)?;
    let (mut standalone, headless) = host(binary, &root, false)?;
    let prior_session = headless.management(
        Uuid::new_v4(),
        ManagementAct::AutomationStatus {
            id: automation.into(),
            run: Some(run_id.clone()),
        },
        Surface::Cli,
    );
    assert!(matches!(prior_session, Err(error) if error.kind() == io::ErrorKind::NotFound));
    let journal = headless.management(
        Uuid::new_v4(),
        ManagementAct::AutomationReceipts {
            id: Some(automation.into()),
        },
        Surface::Cli,
    )?;
    let records = journal["receipts"]
        .as_array()
        .ok_or("Missing Automation receipts")?;
    let matching: Vec<_> = records
        .iter()
        .filter(|row| row["scope"] == "run" && row["runId"] == run_id)
        .collect();
    assert_eq!(matching.len(), 2, "{journal}");
    // The management projection returns the latest receipt first.
    assert_eq!(matching[0]["outcome"], "succeeded");
    assert_eq!(matching[1]["outcome"], "accepted");
    let fourth = owner(&state, &root.join("owner-fourth"))?;
    drop(fourth);
    thread::sleep(Duration::from_millis(400));
    assert!(
        standalone.0.try_wait()?.is_none(),
        "explicit standalone server stopped"
    );
    let gate = root.join("home/release-turn");
    fs::remove_file(&gate)?;
    let quitting = headless.start_worker(
        TurnRequest {
            id: Uuid::new_v4(),
            chat_id: "chat-explicit-quit".into(),
            cwd: folder.clone(),
            harness: Harness::ClaudeCode,
            prompt: "Crash continuity: Wait across closed windows".into(),
            model: Some("smoke-model".into()),
        },
        &reference.id,
    )?;
    wait_until(
        || root.join("home/turn-started").exists(),
        "Worker started before explicit Quit",
    )?;
    headless.shutdown()?;
    retired(&mut standalone, &state)?;
    let (mut next, reader) = host(binary, &root, false)?;
    assert_eq!(reader.get(quitting.request.id)?.status, TurnStatus::Stopped);
    reader.shutdown()?;
    retired(&mut next, &state)?;
    fs::write(gate, b"ready")?;
    recover_storage(binary, &root, &state, &folder, &reference.id)?;
    race_reopen(binary, &root, &state)?;
    let result = json!({"recoveredStorageWithoutReattachment":{"requestState":"done","terminalRecords":1,"assistantMessages":1},"schedulerPausedWhileDetachedAndResumed":true,"reopenRacingRetirement":5,"twoOwners":true,"reattachedDuringJob":true,"jobExitCode":0,"jobHistory":"captured","parentAndContinuation":turns.len(),"automationOutcome":matching[0]["outcome"],"standaloneQuit":true,"explicitQuitDuringWorker":"stopped","sessionRemovedAtEveryExit":true});
    fs::write(
        root.join("engine-lifetime.json"),
        serde_json::to_vec_pretty(&result)?,
    )?;
    println!("{result}");
    Ok(())
}
