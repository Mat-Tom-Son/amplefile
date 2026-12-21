use super::*;

pub(super) fn wait_for_run(service: &Automations, run: &str) -> crate::EngineResult<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while service.run_status(run)?["outcome"] == "accepted" {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(service.run_status(run)?["outcome"], "succeeded");
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn native_sleep_clock_and_out_of_order_observations() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("state");
    let engine = Engine::open_with_programs(&profile, HashMap::new())?;
    let service = Automations::open(&profile, engine.clone())?;
    let initial = (0..8)
        .find_map(|_| suspend_offset())
        .expect("the platform provides both awake and continuous clocks");
    service.observe_resume(Some(initial));
    let epoch = lock(&service.inner.state).watch_epoch;
    service.observe_resume(Some(initial + 60_000));
    let wake = lock(&service.inner.state).watch_epoch;
    assert_eq!(wake, epoch + 1);
    // Another scan sampled the old offset before the first thread resumed.
    service.observe_resume(Some(initial));
    service.observe_resume(Some(initial + 60_000));
    assert_eq!(lock(&service.inner.state).watch_epoch, wake);
    service.shutdown();
    engine.shutdown();
    Ok(())
}

#[test]
fn skip_watch_rebaselines_after_sleep_and_a_failed_scan() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("state");
    let source = temp.path().join("source");
    let destination = temp.path().join("destination");
    fs::create_dir_all(source.join("Incoming"))?;
    fs::create_dir_all(destination.join("Inbox"))?;
    let a = Registry::connect(&profile, &source)?;
    let b = Registry::connect(&profile, &destination)?;
    let engine = Engine::open_with_programs(&profile, HashMap::new())?;
    let service = Automations::open(&profile, engine.clone())?;
    let id = "automation-watchgap01";
    let doc = json!({
        "kind":"amplefile.automation", "version":5, "id":id, "createdBy":"human",
        "createdAt":"2025-01-01T00:00:00.000Z", "title":"Watch incoming notes",
        "trigger":{"kind":"files-changed","connectedFolder":a.id,"watch":{
            "kind":"tree","path":"Incoming","recursive":false,"extensions":[".txt"]
        },"ifMissed":"skip","debounceSeconds":1,"cooldownMinutes":0},
        "steps":[{"kind":"files","id":"copy","fromConnectedFolder":a.id,"from":{
            "kind":"paths","paths":["Incoming/live.txt"]
        },"toConnectedFolder":b.id,"to":"Inbox"}]
    });
    let pinned = Automations::declaration(doc.clone())?;
    let row = service.enable(Uuid::new_v4(), "cli", doc, field(&pinned, "digest")?)?;
    let ms = now();
    assert_eq!(service.details(id)?["fileWatch"]["state"], "watching");
    let mark = lock(&service.inner.state).suspended_ms.unwrap_or(0);
    service.observe_resume(Some(mark));
    fs::write(source.join("Incoming/asleep.txt"), b"arrived while asleep")?;
    service.observe_resume(Some(mark + 3_600_000));
    service.tick_one(&row, ms + 1000)?;
    service.tick_one(&row, ms + 3000)?;
    assert!(
        service
            .receipts(Some(id))?
            .iter()
            .all(|r| r["scope"] != "run")
    );

    fs::rename(source.join("Incoming"), source.join("Offline"))?;
    assert!(service.tick_one(&row, ms + 4000).is_err());
    assert_eq!(service.details(id)?["fileWatch"]["state"], "error");
    assert!(service.details(id)?["fileWatch"]["detail"].is_string());
    fs::write(
        source.join("Offline/unavailable.txt"),
        b"arrived during the gap",
    )?;
    fs::rename(source.join("Offline"), source.join("Incoming"))?;
    service.tick_one(&row, ms + 6000)?;
    service.tick_one(&row, ms + 8000)?;
    assert!(
        service
            .receipts(Some(id))?
            .iter()
            .all(|r| r["scope"] != "run")
    );

    fs::write(source.join("Incoming/live.txt"), b"arrived while watching")?;
    service.tick_one(&row, ms + 9000)?;
    service.tick_one(&row, ms + 11000)?;
    let receipts = service.receipts(Some(id))?;
    let accepted = receipts
        .iter()
        .find(|r| r["scope"] == "run" && r["outcome"] == "accepted")
        .expect("the observer accepts a run after a live change");
    assert_eq!(
        accepted["cause"]["changedPaths"],
        json!(["Incoming/live.txt"])
    );
    let run = field(accepted, "runId")?;
    wait_for_run(&service, run)?;
    assert_eq!(
        fs::read(destination.join("Inbox/live.txt"))?,
        b"arrived while watching"
    );
    service.disable(Uuid::new_v4(), "cli", id)?;

    let catch_id = "automation-catchgap01";
    let mut doc = row["declaration"].clone();
    doc["id"] = catch_id.into();
    doc["trigger"]["ifMissed"] = "run".into();
    let pinned = Automations::declaration(doc.clone())?;
    let catch_row = service.enable(Uuid::new_v4(), "cli", doc, field(&pinned, "digest")?)?;
    fs::write(
        source.join("Incoming/catch-up.txt"),
        b"arrived during a second sleep",
    )?;
    let mark = lock(&service.inner.state).suspended_ms.unwrap_or(0);
    service.observe_resume(Some(mark + 3_600_000));
    service.tick_one(&catch_row, ms + 12000)?;
    service.tick_one(&catch_row, ms + 14000)?;
    let receipts = service.receipts(Some(catch_id))?;
    let accepted = receipts
        .iter()
        .find(|r| r["scope"] == "run" && r["outcome"] == "accepted")
        .expect("the opted-in watch catches up after sleep");
    assert_eq!(
        accepted["cause"]["changedPaths"],
        json!(["Incoming/catch-up.txt"])
    );
    assert_eq!(
        accepted["cause"]["catchUp"],
        json!({"reason":"asleep","count":1})
    );
    service.shutdown();
    engine.shutdown();
    Ok(())
}

