//! Compare the two installed products using the same genuine release-seeded
//! folder and external Pi. All timestamps are monotonic milliseconds from the
//! private model peer. Each sample records raw boundaries separately.
use super::*;
#[path = "engine/mcp.rs"]
mod mcp;
pub(super) use mcp::qualify as qualify_tools;
#[path = "engine/cpu.rs"]
mod cpu;
pub(crate) use cpu::sample as sample_cpu;
#[path = "engine/reuse.rs"]
mod reuse_probe;
#[path = "engine/wire.rs"]
mod wire;
pub(super) use reuse_probe::reuse;
pub(super) use wire::vendor_entry;
#[path = "engine/peer.rs"]
mod peer;
#[path = "engine/screen.rs"]
mod screen;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
#[path = "engine/automation.rs"]
mod watch_test;
pub(super) use watch_test::automation;
#[path = "engine/recovery.rs"]
mod recovery_test;
use peer::Peer;
pub(super) use recovery_test::recovery;
use screen::Screen;
#[path = "engine/visible.rs"]
mod visible;
pub(super) use visible::run as visible_reply;
#[path = "engine/live_visible.rs"]
mod live_visible;
pub(super) use live_visible::run as live_codex;
const WORDS: &[&str] = &[
    "Vermilion",
    "Magnolia",
    "Turquoise",
    "Glacier",
    "Orchard",
    "Marigold",
    "Sparrow",
    "Lavender",
    "Maple",
    "Otter",
    "Salmon",
    "Cedar",
    "Dahlia",
    "Indigo",
    "Meadow",
    "Ribbon",
    "Velvet",
    "Topaz",
    "Jasper",
    "Canvas",
    "Apricot",
    "Amber",
    "Mosaic",
    "Tulip",
    "Fuchsia",
    "Granite",
    "Morning",
    "Pencil",
    "Peony",
    "Hibiscus",
    "Robin",
    "Laurel",
    "Melody",
    "Clover",
    "Summit",
    "Poppy",
    "Ocean",
    "Violet",
    "Dawn",
    "Daisy",
    "Linen",
    "Hazel",
    "Juniper",
    "Pollen",
    "Honey",
    "Garnet",
    "Aspen",
    "Beryl",
    "Spruce",
    "Snowdrop",
    "Island",
    "Blossom",
    "Rocket",
    "Bridge",
    "Button",
    "Autumn",
];
pub(super) fn run(app: &mut App, seed: &Value, output: &Path) -> Result<()> {
    let peer = Peer::open(&app.root)?;
    let wire = wire::Observer::install(&app.root, &peer)?;
    let mut window = app.open()?;
    let mut screen = Screen::open()?;
    screen.prepare()?;
    let owner = string(seed, "connectedFolderId")?;
    let chat = string(seed, "conversationId")?;
    let folder = app.root.join("Linux test folder");
    let log = folder
        .join(".amplefile/conversations")
        .join(format!("{chat}.jsonl"));
    ensure(log.is_file(), "Missing seeded portable conversation.")?;
    // A short explicit title keeps sidebar calibration independent of
    // the application's file density and OCR language segmentation.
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
    screen.open_chat()?;
    let idle = cpu::Cpu::start(&window);
    sleep(Duration::from_millis(1700));
    let idle = idle.finish()?;
    let active = cpu::Cpu::start(&window);
    let mut results = Vec::new();
    let prior = fs::read_to_string(&log)?;
    let samples = env::var("AMPLEFILE_BENCH_TURNS")
        .ok()
        .map(|v| v.parse::<usize>())
        .transpose()?
        .unwrap_or(6);
    ensure(
        (2..=30).contains(&samples),
        "Choose 2 to 30 turns per process session.",
    )?;
    let words = WORDS
        .iter()
        .copied()
        .filter(|w| !prior.contains(&format!("{w} complete.")))
        .take(samples)
        .collect::<Vec<_>>();
    ensure(
        words.len() == samples,
        "Seed a fresh fixture to obtain unique first-paint calibration words.",
    )?;
    for (i, word) in words.into_iter().enumerate() {
        let label = format!(
            "AFBENCH-{}-{}-{i}",
            if app.release { "release" } else { "native" },
            std::process::id()
        );
        let name = format!("{label}.txt");
        let file = folder.join(&name);
        ensure(!file.exists(), "Existing effect path.")?;
        if let Some(wire) = &wire {
            wire.expect(&label)?;
        }
        peer.arm(label.clone(), word.into(), name.clone(), false);
        let begin = peer.ms();
        let before = screen.right()?.ink();
        let stop = Arc::new(AtomicBool::new(false));
        let (done, clock) = (stop.clone(), peer.clock);
        let portable = log.clone();
        let expected = format!("{word} complete.");
        let effect = file.clone();
        let bytes = format!("fixture {label}\n");
        let monitor = thread::spawn(move || -> std::result::Result<_, String> {
            let screen = Screen::open().map_err(|e| e.to_string())?;
            let mut frames = vec![(begin, before)];
            let mut user = None;
            let mut written = None;
            let mut reply = None;
            let until = Instant::now() + Duration::from_secs(40);
            while Instant::now() < until && !done.load(Ordering::Acquire) {
                let snap = screen.right().map_err(|e| e.to_string())?;
                let t = clock.elapsed().as_secs_f64() * 1000.;
                frames.push((t, snap.ink()));
                if user.is_none() || reply.is_none() {
                    if let Ok(s) = fs::read_to_string(&portable) {
                        for row in s
                            .lines()
                            .rev()
                            .take(15)
                            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                        {
                            if user.is_none() && row["role"] == "user" && row["content"] == label {
                                user = Some(t);
                            }
                            if reply.is_none()
                                && row["role"] == "assistant"
                                && row["content"] == expected
                            {
                                reply = Some(t);
                            }
                        }
                    }
                }
                if written.is_none() && fs::read_to_string(&effect).ok().as_ref() == Some(&bytes) {
                    written = Some(t);
                }
                sleep(Duration::from_millis(12));
            }
            Ok((frames, user, written, reply))
        });
        let label = peer.snapshot().label;
        let sent = app.cli(&[
            "chat",
            "send",
            "--connected-folder",
            owner,
            "--conversation",
            chat,
            "--message",
            &label,
        ])?;
        let ack = peer.ms();
        let task = string(&sent["data"], "taskId")?;
        let wait = app.cli(&[
            "chat",
            "wait",
            "--connected-folder",
            owner,
            "--task",
            task,
            "--timeout",
            "35",
        ])?;
        ensure(
            wait["data"]["task"]["state"] == "succeeded",
            &format!(
                "Worker failed: {:?} {:?}",
                wait["data"]["task"],
                peer.snapshot().errors
            ),
        )?;
        let settled = peer.ms();
        sleep(Duration::from_millis(550));
        stop.store(true, Ordering::Release);
        let (frames, user, effect, reply) =
            monitor.join().map_err(|_| "Screen monitor failed.")??;
        let painted = screen.right()?.first_paint(
            word,
            &frames,
            (i == 0
                && env::var_os("AMPLEFILE_BENCH_PIXELS").as_deref()
                    == Some(std::ffi::OsStr::new("1")))
            .then(|| output.with_extension("pgm")),
        )?;
        let p = peer.snapshot();
        ensure(
            p.requests == 2 && p.errors.is_empty(),
            &format!(
                "Expected one file-producing round and one reply round: {} {:?} {:?}",
                p.requests, p.events, p.errors
            ),
        )?;
        let find = |key: &str| p.events.iter().find(|(s, _)| s == key).map(|(_, ms)| *ms);
        let first = find("firstTextEmitted").ok_or("First model event was missing.")?;
        let last = find("lastModelEvent").ok_or("Final model event was missing.")?;
        ensure(
            painted >= first && effect.is_some() && reply.is_some() && user.is_some(),
            "Expected independently observed admission, one file, painted word, and portable reply.",
        )?;
        let durable = reply.unwrap();
        let status = app.cli(&["receipts", "show", "--id", string(&sent, "receiptId")?])?;
        ensure(status["data"]["state"] == "ok", "Missing accepted receipt.")?;
        let confirmed = app.cli(&[
            "chat",
            "result",
            "--connected-folder",
            owner,
            "--conversation",
            chat,
            "--messages",
            "25",
        ])?;
        let messages = confirmed["data"]["messages"]
            .as_array()
            .ok_or("Missing installed Chat result")?;
        let final_text = format!("{word} complete.");
        ensure(
            messages
                .iter()
                .filter(|m| m["role"] == "user" && m["content"] == label)
                .count()
                == 1
                && messages
                    .iter()
                    .filter(|m| m["role"] == "assistant" && m["content"] == final_text)
                    .count()
                    == 1,
            "The CLI did not read back the unique durable prompt and answer exactly once.",
        )?;
        let wire_times = if let Some(wire) = &wire {
            let (prompt, accepted, text, ended) = wire.times(&label)?;
            ensure(
                text <= painted && first <= text + 1. && ended <= durable + 1.,
                "The vendor and app observation clocks disagree.",
            )?;
            json!({"promptMs":prompt,"piAgentStartMs":accepted,"sendToPiStartMs":accepted-begin,"promptToPiStartMs":accepted-prompt,"piStartToModelRequestMs":find("modelRequest1").unwrap()-accepted,"firstPiTextMs":text,"piAgentEndMs":ended,"sendToPromptMs":prompt-begin,"promptToModelRequestMs":find("modelRequest1").unwrap()-prompt,
                "modelFirstToPiTextMs":text-first,"piFirstTextToPaintMs":painted-text,"piEndToPortableMs":durable-ended})
        } else {
            Value::Null
        };
        results.push(json!({"vendorWire":wire_times,"cliExactReadback":true,"sample":i,"cold":i==0,"beginMs":begin,"cliAcknowledgedMs":ack,"portableUserMs":user,"fileObservedMs":effect,"firstPaintMs":painted,"portableReplyMs":durable,"waitReturnedMs":settled,"modelEvents":p.events,"peerServiceMs":find("toolCallEmitted").unwrap()-find("modelRequest1").unwrap()+last-find("modelRequest2").unwrap(),"modelRounds":p.requests,"backgroundModelRequests":p.background_requests,"sampledFrames":frames.len(),"firstModelRequestMinusSendMs":find("modelRequest1").unwrap()-begin,"firstPaintMinusEmitMs":painted-first,"portableMinusLastEventMs":durable-last}));
        eprintln!(
            "{} sample {}: first paint {:.1} ms after first model text",
            if app.release { "release" } else { "native" },
            i,
            painted - first
        );
    }
    let active = active.finish()?;
    let stop = stop_trial(app, owner, chat, &peer)?;
    let _ = window.child.try_wait()?;
    let result = json!({"scenarios":["ENG-01","ENG-02"],"variant":if app.release{"release"}else{"native"},"desktopSha256":sha(&app.desktop)?,"cliSha256":sha(&app.cli)?,"externalHarness":"release-installed Pi; synthetic loopback model; one real file write per successful turn","sampleRate":"right-pane X11 ink every 12 ms plus capture and reading the portable log; OCR calibration after settlement","cpu":{"idle":idle,"active":active,"scope":"tagged application process tree, external harness included; 100ms sampling excludes short-lived processes that exit between samples"},"warmSamples":results.iter().skip(1).count(),"samples":results,"stop":stop,"commands":app.observations});
    serde_json::to_writer_pretty(fs::File::create_new(output)?, &result)?;
    Ok(())
}
fn stop_trial(app: &mut App, owner: &str, chat: &str, peer: &Peer) -> Result<Value> {
    let label = format!("AFBENCH-STOP-{}", std::process::id());
    peer.arm(label.clone(), "".into(), "".into(), true);
    let sent = app.cli(&[
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--message",
        &label,
    ])?;
    let task = string(&sent["data"], "taskId")?;
    let until = Instant::now() + Duration::from_secs(20);
    while !peer
        .snapshot()
        .events
        .iter()
        .any(|e| e.0 == "firstTextEmitted")
    {
        ensure(Instant::now() < until, "No open model stream to stop.")?;
        sleep(Duration::from_millis(8));
    }
    let folder = app.root.join("Linux test folder");
    let name = format!("fence-{}.txt", std::process::id());
    let guarded = folder.join(&name);
    fs::write(&guarded, b"disposable test file")?;
    let deletion = [
        "files",
        "delete",
        "--connected-folder",
        owner,
        "--path",
        name.as_str(),
    ];
    let (_, busy) = contracts::probe(app, &deletion)?;
    ensure(
        busy["ok"] == false && guarded.is_file(),
        "A live Worker must block deletion.",
    )?;
    let t = peer.ms();
    let stop = app.cli(&[
        "chat",
        "abort",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
    ])?;
    let ack = peer.ms();
    let (wait_meta, wait) = contracts::probe(
        app,
        &[
            "chat",
            "wait",
            "--connected-folder",
            owner,
            "--task",
            task,
            "--timeout",
            "20",
        ],
    )?;
    let waited = peer.ms();
    let status = app.cli(&[
        "chat",
        "status",
        "--connected-folder",
        owner,
        "--task",
        task,
    ])?;
    let state = status["data"]["task"]["state"].clone();
    ensure(
        matches!(state.as_str(), Some("aborted" | "stopped" | "cancelled")),
        &format!("Unexpected stopped state: {state}"),
    )?;
    let cleared = app.cli(&deletion)?;
    let unblocked = peer.ms();
    ensure(!guarded.exists(), "Deletion remained fenced after Stop.")?;
    Ok(
        json!({"stopSentMs":t,"waitExit":wait_meta["exitCode"],"waitState":wait["data"]["task"]["state"],"fileUnblockedObservedMs":unblocked,"fileBusyCode":busy["error"]["code"],"deleteReceipt":cleared.get("receiptId").is_some(),"stopReturnedMs":ack,"settledObservedMs":waited,"ackMs":ack-t,"state":state,"receipt":stop.get("receiptId").is_some(),"modelEvents":peer.snapshot().events}),
    )
}
