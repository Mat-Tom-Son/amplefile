//! Isolated, opt-in live vendor sanity check. Preflight makes no model request.
use super::*;
pub(crate) fn run(app: &mut App, seed: &Value, out: &Path) -> Result<()> {
    ensure(
        env::var("AMPLEFILE_BENCH_LIVE_CODEX").as_deref() == Ok("ram-only"),
        "Use the isolated live-Codex launcher.",
    )?;
    let _window = app.open()?;
    let owner = string(seed, "connectedFolderId")?;
    let chat = string(seed, "conversationId")?;
    let model = "gpt-6.2-sol";
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let settings = app.cli(&[
            "connected-folders",
            "worker",
            "show",
            "--connected-folder",
            owner,
        ])?;
        let models = settings["data"]["availableModels"]
            .as_array()
            .ok_or("Model catalog missing")?;
        if models
            .iter()
            .any(|m| m["provider"] == "codex" && m["id"] == model)
        {
            break;
        }
        ensure(
            Instant::now() < deadline,
            "The requested Codex model is unavailable for this profile.",
        )?;
        sleep(Duration::from_millis(900));
    }
    app.cli(&[
        "connected-folders",
        "worker",
        "model",
        "--connected-folder",
        owner,
        "--provider",
        "codex",
        "--model",
        model,
    ])?;
    let after = app.cli(&[
        "connected-folders",
        "worker",
        "show",
        "--connected-folder",
        owner,
    ])?;
    ensure(
        after["data"]["model"] == json!({"provider":"codex","id":model}),
        "Model choice did not read back exactly.",
    )?;
    let mut result = json!({"variant":if app.release{"release"}else{"native"},"model":model,"codexSha256":sha(Path::new(&env::var("AMPLEFILE_BENCH_CODEX_PROGRAM")?))?,"desktopSha256":sha(&app.desktop)?,"cliSha256":sha(&app.cli)?,"modelCatalogAndSelectionVerified":true});
    let live = env::var("AMPLEFILE_BENCH_LIVE_TURN").unwrap_or_default();
    if live.is_empty() {
        serde_json::to_writer_pretty(fs::File::create_new(out)?, &result)?;
        return Ok(());
    }
    let (prompt, word) = match live.as_str() {
        "silver" => (
            "Reply with only the English name of the element with chemical symbol Ag, initial capital, followed by a period. Do not use tools.",
            "Silver",
        ),
        "copper" => (
            "Reply with only the English name of the element with chemical symbol Cu, initial capital, followed by a period. Do not use tools.",
            "Copper",
        ),
        _ => return Err("Unknown live probe input.".into()),
    };
    let expected = format!("{word}.");
    let log = app
        .root
        .join("Linux test folder/.amplefile/conversations")
        .join(format!("{chat}.jsonl"));
    let original = fs::read_to_string(&log)?;
    ensure(
        !original.contains(prompt) && !original.to_lowercase().contains(&word.to_lowercase()),
        "The probe reply already exists in this Chat.",
    )?;
    app.cli(&[
        "chat",
        "rename",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--title",
        "Jasmine",
    ])?;
    let mut screen = Screen::open()?;
    screen.prepare()?;
    screen.open_chat()?;
    sleep(Duration::from_millis(900));
    screen.type_draft(prompt)?;
    let mut frames = vec![(0., screen.right()?.ink())];
    let clock = Instant::now();
    let mut saved = None;
    let mut starts = vec![0.];
    screen.send_return()?;
    loop {
        ensure(
            clock.elapsed() < Duration::from_secs(75),
            "Live reply was absent or did not equal the agreed answer.",
        )?;
        starts.push(clock.elapsed().as_secs_f64() * 1000.);
        let shot = screen.right()?;
        let t = clock.elapsed().as_secs_f64() * 1000.;
        frames.push((t, shot.ink()));
        if saved.is_none()
            && let Ok(text) = fs::read_to_string(&log)
        {
            if text
                .lines()
                .rev()
                .take(8)
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .any(|r| r["role"] == "assistant" && r["content"] == expected)
            {
                saved = Some(t);
            }
        }
        if saved.is_some_and(|ms| t - ms > 700.) {
            break;
        }
        sleep(Duration::from_millis(8));
    }
    let proof = out.with_extension("pgm");
    let t = screen
        .right()?
        .find_paint(word, &frames, Some(proof.clone()), true)?;
    let i = frames
        .iter()
        .position(|(ms, _)| *ms == t)
        .ok_or("Missing captured reply.")?;
    ensure(i > 0, "Live reply was already visible.")?;
    let transcript = app.cli(&[
        "chat",
        "result",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--messages",
        "12",
    ])?;
    let messages = transcript["data"]["messages"]
        .as_array()
        .ok_or("Missing messages")?;
    for (role, text) in [("assistant", expected.as_str()), ("user", prompt)] {
        ensure(
            messages
                .iter()
                .filter(|r| r["role"] == role && r["content"] == text)
                .count()
                == 1,
            "Missing exact prompt or response in the active Chat.",
        )?;
    }
    let turn_id = messages
        .iter()
        .find(|m| m["role"] == "assistant" && m["content"] == expected)
        .and_then(|m| m["turnId"].as_str())
        .map(str::to_owned);
    let journal = fs::read_to_string(app.root.join("state/turns/turns.jsonl"))
        .or_else(|_| fs::read_to_string(app.root.join("turns/turns.jsonl")))?;
    let settled = journal
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|r| {
            r["conversationId"] == chat
                && r["assistantText"] == expected
                && r["status"] == "succeeded"
                && turn_id.as_deref().is_none_or(|t| r["turnId"] == t)
        })
        .ok_or("Missing settled Worker turn in the journal.")?;
    let usage = &settled["usage"];
    if let Some(h) = usage["provider"].as_str() {
        ensure(h == "codex", "The settled turn used a different harness.")?;
    }
    if let Some(m) = usage["modelId"].as_str() {
        ensure(m == model, "The settled turn used a different model.")?;
    }
    result["settledTurn"] = json!({"status":settled["status"],"usageProvider":usage["provider"],"usageModel":usage["modelId"],"inputTokens":usage["inputTokens"],"outputTokens":usage["outputTokens"]});
    result["sample"] = json!({"prompt":prompt,"reply":expected,"returnToFirstVisibleMs":t,"paintSamplingBracketMs":t-starts[i-1],"matchingFrameSha256":sha(&proof)?,"portableReplyObservedMs":saved,"exactReadback":true,"sampledFrames":frames.len()});
    serde_json::to_writer_pretty(fs::File::create_new(out)?, &result)?;
    Ok(())
}
