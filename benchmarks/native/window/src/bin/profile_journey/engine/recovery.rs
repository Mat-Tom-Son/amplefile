//! Exercise the installed admission, last-window, cancellation and recovery
//! contracts. Every effect is confined to the tagged disposable profile.
use super::*;
fn until(msg: &str, mut f: impl FnMut() -> bool) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(25);
    while !f() {
        ensure(Instant::now() < end, msg)?;
        sleep(Duration::from_millis(10));
    }
    Ok(())
}
fn running(peer: &Peer) -> Result<()> {
    until("No streaming Worker.", || {
        peer.snapshot()
            .events
            .iter()
            .any(|e| e.0 == "firstTextEmitted")
    })
}
fn journal_task(app: &App, id: &str) -> Option<String> {
    fs::read_to_string(app.root.join("state/turns/turns.jsonl"))
        .ok()?
        .lines()
        .rev()
        .filter_map(|v| serde_json::from_str::<Value>(v).ok())
        .find(|v| v["requestId"] == id)
        .and_then(|v| v["turnId"].as_str().map(String::from))
}
fn status(app: &mut App, owner: &str, task: &str) -> Result<Value> {
    Ok(app.cli(&[
        "chat",
        "status",
        "--task",
        task,
        "--connected-folder",
        owner,
    ])?["data"]["task"]
        .clone())
}
fn owned_pi(window: &Run, peer: &Peer) -> Result<(u32, String)> {
    let (client, server) = peer
        .snapshot()
        .tcp_pair
        .ok_or("Missing fixture model connection")?;
    let mut inode = None;
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        for line in fs::read_to_string(table)?.lines().skip(1) {
            let cols = line.split_whitespace().collect::<Vec<_>>();
            let port = |i: usize| {
                cols.get(i)
                    .and_then(|c| c.split_once(':'))
                    .and_then(|(_, s)| u16::from_str_radix(s, 16).ok())
            };
            if port(1) == Some(client) && port(2) == Some(server) && cols.get(3) == Some(&"01") {
                inode = cols.get(9).map(|v| format!("socket:[{v}]"));
            }
        }
    }
    let socket = PathBuf::from(inode.ok_or("Pi stream has already closed.")?);
    let mut matches = vec![];
    for (pid, name) in memory::family(window.child.id(), &window.tag) {
        if pid == window.child.id() {
            continue;
        }
        let Ok(files) = fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        if files
            .flatten()
            .any(|fd| fs::read_link(fd.path()).ok().as_ref() == Some(&socket))
        {
            matches.push((pid, name));
        }
    }
    ensure(
        matches.len() == 1,
        &format!("Could not uniquely identify the isolated model client ({matches:?})."),
    )?;
    Ok(matches.remove(0))
}
pub(in super::super) fn recovery(app: &mut App, seed: &Value, output: &Path) -> Result<()> {
    let peer = Peer::open(&app.root)?;
    let mut window = app.open()?;
    let owner = string(seed, "connectedFolderId")?;
    let chat = string(seed, "conversationId")?;
    let mut screen = Screen::open()?;
    screen.prepare()?;

    let receipt = fs::read_to_string("/proc/sys/kernel/random/uuid")?;
    let receipt = receipt.trim();
    let label = format!("AFRECOVERY-{receipt}");
    peer.arm(label.clone(), String::new(), String::new(), true);
    let args = [
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--message",
        &label,
        "--request-id",
        receipt,
    ];
    // Drop the client's output pipe. Depending on admission speed the short
    // client may already have exited; retain its observed state in the record.
    let mut child = app
        .command(&app.cli)
        .args(args)
        .arg("--json")
        .stdout(Stdio::piped())
        .spawn()?;
    drop(child.stdout.take());
    until("The app never journaled the caller-known request.", || {
        journal_task(app, receipt).is_some()
    })?;
    let live_client = child.try_wait()?.is_none();
    if live_client {
        child.kill()?;
    }
    let _ = child.wait()?;
    let task = journal_task(app, receipt).unwrap();
    running(&peer)?;
    let (_, replay) = contracts::probe(app, &args)?;
    let ack = app.cli(&["receipts", "show", "--id", receipt])?;
    ensure(
        ack["data"]["state"] == "ok",
        "Admission receipt lost after client exit.",
    )?;
    let navigation_file = app.root.join("home/Tulip");
    fs::write(&navigation_file, b"disposable navigation probe")?;
    screen.switch_home()?;
    ensure(
        status(app, owner, &task)?["state"] == "running",
        "Switching folders interrupted the active Chat.",
    )?;
    let close = peer.ms();
    screen.close()?;
    let closed = peer.ms();
    let live = status(app, owner, &task)?;
    ensure(
        live["state"] == "running",
        "Last window close lost the active turn.",
    )?;
    peer.finish_hold();
    let wait = app.cli(&[
        "chat",
        "wait",
        "--connected-folder",
        owner,
        "--task",
        &task,
        "--timeout",
        "30",
    ])?;
    let stopped = peer.ms();
    ensure(
        wait["data"]["task"]["state"] == "succeeded" && peer.snapshot().requests == 1,
        "Last window close duplicated or lost the accepted work.",
    )?;
    let history = app.cli(&[
        "chat",
        "result",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--messages",
        "20",
    ])?;
    let messages = history["data"]["messages"]
        .as_array()
        .ok_or("Missing readback")?;
    ensure(
        messages.iter().filter(|m| m["content"] == label).count() == 1
            && messages.iter().any(|m| {
                m["role"] == "assistant"
                    && m["content"]
                        .as_str()
                        .is_some_and(|s| s.contains("settled after the last window closed"))
            }),
        "Last-window settled transcript is incomplete.",
    )?;
    let closed_work = json!({"initialCliStillRunningAtAcceptedJournal":live_client,"replayAccepted":replay["ok"],"originalReceiptState":ack["data"]["state"],"modelTurns":peer.snapshot().requests,"closeSentMs":close,"closeObservedMs":closed,"settledObservedMs":stopped,"inlineUserOccurrences":1,"switchedToVerifiedHome":true});
    let crash_label = format!("AFCRASH-{receipt}");
    peer.arm(crash_label.clone(), String::new(), String::new(), true);
    let sent = app.cli(&[
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--message",
        &crash_label,
    ])?;
    let crash_task = string(&sent["data"], "taskId")?;
    running(&peer)?;
    let (pi, client_process) = owned_pi(&window, &peer)?;
    let killed = peer.ms();
    ensure(
        unsafe { libc::kill(pi as i32, libc::SIGKILL) } == 0,
        "Pi had already exited.",
    )?;
    let (exit, _) = contracts::probe(
        app,
        &[
            "chat",
            "wait",
            "--connected-folder",
            owner,
            "--task",
            crash_task,
            "--timeout",
            "25",
        ],
    )?;
    let failure = status(app, owner, crash_task)?;
    let failed = peer.ms();
    ensure(
        failure["state"] == "failed",
        &format!("Unexpected crash state: {failure}"),
    )?;
    drop(window);
    window = app.open()?;
    let post = status(app, owner, crash_task)?;
    ensure(
        post["state"] == "failed" && peer.snapshot().requests == 1,
        "Restart changed or replayed a failed turn.",
    )?;
    ensure(
        window.child.try_wait()?.is_none(),
        "Restarted desktop exited.",
    )?;
    let question_label = format!("AFQUESTION-{receipt}");
    peer.arm(question_label.clone(), String::new(), String::new(), true);
    let started = app.cli(&[
        "chat",
        "send",
        "--connected-folder",
        owner,
        "--conversation",
        chat,
        "--message",
        &question_label,
    ])?;
    let question_task = string(&started["data"], "taskId")?;
    running(&peer)?;
    let asked = app.cli(&[
        "chat",
        "ask",
        "--connected-folder",
        owner,
        "--task",
        question_task,
        "--question",
        "Which sample?",
        "--to",
        "person",
    ])?;
    let q = string(&asked["data"]["question"], "questionId")?;
    let ask_ms = peer.ms();
    peer.finish_hold();
    let (_, waiting) = contracts::probe(
        app,
        &[
            "chat",
            "wait",
            "--connected-folder",
            owner,
            "--task",
            question_task,
            "--timeout",
            "20",
        ],
    )?;
    ensure(
        waiting["data"]["waitState"] == "waiting",
        "The CLI wait did not return the durable waiting state.",
    )?;
    let graph_id = string(&asked["data"]["question"], "requestId")?;
    let open = app.cli(&["requests", "show", "--request", graph_id])?;
    ensure(
        open.to_string().contains(q) && open.to_string().contains("waiting"),
        "Request has no durable waiting question.",
    )?;
    drop(window);
    let _last_window = app.open()?;
    let reopened = app.cli(&["requests", "show", "--request", graph_id])?;
    ensure(
        reopened.to_string().contains(q),
        "Question missing on restart.",
    )?;
    let answer_label = format!("AFANSWER-{receipt}");
    let filename = format!("answer-{receipt}.txt");
    peer.arm(
        answer_label.clone(),
        "Resolved".into(),
        filename.clone(),
        false,
    );
    let answer = [
        "chat",
        "answer",
        "--connected-folder",
        owner,
        "--question",
        q,
        "--answer",
        &answer_label,
    ];
    let first = app.cli(&answer)?;
    let (_, duplicate) = contracts::probe(app, &answer)?;
    let child = string(&first["data"]["continuation"], "taskId")?;
    let settled_answer = app.cli(&[
        "chat",
        "wait",
        "--connected-folder",
        owner,
        "--task",
        child,
        "--timeout",
        "25",
    ])?;
    let final_request = app.cli(&["requests", "show", "--request", graph_id])?;
    ensure(
        settled_answer["data"]["task"]["state"] == "succeeded"
            && peer.snapshot().requests == 2
            && fs::read_to_string(app.root.join("Linux test folder").join(&filename))?
                == format!("fixture {answer_label}\n")
            && final_request.to_string().contains(q)
            && final_request.to_string().contains(child),
        "The accepted answer did not produce one settled child and an exact file.",
    )?;
    let question = json!({"askedMs":ask_ms,"waitState":waiting["data"]["waitState"],"visibleAfterRestart":true,"secondAnswerAccepted":duplicate["ok"],"continuationTaskId":child,"modelRoundsAfterAnswer":peer.snapshot().requests,"settled":settled_answer["data"]["task"]["state"],"fileVerified":true});
    let report = json!({"scenario":"ENG-02","variant":if app.release{"release"}else{"native"},"desktopSha256":sha(&app.desktop)?,"cliSha256":sha(&app.cli)?,"callerExitAndLastWindow":closed_work,"question":question,"externalHarnessCrash":{"processName":client_process,"killedMs":killed,"failureObservedMs":failed,"failureLatencyMs":failed-killed,"waitExit":exit["exitCode"],"state":post["state"],"modelTurnsIncludingRestart":1},"commands":app.observations});
    serde_json::to_writer_pretty(fs::File::create_new(output)?, &report)?;
    Ok(())
}
