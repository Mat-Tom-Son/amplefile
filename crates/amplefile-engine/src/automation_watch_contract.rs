use super::*;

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
    let row = service.enable(
        Uuid::new_v4(),
        "cli",
        doc,
        field(&pinned, "digest")?,
    )?;
    let ms = now();
    let mark = lock(&service.inner.state).suspended_ms.unwrap_or(0);
    service.observe_resume(Some(mark));
    fs::write(source.join("Incoming/asleep.txt"), b"arrived while asleep")?;
    service.observe_resume(Some(mark + 3_600_000));
    service.tick_one(&row, ms + 1000)?;
    service.tick_one(&row, ms + 3000)?;
    assert!(service.receipts(Some(id))?.iter().all(|r| r["scope"] != "run"));

    fs::rename(source.join("Incoming"), source.join("Offline"))?;
    assert!(service.tick_one(&row, ms + 4000).is_err());
    fs::write(source.join("Offline/unavailable.txt"), b"arrived during the gap")?;
    fs::rename(source.join("Offline"), source.join("Incoming"))?;
    service.tick_one(&row, ms + 6000)?;
    service.tick_one(&row, ms + 8000)?;
    assert!(service.receipts(Some(id))?.iter().all(|r| r["scope"] != "run"));

    fs::write(source.join("Incoming/live.txt"), b"arrived while watching")?;
    service.tick_one(&row, ms + 9000)?;
    service.tick_one(&row, ms + 11000)?;
    let receipts = service.receipts(Some(id))?;
    let accepted = receipts
        .iter()
        .find(|r| r["scope"] == "run" && r["outcome"] == "accepted")
        .expect("the observer accepts a run after a live change");
    assert_eq!(accepted["cause"]["changedPaths"], json!(["Incoming/live.txt"]));
    let run = field(accepted, "runId")?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while service.run_status(run)?["outcome"] == "accepted" {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(service.run_status(run)?["outcome"], "succeeded");
    assert_eq!(fs::read(destination.join("Inbox/live.txt"))?, b"arrived while watching");
    service.disable(Uuid::new_v4(), "cli", id)?;

    let catch_id = "automation-catchgap01";
    let mut doc = row["declaration"].clone();
    doc["id"] = catch_id.into();
    doc["trigger"]["ifMissed"] = "run".into();
    let pinned = Automations::declaration(doc.clone())?;
    let catch_row = service.enable(Uuid::new_v4(), "cli", doc, field(&pinned, "digest")?)?;
    fs::write(source.join("Incoming/catch-up.txt"), b"arrived during a second sleep")?;
    let mark = lock(&service.inner.state).suspended_ms.unwrap_or(0);
    service.observe_resume(Some(mark + 3_600_000));
    service.tick_one(&catch_row, ms + 12000)?;
    service.tick_one(&catch_row, ms + 14000)?;
    let receipts = service.receipts(Some(catch_id))?;
    let accepted = receipts.iter().find(|r| r["scope"] == "run" && r["outcome"] == "accepted")
        .expect("the opted-in watch catches up after sleep");
    assert_eq!(accepted["cause"]["changedPaths"], json!(["Incoming/catch-up.txt"]));
    assert_eq!(accepted["cause"]["catchUp"], json!({"reason":"asleep","count":1}));
    service.shutdown();
    engine.shutdown();
    Ok(())
}
