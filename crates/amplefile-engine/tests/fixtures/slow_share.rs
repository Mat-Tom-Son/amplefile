use super::*;
use sha2::{Digest, Sha256};
use std::{
    io::BufRead,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

pub(super) fn run() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let executable = env::current_exe().unwrap();
    // The real transport only loads a verified sibling binary, so put both
    // copies in a disposable installation directory.
    for name in ["engine-test", "amplefile-wayland"] {
        fs::hard_link(&executable, dir.join(name))
            .or_else(|_| fs::copy(&executable, dir.join(name)).map(drop))
            .unwrap();
    }
    let digest = Sha256::digest(fs::read(&executable).unwrap());
    let manifest = json!({
        "schema": "amplefile.wayland-helper-source.v1",
        "protocolVersion": 1,
        "target": "x86_64-unknown-linux-gnu",
        "binarySha256": format!("{digest:x}"),
    });
    fs::write(dir.join("wayland-helper.json"), manifest.to_string()).unwrap();
    assert!(
        Command::new(dir.join("engine-test"))
            .arg("slow-share-stop")
            .current_dir(dir)
            .env("XDG_SESSION_TYPE", "wayland")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
            .status()
            .unwrap()
            .success()
    );
}

fn shared_root_result(reply: &Value) -> Value {
    let text = reply["content"][0]["text"].as_str().unwrap();
    let result = &reply["structuredContent"];
    if let Some(root) = result["roots"].as_array().and_then(|roots| roots.first()) {
        let reference = root["ref"].as_str().unwrap();
        let mut lines = text.lines();
        assert_eq!(
            lines.next().unwrap(),
            format!(
                "{reference} shared_screen: Shared screen. Use observe_ui with this exact root. This is a monitor, not an application window."
            )
        );
        assert_eq!(lines.next(), result["detail"].as_str());
        assert_eq!(lines.next(), None);
    } else {
        assert!(text.starts_with("No roots"), "{text}");
    }
    result.clone()
}

