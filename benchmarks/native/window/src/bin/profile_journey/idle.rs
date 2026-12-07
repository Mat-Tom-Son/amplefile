//! Idle memory after a real indexed query and an existing Worker Chat have
//! both been observed through the product CLI on a disposable release profile.
use super::*;
use std::collections::BTreeMap;
pub(super) fn enable(root: &Path, owner: &str) -> Result<()> {
    let file = root.join("state/smart-search.json");
    let mut cfg = if file.exists() {
        serde_json::from_slice(&fs::read(&file)?)?
    } else {
        json!({"version":2,"folders":{}})
    };
    ensure(
        cfg["version"] == 2,
        "Expected version 2 Smart Search preferences.",
    )?;
    if cfg["folders"][owner]["mode"] != "on" {
        cfg["folders"][owner] = json!({"mode":"on","pictures":true,"dirty":true});
        fs::write(file, serde_json::to_vec(&cfg)?)?;
    }
    Ok(())
}
fn check(app: &mut App, seed: &Value, query: &str) -> Result<Value> {
    let owner = string(seed, "connectedFolderId")?;
    let data = app.cli(&[
        "search",
        "--ranked",
        "--query",
        query,
        "--scope",
        "files",
        "--connected-folder",
        owner,
    ])?;
    let r = &data["data"]["ranked"];
    let hit = r["hits"]
        .as_array()
        .is_some_and(|hits| hits.iter().any(|v| v["path"] == "worker-created.txt"));
    ensure(
        hit && r["coverage"]["complete"] == true && r["coverage"]["ranking"] == "hybrid",
        &format!("Index catching up: {}", r["coverage"]),
    )?;
    Ok(r["coverage"].clone())
}
fn verify_chat(app: &mut App, seed: &Value) -> Result<()> {
    let owner = string(seed, "connectedFolderId")?;
    let chat = string(seed, "conversationId")?;
    let reply = app.cli(&[
        "chat",
        "result",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--messages",
        "10",
    ])?;
    ensure(
        reply["data"]["messages"]
            .as_array()
            .is_some_and(|v| v.iter().any(|r| r["role"] == "assistant")),
        "The prior Chat is unavailable",
    )?;
    let model = app.cli(&[
        "connected-folders",
        "worker",
        "show",
        "--connected-folder",
        owner,
    ])?;
    ensure(
        model["data"]["model"]["provider"] == "pi" && model["data"]["model"]["id"].is_string(),
        "The installed Pi model is unavailable",
    )
}
pub(super) fn run(app: &mut App, window: &Run, seed: &Value, output: &Path) -> Result<()> {
    verify_chat(app, seed)?;
    let deadline = Instant::now() + Duration::from_secs(180);
    let before = loop {
        match check(app, seed,"worker-created") {
            Ok(r) => break r,
            Err(e) if Instant::now() < deadline => {
                eprintln!("{e}");
                sleep(Duration::from_secs(3));
            }
            Err(e) => return Err(e),
        }
    };
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let mut latest = BTreeMap::new();
    let start = Instant::now();
    let mut rows = Vec::new();
    for i in 0..=120 {
        let elapsed = Duration::from_secs(i * 5);
        if let Some(wait) = elapsed.checked_sub(start.elapsed()) {
            sleep(wait);
        }
        let sample = memory::sample(window.child.id(), &window.tag)?;
        for process in sample["processes"]
            .as_array()
            .ok_or("Missing process family")?
        {
            let pid = process["pid"].as_u64().ok_or("Missing process id")?;
            if let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat"))
                && let Some((_, rest)) = stat.rsplit_once(')')
            {
                let fields: Vec<_> = rest.split_whitespace().collect();
                if let (Some(Ok(user)), Some(Ok(system)), Some(born)) = (
                    fields.get(11).map(|n| n.parse::<u64>()),
                    fields.get(12).map(|n| n.parse::<u64>()),
                    fields.get(19),
                ) {
                    let item=latest.entry(format!("{pid}.{born}")).or_insert_with(||json!({"name":process["name"],"firstSeconds":start.elapsed().as_secs_f64(),"firstTicks":user+system}));
                    item["lastSeconds"] = json!(start.elapsed().as_secs_f64());
                    item["lastTicks"] = json!(user + system);
                }
            }
        }
        rows.push(json!({"seconds":start.elapsed().as_secs_f64(),"rssKiB":sample["rssKiB"],"pssKiB":sample["pssKiB"],"processes":sample["processes"]}));
    }
    // A different query bypasses the last-vector cache and exercises the
    // cold embedding worker after its idle timeout.
    let after = check(app, seed,"worker-created.txt")?;
    verify_chat(app, seed)?;
    let at_rest = &rows[12..24];
    let median = |key: &str| {
        let mut v: Vec<_> = at_rest.iter().filter_map(|s| s[key].as_u64()).collect();
        v.sort();
        (v[5] + v[6]) as f64 / (2. * 1024.)
    };
    let report = json!({"scenario":"RES-01 Linux indexed idle","variant":if app.release{"released"}else{"native"},"profile":"disposable installed-smoke Worker Chat, model and ranked query","desktopSha256":sha(&app.desktop)?,"cliSha256":sha(&app.cli)?,"window":"Xvfb/software Vulkan, one file window","cadenceSeconds":5,"cpuTicksPerSecond":ticks,"observedProcesses":latest,"initialCoverage":before,"finalCoverage":after,"pssMiB60to120":median("pssKiB"),"rssMiB60to120":median("rssKiB"),"samples":rows});
    serde_json::to_writer(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)?,
        &report,
    )?;
    println!(
        "PASS indexed idle, median {} MiB PSS",
        report["pssMiB60to120"]
    );
    Ok(())
}