#[test]
fn interval_run_takes_an_owed_folder_baseline_before_copying() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("state");
    let source = temp.path().join("source");
    let destination = temp.path().join("destination");
    fs::create_dir(&source)?;
    fs::create_dir_all(destination.join("Inbox"))?;
    fs::write(source.join("from-interval.md"), b"placed by the run")?;
    let a = Registry::connect(&profile, &source)?;
    let b = Registry::connect(&profile, &destination)?;
    let engine = Engine::open_with_programs(&profile, HashMap::new())?;
    let service = Automations::open(&profile, engine.clone())?;
    let interval = json!({
        "kind":"amplefile.automation","version":5,"id":"automation-firstslot","createdBy":"human",
        "createdAt":"2025-01-01T00:00:00.000Z","title":"Deliver every minute",
        "trigger":{"kind":"interval","intervalMinutes":1},
        "steps":[{"kind":"files","id":"copy","fromConnectedFolder":a.id,"from":{
            "kind":"paths","paths":["from-interval.md"]},"toConnectedFolder":b.id,"to":"Inbox"}]
    });
    let watch = json!({
        "kind":"amplefile.automation","version":5,"id":"automation-owedwatch","createdBy":"human",
        "createdAt":"2025-01-01T00:00:00.000Z","title":"Catch up on incoming files",
        "trigger":{"kind":"files-changed","connectedFolder":b.id,"watch":{
            "kind":"tree","path":"Inbox","recursive":false,"extensions":[".md"]
        },"ifMissed":"run","debounceSeconds":1,"cooldownMinutes":0},
        "steps":[{"kind":"files","id":"copy","fromConnectedFolder":b.id,"from":{
            "kind":"paths","paths":["Inbox/while-closed.md"]},"toConnectedFolder":a.id,"to":"Caught Up"}]
    });
    let enable = |doc: Value| {
        let pinned = Automations::declaration(doc.clone())?;
        service.enable(Uuid::new_v4(), "cli", doc, field(&pinned, "digest")?)
    };
    let interval = enable(interval)?;
    let last = millis(&interval["lastScheduledAt"]).unwrap();
    assert_eq!(
        service.details("automation-firstslot")?["nextScheduledAt"],
        stamp(last + 60_000)
    );
    let watch = enable(watch)?;
    service.shutdown();
    drop(service);
    let store = profile.join("automations/automations.json");
    let mut saved: Value = serde_json::from_slice(&fs::read(&store)?)?;
    let missed_slot = now() - 30_000;
    record_mut(&mut saved, "automation-firstslot")?["lastScheduledAt"] =
        stamp(missed_slot - 60_000).into();
    fs::write(&store, serde_json::to_vec(&saved)?)?;
    fs::write(
        destination.join("Inbox/while-closed.md"),
        b"arrived while closed",
    )?;

    let service = Automations::open(&profile, engine.clone())?;
    let ms = lock(&service.inner.state).missed_through
        + schedule::catch_up_delay("automation-firstslot");
    service.tick_one(&interval, ms)?;
    let runs = service.receipts(Some("automation-firstslot"))?;
    let run = runs.iter().find(|r| r["outcome"] == "accepted").unwrap();
    assert_eq!(
        run["cause"],
        json!({"kind":"resume","slotAt":stamp(missed_slot)})
    );
    wait_for_run(&service, field(run, "runId")?)?;
    service.tick_one(&watch, now() + 5000)?;
    let runs = service.receipts(Some("automation-owedwatch"))?;
    let run = runs.iter().find(|r| r["outcome"] == "accepted").unwrap();
    assert_eq!(
        run["cause"]["catchUp"],
        json!({"reason":"closed","count":1})
    );
    assert_eq!(
        run["cause"]["changedPaths"],
        json!(["Inbox/while-closed.md"])
    );
    wait_for_run(&service, field(run, "runId")?)?;
    assert_eq!(
        fs::read(source.join("Caught Up/while-closed.md"))?,
        b"arrived while closed"
    );
    service.shutdown();
    engine.shutdown();
    Ok(())
}

