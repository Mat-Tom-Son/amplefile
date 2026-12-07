//! Measure what remains in a live vendor process between accepted prompts.
//! This probe operates below the product host, inside a clean Linux namespace.
use super::*;
use std::io::{BufRead, BufReader, Write};
use std::process::ChildStdin;
use std::sync::mpsc::{self, Receiver};
struct Process {
    child: Child,
    stdin: Option<ChildStdin>,
    events: Receiver<Value>,
    tag: String,
}
impl Process {
    fn open(program: &Path, root: &Path, cache: Option<&Path>) -> Result<Self> {
        let tag = format!("pi-reuse-{}", std::process::id());
        let mut cmd = Command::new(program);
        cmd.env_clear()
            .env("HOME", root.join("home"))
            .env("PATH", "/usr/bin:/bin")
            .env("PI_CODING_AGENT_DIR", root.join("pi"))
            .env("AMPLEFILE_WINDOW_TRIAL", &tag)
            .env("LANG", "C.UTF-8")
            .env("TERM", "dumb");
        if let Some(cache) = cache {
            cmd.env("NODE_COMPILE_CACHE", cache);
        }
        let mut child = cmd
            .process_group(0)
            .current_dir(root.join("work"))
            .args([
                "--mode",
                "rpc",
                "--no-extensions",
                "--no-skills",
                "--no-prompt-templates",
                "--model",
                "linux-installed-fixture/fixture-model",
                "--session",
            ])
            .arg(root.join("pi-session.jsonl"))
            .arg("--append-system-prompt")
            .arg(root.join("scope.md"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take();
        let reader = child.stdout.take().unwrap();
        let (tx, events) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(|v| v.ok()) {
                if let Ok(v) = serde_json::from_str::<Value>(&line)
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            stdin,
            events,
            tag,
        })
    }
    fn turn(&mut self, root: &Path, label: &str, peers: &[&Peer]) -> Result<Value> {
        let name = format!("{label}.txt");
        for p in peers {
            p.arm(label.to_owned(), "Finished".to_owned(), name.clone(), false);
        }
        let t = Instant::now();
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"type":"prompt","id":label,"message":label})
        )?;
        stdin.flush()?;
        let mut started = None;
        let until = t + Duration::from_secs(25);
        loop {
            let v = self
                .events
                .recv_timeout(until.saturating_duration_since(Instant::now()))?;
            match v["type"].as_str() {
                Some("agent_start") => started = Some(t.elapsed().as_secs_f64() * 1000.),
                Some("agent_end") => break,
                Some("response") if v["success"] == false => {
                    return Err(format!("Pi rejected the synthetic turn: {}", v["error"]).into());
                }
                _ => {}
            }
        }
        let finished = t.elapsed().as_secs_f64() * 1000.;
        let served = peers
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let snap = p.snapshot();
                (snap.requests > 0).then_some((i, snap))
            })
            .collect::<Vec<_>>();
        ensure(
            served.len() == 1 && served[0].1.requests == 2 && served[0].1.errors.is_empty(),
            "Expected exactly two rounds at one local model peer.",
        )?;
        ensure(
            fs::read_to_string(root.join("work").join(name))? == format!("fixture {label}\n"),
            "The external Pi file effect was wrong.",
        )?;
        Ok(
            json!({"promptToVendorStartMs":started.ok_or("The vendor emitted no agent_start")?,"promptToVendorEndMs":finished,
            "endpointIndex":served[0].0,"system":served[0].1.reuse_context.first(),"modelRounds":served[0].1.requests}),
        )
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        drop(self.stdin.take());
        // Match the production Engine: keep the leader unreaped while the
        // whole vendor group receives TERM, then KILL before releasing it.
        let group = -(self.child.id() as i32);
        unsafe {
            libc::kill(group, libc::SIGTERM);
        }
        sleep(Duration::from_millis(60));
        unsafe {
            libc::kill(group, libc::SIGKILL);
        }
        let _ = self.child.wait();
    }
}
fn cache_files(path: &Path) -> (usize, u64) {
    let mut stack = vec![path.to_path_buf()];
    let mut n = 0;
    let mut bytes = 0;
    while let Some(p) = stack.pop() {
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            if let Ok(m) = e.metadata() {
                if m.is_dir() {
                    stack.push(e.path());
                } else if m.is_file() {
                    n += 1;
                    bytes += m.len();
                }
            }
        }
    }
    (n, bytes)
}
pub(in super::super) fn reuse(app: &App, output: &Path) -> Result<()> {
    ensure(
        fs::read_to_string("/proc/net/dev")?
            .lines()
            .skip(2)
            .filter_map(|l| l.split_once(':'))
            .all(|(i, _)| i.trim() == "lo")
            && std::env::var_os("AMPLEFILE_BENCH_PRIVATE_NET").as_deref()
                == Some(std::ffi::OsStr::new("1")),
        "Run the Pi reuse probe in the documented private network namespace.",
    )?;
    let scratch = tempfile::tempdir()?;
    let root = scratch.path().canonicalize()?;
    for sub in ["home", "pi", "work", "cache"] {
        fs::create_dir(root.join(sub))?;
    }
    fs::copy(app.root.join("pi/models.json"), root.join("pi/models.json"))?;
    let program = app
        .root
        .join("state/engine/tools/pi/bin/pi")
        .canonicalize()?;
    ensure(
        program.starts_with(app.root.join("state/engine/tools/pi/lib/node_modules")),
        "Use a genuine disposable Pi installation.",
    )?;
    let first = Peer::open(&root)?;
    fs::write(
        root.join("scope.md"),
        "The current test assignment has identity AFSYSTEM_SCOPE_FIRST.",
    )?;
    let mut live = Process::open(&program, &root, None)?;
    let cold = live.turn(&root, "AFREUSE-FIRST", &[&first])?;
    let mut warm = Vec::new();
    for i in 0..5 {
        warm.push(live.turn(&root, &format!("AFREUSE-REPEAT-{i}"), &[&first])?);
    }
    let reused = &warm[0];
    let idle = memory::sample(live.child.id(), &live.tag)?;
    // Replace both the system instructions and the selected model endpoint.
    // This simulates settings changes between turns without using real secrets.
    let next = Peer::open(&root)?;
    fs::write(
        root.join("scope.md"),
        "The current test assignment has identity AFSYSTEM_SCOPE_REVISED.",
    )?;
    let changed_live = live.turn(&root, "AFREUSE-CHANGED", &[&first, &next])?;
    drop(live);
    let mut fresh = Process::open(&program, &root, None)?;
    let changed_fresh = fresh.turn(&root, "AFREUSE-FRESH", &[&first, &next])?;
    drop(fresh);
    ensure(
        cold["endpointIndex"] == 0
            && cold["system"]["firstSystem"] == true
            && reused["system"]["firstMessagePresent"] == true
            && changed_fresh["endpointIndex"] == 1
            && changed_fresh["system"]["secondSystem"] == true
            && changed_fresh["system"]["firstSystem"] == false
            && changed_fresh["system"]["firstMessagePresent"] == true,
        &format!(
            "The cold or resumed control did not resolve the expected settings: {cold}, {reused}, {changed_fresh}."
        ),
    )?;
    let cache = root.join("cache");
    let mut samples = Vec::new();
    for i in 0..10 {
        // Alternate the compile-cache and stock launch after populating the
        // cache once. Keep both conditions process-cold with the same Chat.
        let use_cache = i == 0 || i % 2 == 1;
        let mut proc = Process::open(&program, &root, use_cache.then_some(&cache))?;
        let t = proc.turn(&root, &format!("AFREUSE-CACHE-{i}"), &[&next])?;
        drop(proc);
        let (files, bytes) = cache_files(&cache);
        samples.push(json!({"sample":i,"compileCache":use_cache,"result":t,"cacheFiles":files,"cacheBytes":bytes}));
    }
    let source = include_bytes!("reuse.rs");
    let report = json!({"scenario":"Pi warm process viability","platform":env::consts::OS,"architecture":env::consts::ARCH,
      "sourceSha256":format!("{:x}",Sha256::digest(source)),"vendorEntrypointSha256":sha(&program)?,"model":"real Pi with two explicit private loopback model endpoints",
      "sameSessionAcrossLaunches":true,"cold":cold,"sameProcess":warm,"idleVendor":idle,"afterSettingsChangeSameProcess":changed_live,"afterSettingsChangeNewProcess":changed_fresh,
      "processColdCompileCacheExperiment":samples});
    serde_json::to_writer_pretty(fs::File::create_new(output)?, &report)?;
    Ok(())
}
