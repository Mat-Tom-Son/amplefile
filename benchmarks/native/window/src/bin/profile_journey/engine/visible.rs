//! Delivered keyboard input to independently observed Worker reply pixels.
use super::*;
pub(crate) fn run(app: &mut App, seed: &Value, output: &Path) -> Result<()> {
    let peer = Peer::open(&app.root)?;
    let wire = wire::Observer::install(&app.root, &peer)?;
    let _window = app.open()?;
    let mut screen = Screen::open()?;
    screen.prepare()?;
    let owner = string(seed, "connectedFolderId")?;
    let chat = string(seed, "conversationId")?;
    let folder = app.root.join("Linux test folder");
    let log = folder
        .join(".amplefile/conversations")
        .join(format!("{chat}.jsonl"));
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
    // Qualification measures an already-open, settled Chat on both products.
    screen.open_chat()?;
    sleep(Duration::from_millis(900));
    let prior = fs::read_to_string(&log)?;
    let count = env::var("AMPLEFILE_BENCH_TURNS")
        .ok()
        .map(|s| s.parse::<usize>())
        .transpose()?
        .unwrap_or(4);
    ensure(
        (1..=4).contains(&count),
        "Choose 1–4 keyboard turns per session.",
    )?;
    let prompts = [
        "Please file sample one",
        "Please file sample two",
        "Please file sample three",
        "Please file sample four",
    ];
    let mut results = vec![];
    for i in 0..count {
        let prompt = prompts[i];
        let word = WORDS[i];
        let answer = format!("{word} complete.");
        ensure(
            !prior.contains(prompt) && !prior.contains(&answer),
            "Restore the original fixture before each session.",
        )?;
        let name = format!("visible-sample-{i}.txt");
        let effect = folder.join(&name);
        ensure(!effect.exists(), "Unexpected preexisting Worker output.")?;
        if let Some(w) = &wire {
            w.expect(prompt)?;
        }
        peer.arm(prompt.into(), word.into(), name.clone(), false);
        screen.type_draft(prompt)?;
        let before = screen.right()?.ink();
        let mut frames = vec![(peer.ms(), before)];
        let begin = peer.ms();
        screen.send_return()?;
        let dispatched = peer.ms();
        let deadline = Instant::now() + Duration::from_secs(45);
        let mut portable_user = None;
        let mut portable_reply = None;
        let mut written = None;
        let mut starts = vec![frames[0].0];
        loop {
            ensure(
                Instant::now() < deadline,
                "Timed out waiting for the typed Worker prompt to settle.",
            )?;
            let capture_start = peer.ms();
            let image = screen.right()?;
            let observed = peer.ms();
            starts.push(capture_start);
            frames.push((observed, image.ink()));
            if portable_reply.is_none() || portable_user.is_none() {
                if let Ok(text) = fs::read_to_string(&log) {
                    for row in text
                        .lines()
                        .rev()
                        .take(12)
                        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                    {
                        if row["role"] == "user" && row["content"] == prompt {
                            portable_user.get_or_insert(observed);
                        }
                        if row["role"] == "assistant" && row["content"] == answer {
                            portable_reply.get_or_insert(observed);
                        }
                    }
                }
            }
            if written.is_none()
                && fs::read_to_string(&effect).ok() == Some(format!("fixture {prompt}\n"))
            {
                written = Some(observed);
            }
            if portable_reply.is_some_and(|t| observed - t > 750.) {
                break;
            }
            sleep(Duration::from_millis(8));
        }
        let path = output.with_extension(format!("turn-{}.pgm", i + 1));
        let paint = screen
            .right()?
            .find_paint(word, &frames, Some(path.clone()), true)?;
        let k = frames
            .iter()
            .position(|(t, _)| *t == paint)
            .ok_or("missing paint sample")?;
        let p = peer.snapshot();
        ensure(
            k > 0
                && written.is_some()
                && portable_user.is_some()
                && p.requests == 2
                && p.errors.is_empty(),
            "First appearance, admitted prompt, exact file bytes and two model calls are required.",
        )?;
        let event = |name: &str| {
            p.events
                .iter()
                .find(|(e, _)| e == name)
                .map(|(_, t)| *t)
                .ok_or_else(|| format!("Missing event {name}"))
        };
        let first = event("firstTextEmitted")?;
        let last = event("lastModelEvent")?;
        ensure(
            paint >= first,
            "Reply appeared before its controlled model emitted it.",
        )?;
        let vend = if let Some(w) = &wire {
            let (prompt, start, text, end) = w.times(prompt)?;
            ensure(
                first <= text + 1. && text <= paint + 1.,
                "Vendor wire and displayed pixels disagree.",
            )?;
            json!({"promptMs":prompt,"agentStartMs":start,"firstTextMs":text,"agentEndMs":end,"firstTextToVisibleMs":paint-text})
        } else {
            Value::Null
        };
        let check = app.cli(&[
            "chat",
            "result",
            "--connected-folder",
            owner,
            "--conversation",
            chat,
            "--messages",
            "30",
        ])?;
        let rows = check["data"]["messages"]
            .as_array()
            .ok_or("Missing CLI readback.")?;
        for (role, text) in [("user", prompt), ("assistant", answer.as_str())] {
            ensure(
                rows.iter()
                    .filter(|r| r["role"] == role && r["content"] == text)
                    .count()
                    == 1,
                "Expected exactly one matching message from the ordinary CLI.",
            )?;
        }
        let kind = if i == 0 {
            "first-after-launch"
        } else {
            "subsequent"
        };
        eprintln!(
            "{} {kind}: Return -> reply {:.1}ms; model emit -> reply {:.1}ms",
            if app.release { "release" } else { "native" },
            paint - begin,
            paint - first
        );
        results.push(json!({"turn":i+1,"condition":kind,"prompt":prompt,"reply":answer,"inputStartMs":begin,"inputAcknowledgedMs":dispatched,"priorNonmatchingCaptureStartMs":starts[k-1],"firstMatchingCaptureEndMs":paint,"firstModelTextMs":first,"returnToFirstVisibleMs":paint-begin,"modelEmitToFirstVisibleMs":paint-first,"paintSamplingBracketMs":paint-starts[k-1],"vendorWire":vend,"realFileObservedMs":written,"portableUserMs":portable_user,"portableReplyMs":portable_reply,"lastModelEventMs":last,"modelEvents":p.events,"realToolRoundTrips":p.requests,"backgroundModelRequests":p.background_requests,"sampledFrames":frames.len(),"firstFrameProofSha256":sha(&path)?}));
    }
    let pi = app
        .root
        .join("state/engine/tools/pi/lib/node_modules/@earendil-works/pi-coding-agent");
    let package: Value = serde_json::from_slice(&fs::read(pi.join("package.json"))?)?;
    let real_pi = pi.join(
        package["bin"]["pi"]
            .as_str()
            .ok_or("Missing real Pi entrypoint.")?,
    );
    let host = app.desktop.with_file_name("amplefile-engine");
    let result = json!({"variant":if app.release{"release"}else{"native"},"desktopSha256":sha(&app.desktop)?,"cliSha256":sha(&app.cli)?,"nativeEngineSha256":(!app.release).then(||sha(&host)).transpose()?,"piVersion":package["version"],"piExecutableSha256":sha(&real_pi)?,"model":"linux-installed-fixture/fixture-model","samples":results});
    serde_json::to_writer_pretty(fs::File::create_new(output)?, &result)?;
    Ok(())
}