#[test]
fn suspension_interrupts_active_runs_and_resumes_each_due_slot_once() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("state");
    let source = temp.path().join("source");
    let destination = temp.path().join("destination");
    fs::create_dir(&source)?;
    fs::create_dir(&destination)?;
    fs::write(source.join("item.txt"), b"scheduled input")?;
    let a = Registry::connect(&profile, &source)?;
    let b = Registry::connect(&profile, &destination)?;
    let engine = Engine::open_with_programs(&profile, HashMap::new())?;
    let service = Automations::open(&profile, engine.clone())?;
    let doc = json!({
        "kind":"amplefile.automation","version":5,"id":"automation-powerslot","createdBy":"human",
        "createdAt":"2025-01-01T00:00:00.000Z","title":"Deliver scheduled input",
        "trigger":{"kind":"interval","intervalMinutes":1},
        "steps":[{"kind":"files","id":"copy","fromConnectedFolder":a.id,"from":{
            "kind":"paths","paths":["item.txt"]},"toConnectedFolder":b.id,"to":"Inbox"}]
    });
    let pinned = Automations::declaration(doc.clone())?;
    let row = service.enable(Uuid::new_v4(), "cli", doc, field(&pinned, "digest")?)?;
    let id = "automation-powerslot";
    let overdue_slot = now() - 30_000;
    {
        let mut state = lock(&service.inner.state);
        record_mut(&mut state.file, id)?["lastScheduledAt"] = stamp(overdue_slot - 60_000).into();
        service.save(&state.file)?;
    }
    let before_sleep = lock(&service.inner.state).suspended_ms.unwrap_or(0);
    amplefile_core::save_checkpoint(&profile, &b, None)?;
    let dest_state = fs::read_dir(profile.join("state/connected-folders"))?
        .find_map(|row| {
            row.ok().filter(|row| {
                row.file_name()
                    .to_string_lossy()
                    .starts_with("destination-")
            })
        })
        .unwrap();
    let lock_file = File::open(dest_state.path().join("history"))?;
    lock_file.lock()?;
    let active = service.run(Uuid::new_v4(), "cli", id)?;
    let run = field(&active, "runId")?;
    service.suspend_locked(&mut lock(&service.inner.state));
    lock_file.unlock()?;
    let limit = std::time::Instant::now() + Duration::from_secs(5);
    while service.run_status(run)?["outcome"] == "accepted" {
        assert!(std::time::Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(service.run_status(run)?["outcome"], "interrupted");
    service.observe_resume(Some(before_sleep));
    service.tick_one(&row, now())?;
    assert!(lock(&service.inner.state).suspended);
    let refused = service.run(Uuid::new_v4(), "cli", id)?;
    assert_eq!(refused["outcome"], "skipped");
    assert_eq!(refused["detail"], "Automation scheduling is suspended.");
    assert_eq!(
        service
            .receipts(Some(id))?
            .iter()
            .filter(|r| r["scope"] == "run")
            .count(),
        3
    );
    // logind sent PrepareForSleep(true), and its wake signal never arrived.
    service.observe_resume(Some(before_sleep + 60_000));
    assert!(!lock(&service.inner.state).suspended);
    let ready = lock(&service.inner.state).missed_through + schedule::catch_up_delay(id);
    service.tick_one(&row, ready - 1)?;
    assert!(
        service
            .receipts(Some(id))?
            .iter()
            .all(|r| r["cause"]["kind"] != "resume")
    );
    service.tick_one(&row, ready)?;
    let receipts = service.receipts(Some(id))?;
    let catchup = receipts
        .iter()
        .find(|r| r["outcome"] == "accepted" && r["cause"]["kind"] == "resume")
        .expect("the missed slot starts as a resume run");
    assert_eq!(catchup["cause"]["slotAt"], stamp(overdue_slot));
    wait_for_run(&service, field(catchup, "runId")?)?;
    service.observe_resume(Some(before_sleep + 60_000));
    service.tick_one(&row, now())?;
    assert_eq!(
        service
            .receipts(Some(id))?
            .iter()
            .filter(|r| { r["outcome"] == "accepted" && r["cause"]["kind"] == "resume" })
            .count(),
        1
    );
    service.shutdown();
    engine.shutdown();
    Ok(())
}

#[test]
fn removing_either_connected_folder_waits_for_a_files_hop_to_publish() -> io::Result<()> {
    for remove_source in [false, true] {
        let temp = tempfile::tempdir()?;
        let profile = temp.path().join("state");
        let source = temp.path().join("source");
        let destination = temp.path().join("destination");
        fs::create_dir(&source)?;
        fs::create_dir(&destination)?;
        fs::write(source.join("item.txt"), b"original source")?;
        let a = Registry::connect(&profile, &source)?;
        let b = Registry::connect(&profile, &destination)?;
        let folder = if remove_source { &a } else { &b };
        let engine = Engine::open_with_programs(&profile, HashMap::new())?;
        let service = Automations::open(&profile, engine)?;
        let id = "automation-removal-files";
        let doc = json!({
            "kind":"amplefile.automation","version":5,"id":id,"createdBy":"human",
            "createdAt":"2025-01-01T00:00:00.000Z","title":"Copy the file",
            "trigger":{"kind":"manual"},
            "steps":[{"kind":"files","id":"copy","fromConnectedFolder":a.id,
                "from":{"kind":"paths","paths":["item.txt"]},"toConnectedFolder":b.id,"to":"Inbox"}]
        });
        let pinned = Automations::declaration(doc.clone())?;
        service.enable(Uuid::new_v4(), "cli", doc, field(&pinned, "digest")?)?;
        amplefile_core::save_checkpoint(&profile, &b, None)?;
        let dest_state = fs::read_dir(profile.join("state/connected-folders"))?
            .filter_map(Result::ok)
            .find(|row| {
                row.file_name()
                    .to_string_lossy()
                    .starts_with("destination-")
            })
            .expect("the destination has History");
        let history = File::open(dest_state.path().join("history"))?;
        history.lock()?;
        let accepted = service.run(Uuid::new_v4(), "cli", id)?;
        let run = field(&accepted, "runId")?;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !service
            .receipts(Some(id))?
            .iter()
            .any(|row| row["runId"] == run && row["scope"] == "hop" && row["outcome"] == "accepted")
        {
            assert!(
                std::time::Instant::now() < deadline,
                "files hop did not start"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(
            service.while_folder_idle(&a.id, || Ok("source is available"))?,
            "source is available"
        );
        let steps = {
            let mut state = lock(&service.inner.state);
            state.file["automations"][0]["declaration"]["steps"].take()
        };
        let unknown = service.while_folder_idle(&a.id, || Ok(())).unwrap_err();
        lock(&service.inner.state).file["automations"][0]["declaration"]["steps"] = steps;
        assert_eq!(unknown.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            unknown.to_string(),
            format!(
                "Wait for the running automation run {run} (automation {id}) to finish before restoring: its files-hop targets could not be verified."
            )
        );
        let old = {
            let mut state = lock(&service.inner.state);
            let row = &mut state.file["automations"][0];
            let old = row.clone();
            row["digest"] = json!("a replacement declaration");
            row["declaration"]["steps"] =
                json!([{"kind":"agent","id":"elsewhere","message":"done"}]);
            old
        };
        let replaced = service.while_folder_idle(&b.id, || Ok(())).unwrap_err();
        lock(&service.inner.state).file["automations"][0] = old;
        assert_eq!(replaced.to_string(), unknown.to_string());
        let blocked = service
            .while_folder_idle(&b.id, || -> io::Result<()> {
                panic!("a live files hop must hold the destination");
            })
            .unwrap_err();
        assert_eq!(blocked.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            blocked.to_string(),
            format!(
                "Wait for the running automation run {run} (automation {id}) to finish before restoring: it declares a files hop into this Connected Folder."
            )
        );

        std::thread::scope(|scope| -> io::Result<()> {
            let (entered, removal) = std::sync::mpsc::channel();
            let (service, profile, destination) = (&service, &profile, &destination);
            let execute = scope.spawn(move || {
                service.with_folder_removal(&folder.id, move || {
                    let _ = entered.send(());
                    assert_eq!(service.run_status(run)?["outcome"], "stopped");
                    assert_eq!(
                        fs::read(destination.join("Inbox/item.txt"))?,
                        b"original source"
                    );
                    amplefile_core::unregister_folder(profile, folder).map_err(Into::into)
                })
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            let reserved = loop {
                if service
                    .inner
                    .state
                    .try_lock()
                    .is_ok_and(|s| s.removing.contains(&folder.id))
                {
                    break true;
                }
                if std::time::Instant::now() >= deadline {
                    break false;
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            let entered_early = removal.try_recv().is_ok();
            let admission = reserved.then(|| service.run(Uuid::new_v4(), "cli", id));
            history.unlock()?;
            execute.join().expect("folder removal thread")?;
            assert!(
                reserved && !entered_early,
                "the removal must wait behind the hop"
            );
            assert_eq!(
                admission.unwrap().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
            Ok(())
        })?;

        assert!(Registry::load(&profile)?.select(&folder.id).is_err());
        assert_eq!(fs::read(source.join("item.txt"))?, b"original source");
        assert_eq!(
            fs::read(destination.join("Inbox/item.txt"))?,
            b"original source"
        );
        assert_eq!(service.show(id)?["health"], "suspended");
    }
    Ok(())
}

#[test]
fn a_blocked_first_look_keeps_administration_responsive() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("state");
    let source = temp.path().join("source");
    fs::create_dir(&source)?;
    fs::write(source.join("item.txt"), b"input")?;
    let folder = Registry::connect(&profile, &source)?;
    let engine = Engine::open_with_programs(&profile, HashMap::new())?;
    let service = Automations::open(&profile, engine.clone())?;
    let id = "automation-first-look";
    let document = json!({
        "kind":"amplefile.automation","version":6,"id":id,"createdBy":"human",
        "createdAt":"2025-01-01T00:00:00.000Z","title":"Watch files",
        "trigger":{"kind":"files-changed","connectedFolder":folder.id,"watch":{
            "kind":"tree","path":"","recursive":false,"extensions":[".txt"]
        },"ifMissed":"run","debounceSeconds":1,"cooldownMinutes":0},
        "steps":[{"kind":"agent","id":"notify","message":"Saw new files"}]
    });
    let pinned = Automations::declaration(document.clone())?;
    service.enable(Uuid::new_v4(), "cli", document, field(&pinned, "digest")?)?;
    service.shutdown();
    let service = Automations::open(&profile, engine)?;
    let registry = File::open(&profile)?;
    registry.lock()?;
    fs::remove_file(source.join(".amplefile/connected-folder.json"))?;

    std::thread::scope(|scope| {
        let (started, ready) = std::sync::mpsc::channel();
        let (completed, done) = std::sync::mpsc::channel();
        let service = &service;
        let scanner = scope.spawn(move || {
            let state = lock(&service.inner.state);
            started.send(()).unwrap();
            drop(service.take_first_looks(state));
            completed.send(()).unwrap();
        });
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let available = loop {
            if service.inner.state.try_lock().is_ok() {
                break true;
            }
            if std::time::Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let scan_finished_early = done.try_recv().is_ok();
        let disabled = available.then(|| service.disable(Uuid::new_v4(), "cli", id));
        registry.unlock()?;
        scanner.join().unwrap();

        assert!(available && !scan_finished_early);
        assert_eq!(disabled.unwrap()?["health"], "disabled");
        assert!(service.file_watch_status(id).is_none());
        assert!(!lock(&service.inner.state).watch.contains_key(id));
        Ok(())
    })
}

#[test]
fn snapshot_cleanup_failure_does_not_fail_folder_removal_or_suspension() -> io::Result<()> {
    for via_tick in [false, true] {
        let temp = tempfile::tempdir()?;
        let profile = temp.path().join("state");
        let source = temp.path().join("source");
        fs::create_dir(&source)?;
        let folder = Registry::connect(&profile, &source)?;
        let engine = Engine::open_with_programs(&profile, HashMap::new())?;
        let service = Automations::open(&profile, engine)?;
        let id = "automation-snapshot-cleanup";
        let document = json!({
            "kind":"amplefile.automation","version":6,"id":id,"createdBy":"human",
            "createdAt":"2025-01-01T00:00:00.000Z","title":"Watch files",
            "trigger":{"kind":"files-changed","connectedFolder":folder.id,"watch":{
                "kind":"tree","path":"","recursive":false,"extensions":[".txt"]
            },"ifMissed":"run","debounceSeconds":1,"cooldownMinutes":0},
            "steps":[{"kind":"agent","id":"notify","message":"Saw new files"}]
        });
        let pinned = Automations::declaration(document.clone())?;
        service.enable(Uuid::new_v4(), "cli", document, field(&pinned, "digest")?)?;
        let snapshot = profile
            .join("automations/folder-snapshots")
            .join(format!("{id}.json"));
        fs::remove_file(&snapshot)?;
        fs::create_dir(&snapshot)?;
        let marker = snapshot.with_extension("running");
        fs::write(&marker, [])?;
        let remove =
            || amplefile_core::unregister_folder(&profile, &folder).map_err(io::Error::from);
        if via_tick {
            remove()?;
            service.tick()?;
        } else {
            service.with_folder_removal(&folder.id, remove)?;
        }
        assert_eq!(service.show(id)?["health"], "suspended");
        assert!(Registry::load(&profile)?.select(&folder.id).is_err());
        assert!(!marker.exists());
        assert!(snapshot.is_dir());
    }
    Ok(())
}

#[test]
fn overdue_intervals_launch_in_release_stagger_order() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path().join("profile");
    let input = temp.path().join("input");
    let output = temp.path().join("output");
    fs::create_dir(&input)?;
    fs::create_dir(&output)?;
    fs::write(input.join("item.txt"), b"scheduled bytes")?;
    let source = Registry::connect(&profile, &input)?;
    let target = Registry::connect(&profile, &output)?;
    let engine = Engine::open_with_programs(&profile, HashMap::new())?;
    let service = Automations::open(&profile, engine.clone())?;
    let slow = "automation-slow-slot";
    let fast = "automation-fast-slot";
    let latest = now() - 30_000;
    for (id, dir) in [(slow, "slow"), (fast, "fast")] {
        let doc = json!({
            "kind":"amplefile.automation","version":6,"id":id,"createdBy":"human",
            "createdAt":"2025-01-01T00:00:00.000Z","title":id,
            "trigger":{"kind":"interval","intervalMinutes":1},
            "steps":[{"kind":"files","id":"copy","fromConnectedFolder":source.id,
                "from":{"kind":"paths","paths":["item.txt"]},"toConnectedFolder":target.id,"to":dir}]
        });
        let pinned = Automations::declaration(doc.clone())?;
        service.enable(Uuid::new_v4(), "cli", doc, field(&pinned, "digest")?)?;
        let mut state = lock(&service.inner.state);
        record_mut(&mut state.file, id)?["lastScheduledAt"] = stamp(latest - 180_000).into();
        service.save(&state.file)?;
    }
    service.shutdown();
    let service = Automations::open(&profile, engine)?;
    let launch = lock(&service.inner.state).missed_through;
    let accepted = || -> io::Result<Vec<Value>> {
        Ok(service
            .receipts(None)?
            .into_iter()
            .filter(|r| r["scope"] == "run" && r["outcome"] == "accepted")
            .collect())
    };
    // Recorded from ampleFileSchedulerCatchUpStagger in linux-0.4.1.
    assert_eq!(schedule::catch_up_delay(fast), 8565);
    assert_eq!(schedule::catch_up_delay(slow), 21552);
    service.tick_at(launch + 8564)?;
    assert!(accepted()?.is_empty());
    // Both are now due. The one declared second has the earlier admission.
    service.tick_at(launch + 21552)?;
    let runs = accepted()?;
    assert_eq!(
        runs.iter()
            .map(|r| r["automationId"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [fast, slow]
    );
    for run in &runs {
        assert_eq!(
            run["cause"],
            json!({"kind":"resume","slotAt":stamp(latest)})
        );
        wait_for_run(&service, field(run, "runId")?)?;
    }
    service.tick_at(launch + 21553)?;
    assert_eq!(accepted()?.len(), 2);
    assert_eq!(fs::read(output.join("fast/item.txt"))?, b"scheduled bytes");
    assert_eq!(fs::read(output.join("slow/item.txt"))?, b"scheduled bytes");
    Ok(())
}