pub(super) fn exercise_stop() {
    let dir = env::current_dir().unwrap();
    let state = dir.join("state");
    let work = dir.join("work");
    fs::create_dir(&work).unwrap();
    let folder = amplefile_core::Registry::connect(&state, &work).unwrap();
    // An unpinned Automation resolves its model through the provider catalog.
    // Keep that discovery on the scripted peer even on a developer's machine.
    let providers = Harness::ALL
        .into_iter()
        .map(|harness| {
            (
                harness.id().to_owned(),
                json!({"enabled": harness == Harness::Codex}),
            )
        })
        .collect::<serde_json::Map<_, _>>();
    let settings = state.join("engine/userdata");
    fs::create_dir_all(&settings).unwrap();
    fs::write(
        settings.join("settings.json"),
        json!({"providerInstances": providers}).to_string(),
    )
    .unwrap();
    let engine = Engine::open_with_programs(
        &state,
        HashMap::from([(Harness::Codex, env::current_exe().unwrap())]),
    )
    .unwrap();
    let shared_roots = |engine: &Engine, task| {
        let reply = engine
            .harness_tool(
                task,
                Uuid::new_v4(),
                "find_roots".into(),
                json!({"kind":"shared_screen"}),
            )
            .unwrap();
        shared_root_result(&reply)
    };
    let automations = amplefile_engine::Automations::open(&state, engine.clone()).unwrap();
    for owner_kind in ["worker", "agent", "automation"] {
        let (owner, run) = if owner_kind == "automation" {
            let id = "automation-share-stop";
            let document = json!({
                "kind":"amplefile.automation","version":6,"id":id,"createdBy":"human",
                "createdAt":"2025-01-01T00:00:00.000Z","title":"Share test",
                "trigger":{"kind":"manual"},
                "steps":[{"kind":"chat","id":"work","connectedFolder":folder.id,"message":"wait"}]
            });
            let pinned = amplefile_engine::Automations::declaration(document.clone()).unwrap();
            automations
                .enable(
                    Uuid::new_v4(),
                    "cli",
                    document,
                    pinned["digest"].as_str().unwrap(),
                )
                .unwrap();
            let run = automations.run(Uuid::new_v4(), "cli", id).unwrap();
            assert_eq!(run["outcome"], "accepted");
            let run_id = run["runId"].as_str().unwrap();
            let deadline = Instant::now() + super::fixture_timeout();
            let task = loop {
                if let Some(turn) = engine
                    .list(None)
                    .unwrap()
                    .into_iter()
                    .find(|turn| turn.status == TurnStatus::Running && turn.reply == "Hel")
                {
                    assert_eq!(turn.request.harness, Harness::Codex);
                    break turn.request.id;
                }
                let status = automations.run_status(run_id).unwrap();
                assert_eq!(status["outcome"], "accepted", "{status}");
                assert!(
                    Instant::now() < deadline,
                    "Automation did not start its Chat: {status}"
                );
                thread::sleep(Duration::from_millis(10));
            };
            (task, Some(run_id.to_owned()))
        } else {
            let mut turn = request(&work, Harness::Codex, "wait");
            turn.chat_id = format!("share-owner-{owner_kind}");
            let owner = turn.id;
            if owner_kind == "agent" {
                engine.start_agent(turn, "popover", None).unwrap();
            } else {
                engine.start_worker(turn, &folder.id).unwrap();
            }
            (owner, None)
        };
        wait(&engine, owner, |r| r.reply == "Hel");
        engine.computer_controls().start_sharing().unwrap();
        assert_eq!(shared_roots(&engine, owner)["totalMatches"], 1);
        thread::scope(|scope| {
            let stop = scope.spawn(|| {
                if let Some(run) = &run {
                    automations.stop(Uuid::new_v4(), "cli", run).map(drop)
                } else if owner_kind == "agent" {
                    engine.stop_agent(&owner.to_string()).map(drop)
                } else {
                    engine.stop(owner).map(drop)
                }
                .unwrap();
            });
            let stopping = dir.join("helper-stopping");
            let deadline = Instant::now() + super::fixture_timeout();
            while !stopping.is_file() {
                assert!(Instant::now() < deadline, "helper did not receive SIGTERM");
                thread::sleep(Duration::from_millis(10));
            }
            let (tx, rx) = mpsc::channel();
            let (engine, work, folder, automations, run) =
                (&engine, &work, &folder, &automations, &run);
            let admission = scope.spawn(move || {
                if let Some(run) = run {
                    assert!(automations.has_unsettled_work(&folder.id));
                    assert_eq!(automations.run_status(run).unwrap()["outcome"], "accepted");
                }
                let mut next = request(work, Harness::Codex, "wait");
                next.chat_id = format!("share-observer-{owner_kind}");
                assert_eq!(
                    engine.computer_controls().status()["computerSession"]["state"],
                    "idle"
                );
                let owner = engine.get(owner).unwrap();
                assert_eq!(
                    engine
                        .request(owner.request_id.as_deref().unwrap())
                        .unwrap()["record"]["requestId"],
                    owner.request_id.unwrap()
                );
                let next = engine.start_worker(next, &folder.id).unwrap();
                assert_eq!(shared_roots(engine, next.request.id)["totalMatches"], 0);
                tx.send(next.request.id).unwrap();
            });
            let admitted = rx.recv_timeout(Duration::from_secs(1));
            let stopping_before_release = !stop.is_finished();
            fs::write(dir.join("release-helper"), []).unwrap();
            stop.join().unwrap();
            admission.join().unwrap();
            if run.is_none() {
                assert!(stopping_before_release, "the helper must still be stopping");
            }
            let next =
                admitted.expect("status and admission must finish while the helper is stopping");
            engine.stop(next).unwrap();
            wait(engine, next, |r| r.status.is_terminal());
        });
        wait(&engine, owner, |r| r.status.is_terminal());
        fs::remove_file(dir.join("helper-stopping")).unwrap();
        fs::remove_file(dir.join("release-helper")).unwrap();
    }

    let turn = engine
        .start_worker(
            request(&work, Harness::Codex, "finish on signal"),
            &folder.id,
        )
        .unwrap();
    let id = turn.request.id;
    wait(&engine, id, |r| r.reply == "Hel");
    let refused = engine
        .harness_tool(id, Uuid::new_v4(), "find_roots".into(), json!({}))
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "Enable Linux accessibility and check Computer Control in Settings."
    );
    engine.computer_controls().start_sharing().unwrap();
    let reply = engine
        .harness_tool(id, Uuid::new_v4(), "find_roots".into(), json!({}))
        .unwrap();
    let shared = shared_root_result(&reply);
    assert_eq!(shared["roots"][0]["kind"], "shared_screen");
    assert_eq!(
        shared["detail"],
        "Application accessibility roots are unavailable. The explicitly shared screen remains available as a visual target."
    );
    assert_eq!(shared_roots(&engine, id)["totalMatches"], 1);
    fs::write(work.join("finish-turn"), []).unwrap();
    let deadline = Instant::now() + super::fixture_timeout();
    while !dir.join("helper-ending").is_file() {
        assert!(
            Instant::now() < deadline,
            "the settled turn did not release its screen lease"
        );
        thread::sleep(Duration::from_millis(10));
    }
    thread::scope(|scope| {
        let (send, read) = mpsc::channel();
        let engine = &engine;
        let status = scope.spawn(move || send.send(engine.get(id).unwrap().status));
        let result = read.recv_timeout(Duration::from_secs(1));
        fs::write(dir.join("release-end"), []).unwrap();
        status.join().unwrap().unwrap();
        assert_eq!(
            result.expect("helper cleanup held the Engine state lock"),
            TurnStatus::Succeeded
        );
    });
    let deadline = Instant::now() + super::fixture_timeout();
    loop {
        let share = &engine.computer_controls().status()["computerSession"];
        assert_eq!(
            share["state"], "active",
            "settlement closed the selected screen"
        );
        if share["controlInUse"] == false {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    fs::write(dir.join("release-helper"), []).unwrap();
    engine
        .while_chat_settled(&folder.id, "a different Chat", || Ok(()))
        .unwrap()
        .finish()
        .unwrap();
    assert_eq!(
        engine.computer_controls().status()["computerSession"]["state"],
        "active"
    );
    let chat = &turn.request.chat_id;
    engine
        .while_chat_settled(&folder.id, chat, || {
            assert_eq!(
                engine.computer_controls().status()["computerSession"]["state"],
                "idle"
            );
            amplefile_core::delete_chat(&state, &folder, chat, &Uuid::new_v4().to_string())
                .map_err(std::io::Error::from)
        })
        .unwrap()
        .finish()
        .unwrap();
    assert!(amplefile_core::chat_summary(&folder.root, chat).is_err());
    let controls = engine.computer_controls();
    controls.begin("next-share-session").unwrap();
    assert_eq!(
        controls
            .call(
                "next-share-session",
                "observe_ui",
                json!({"root":shared["roots"][0]["ref"]})
            )
            .unwrap_err()
            .to_string(),
        "Shared-screen state is unavailable. Find the current shared screen and observe it again.",
    );
    controls.close("next-share-session");
    fs::remove_file(dir.join("release-helper")).unwrap();
    fs::remove_file(dir.join("helper-stopping")).unwrap();
    fs::remove_file(work.join("finish-turn")).unwrap();
    fs::remove_file(dir.join("helper-ending")).unwrap();
    let mut request = request(&work, Harness::Codex, "finish on signal");
    request.chat_id = "agent-share-delete".into();
    let chat = request.chat_id.clone();
    let agent = engine.start_agent(request, "popover", None).unwrap();
    let id = agent.request.id;
    wait(&engine, id, |record| record.reply == "Hel");
    engine.computer_controls().start_sharing().unwrap();
    assert_eq!(shared_roots(&engine, id)["totalMatches"], 1);
    fs::write(agent.request.cwd.join("finish-turn"), []).unwrap();
    background_fixture_gate("helper-ending");
    // The existing release-end marker allows the helper to finish releasing input.
    let deadline = Instant::now() + super::fixture_timeout();
    while engine.computer_controls().status()["computerSession"]["controlInUse"] == true {
        assert!(
            Instant::now() < deadline,
            "Agent screen lease did not settle"
        );
        thread::sleep(Duration::from_millis(10));
    }
    wait(&engine, id, |record| record.status == TurnStatus::Succeeded);
    assert_eq!(
        engine.computer_controls().status()["computerSession"]["state"],
        "active"
    );
    engine
        .while_chat_settled(&folder.id, &chat, || Ok(()))
        .unwrap()
        .finish()
        .unwrap();
    assert_eq!(
        engine.computer_controls().status()["computerSession"]["state"],
        "active"
    );
    fs::write(dir.join("release-helper"), []).unwrap();
    engine
        .while_agent_chat_settled(&chat, || {
            assert_eq!(
                engine.computer_controls().status()["computerSession"]["state"],
                "idle"
            );
            amplefile_core::delete_agent_chat(&state, &chat, &Uuid::new_v4().to_string())
                .map_err(std::io::Error::from)
        })
        .unwrap()
        .finish()
        .unwrap();
    assert!(amplefile_core::chat_summary(&state.join("management"), &chat).is_err());
    fs::remove_file(dir.join("release-helper")).unwrap();
    fs::remove_file(dir.join("helper-stopping")).unwrap();

    fs::write(dir.join("hold-chooser"), []).unwrap();
    thread::scope(|scope| {
        let controls = engine.computer_controls();
        let requesting = scope.spawn(|| controls.start_sharing());
        background_fixture_gate("chooser-visible");
        assert_eq!(controls.status()["computerSession"]["state"], "requesting");
        let stopping = scope.spawn(|| controls.stop_sharing());
        background_fixture_gate("helper-stopping");
        assert_eq!(controls.status()["computerSession"]["state"], "idle");
        fs::write(dir.join("release-helper"), []).unwrap();
        assert_eq!(
            stopping.join().unwrap().unwrap()["computerSession"]["state"],
            "idle"
        );
        assert!(requesting.join().unwrap().is_err());
    });
    automations.shutdown();
    engine.shutdown();
    println!(
        "PASS Worker, AmpleFile Agent, and Automation Stop revoke sharing before slow helper shutdown, with concurrent status and admission."
    );
}

pub(super) fn helper() {
    static STOP: AtomicBool = AtomicBool::new(false);
    extern "C" fn interrupt(_: libc::c_int) {
        STOP.store(true, Ordering::Release);
    }
    let handler = interrupt as extern "C" fn(libc::c_int);
    // SAFETY: interrupt is an extern "C" handler with the required signature.
    unsafe { libc::signal(libc::SIGTERM, handler as libc::sighandler_t) };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let target = Uuid::new_v4();
    while !STOP.load(Ordering::Acquire) {
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(line) => {
                let request: Value = serde_json::from_str(&line).unwrap();
                let result = match request["command"]["method"].as_str() {
                    Some("start") => {
                        if Path::new("hold-chooser").is_file() {
                            fs::write("chooser-visible", []).unwrap();
                            while !STOP.load(Ordering::Acquire) {
                                thread::sleep(Duration::from_millis(10));
                            }
                            break;
                        }
                        json!({"state":"active","targetId":target,"devicesGranted":3})
                    }
                    Some("begin") => json!({"targetId":target,"lease":Uuid::new_v4()}),
                    Some("end") => {
                        fs::write("helper-ending", []).unwrap();
                        let deadline = Instant::now() + Duration::from_secs(4);
                        while !Path::new("release-end").is_file() && Instant::now() < deadline {
                            thread::sleep(Duration::from_millis(10));
                        }
                        json!({})
                    }
                    other => panic!("unexpected sharing request {other:?}"),
                };
                emit(json!({"id":request["id"],"version":1,"result":result}));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
    fs::write("helper-stopping", []).unwrap();
    while !Path::new("release-helper").is_file() {
        thread::sleep(Duration::from_millis(10));
    }
}
