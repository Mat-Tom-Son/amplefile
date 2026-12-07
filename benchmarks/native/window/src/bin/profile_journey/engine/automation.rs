//! Observe real watched files, two Worker turns, bounded follow-up, stop,
//! restart and a quiet period in a genuine release-seeded disposable profile.
use super::*;

fn rows(root: &Path, id: &str) -> Vec<Value> {
    fs::read_to_string(root.join("state/automations/receipts.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["automationId"] == id)
        .collect()
}
fn runs(root: &Path, id: &str, outcome: &str) -> Vec<Value> {
    rows(root, id)
        .into_iter()
        .filter(|v| v["scope"] == "run" && v["outcome"] == outcome)
        .collect()
}
fn until(message: &str, mut f: impl FnMut() -> bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !f() {
        ensure(Instant::now() < deadline, message)?;
        sleep(Duration::from_millis(20));
    }
    Ok(())
}
pub(in super::super) fn automation(app: &mut App, seed: &Value, output: &Path) -> Result<()> {
    let owner = string(seed, "connectedFolderId")?;
    let folder = app.root.join("Linux test folder");
    let unique = tempfile::Builder::new()
        .prefix("watch-")
        .tempdir_in(&folder)?;
    let path = unique.path().file_name().unwrap().to_str().unwrap();
    let id = format!("automation-{}", path.to_ascii_lowercase());
    let label = format!("AFWATCH-{}", std::process::id());
    let peer = Peer::open(&app.root)?;
    let mut window = Some(app.open()?);
    let draft = app.root.join(format!("{id}.json"));
    let decl = json!({"kind":"amplefile.automation","version":6,"id":id,"createdAt":"2026-12-07T00:00:00.000Z","createdBy":"human","title":"Observe arrivals","trigger":{"kind":"files-changed","connectedFolder":owner,"watch":{"kind":"tree","path":path,"recursive":false,"extensions":[".txt"]},"debounceSeconds":1,"cooldownMinutes":0,"ifMissed":"skip"},"steps":[{"id":"work","kind":"chat","connectedFolder":owner,"message":label}]});
    fs::write(&draft, serde_json::to_vec(&decl)?)?;
    app.cli(&[
        "automations",
        "enable",
        "--proposal",
        draft.to_str().unwrap(),
    ])?;
    let result = (|| -> Result<Value> {
        peer.arm(
            label.clone(),
            "Delivered".into(),
            format!("{path}/owned-{{run}}.txt"),
            false,
        );
        let cpu = cpu::Cpu::start(window.as_ref().unwrap());
        // Wait one scan before the burst. This accommodates the reference's
        // intentionally deferred startup baseline.
        sleep(Duration::from_secs(3));
        let burst = peer.ms();
        for name in ["arrival-a.txt", "arrival-b.txt", "arrival-c.txt"] {
            fs::write(unique.path().join(name), name)?;
        }
        until("First folder change was not admitted.", || {
            !runs(&app.root, &id, "accepted").is_empty()
        })?;
        let accepted = peer.ms();
        until("First Automation Worker did not reach the peer.", || {
            peer.snapshot().requests >= 1
        })?;
        let extra = peer.ms();
        fs::write(unique.path().join("during-first.txt"), b"external arrival")?;
        until("No bounded follow-up started.", || {
            runs(&app.root, &id, "accepted").len() >= 2
        })?;
        let follow = peer.ms();
        until("Follow-up Worker did not reach model.", || {
            peer.snapshot().requests >= 3
        })?;
        fs::write(unique.path().join("during-followup.txt"), b"never chain")?;
        until("The two runs did not complete successfully.", || {
            runs(&app.root, &id, "succeeded").len() >= 2
        })?;
        let settled = peer.ms();
        sleep(Duration::from_secs(7));
        let quiet = peer.ms();
        let count = runs(&app.root, &id, "accepted").len();
        let p = peer.snapshot();
        ensure(
            count == 2 && p.requests == 4,
            &format!(
                "Expected exactly two runs of two model rounds: {count} runs and {} rounds: {:?}",
                p.requests, p.errors
            ),
        )?;
        for i in 1..=2 {
            ensure(
                fs::read_to_string(unique.path().join(format!("owned-{i}.txt")))?
                    == format!("fixture {label}\n"),
                "Incorrect Worker file",
            )?;
        }
        let before = app.cli(&["automations", "receipts", "--automation", &id])?;
        let causes = runs(&app.root, &id, "accepted")
            .into_iter()
            .map(|r| r["cause"].clone())
            .collect::<Vec<_>>();
        let changed = |i: usize| {
            causes[i]["changedPaths"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| {
                            Path::new(s)
                                .file_name()
                                .unwrap()
                                .to_string_lossy()
                                .into_owned()
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        };
        ensure(
            changed(0) == ["arrival-a.txt", "arrival-b.txt", "arrival-c.txt"]
                && changed(1) == ["during-first.txt"],
            &format!("Unexpected run causes: {causes:?}"),
        )?;
        let cpu = cpu.finish()?;
        peer.arm(label.clone(), String::new(), String::new(), true);
        fs::write(unique.path().join("stop.txt"), b"trigger stop")?;
        until("Stop fixture did not reach model.", || {
            peer.snapshot()
                .events
                .iter()
                .any(|e| e.0 == "firstTextEmitted")
        })?;
        fs::write(unique.path().join("during-stop.txt"), b"no replay")?;
        let t = peer.ms();
        let stopped = app.cli(&["automations", "stop", "--automation", &id])?;
        until("Stopped Automation did not drain.", || {
            !runs(&app.root, &id, "stopped").is_empty()
        })?;
        let drained = peer.ms();
        // Close only this tagged fixture app before checking startup replay.
        drop(window.take());
        window = Some(app.open()?);
        sleep(Duration::from_secs(7));
        let after = runs(&app.root, &id, "accepted").len();
        ensure(
            after == 3 && peer.snapshot().requests == 1,
            "Restart redispatched or chained unpaid model work.",
        )?;
        let final_view = app.cli(&["automations", "receipts", "--automation", &id])?;
        Ok(
            json!({"burstMs":burst,"firstAcceptedObservedMs":accepted,"firstAdmitLatencyMs":accepted-burst,"arrivalDuringRunMs":extra,"followupAcceptedObservedMs":follow,"bothSettledMs":settled,"quiescentObservedMs":quiet,"acceptedBeforeStop":count,"acceptedAfterRestart":after,"causes":causes,"workerModelEvents":p.events,"peerErrors":p.errors,"verifiedWorkerWrites":2,"modelRounds":p.requests,"stopSentMs":t,"stopDrainedObservedMs":drained,"stopDrainMs":drained-t,"stopReceipt":stopped.get("receiptId").is_some(),"preStopReceipts":before["data"]["receipts"],"afterRestartReceipts":final_view["data"]["receipts"],"cpu":cpu}),
        )
    })();
    let disabled = app.cli(&["automations", "disable", "--automation", &id]);
    let result = result?;
    disabled?;
    let report = json!({"scenario":"AUTO-01","variant":if app.release{"release"}else{"native"},"desktopSha256":sha(&app.desktop)?,"cliSha256":sha(&app.cli)?,"fixture":"isolated release-seeded profile, actual installed Pi and controlled local model, serial desktop process restart","observations":result,"commands":app.observations});
    serde_json::to_writer_pretty(fs::File::create_new(output)?, &report)?;
    Ok(())
}
