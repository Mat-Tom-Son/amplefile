//! Transparent, optional Pi RPC timing in a private, release-seeded profile.
//! The vendor binary, arguments, working directory, stdout bytes and exit code
//! all survive the interposition. No prompt or reply is stored.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::{fs::symlink, process::ExitStatusExt},
    sync::Mutex,
};
const INTERPOSER: &str = ".amplefile-timing-pi";
const ORIGINAL: &str = ".amplefile-timing-original";
const TRACE: &str = ".amplefile-timing-events.jsonl";
const EXPECT: &str = ".amplefile-timing-marker";
fn monotonic_ms() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    assert_eq!(
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) },
        0
    );
    ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 * 1e-6
}
pub(super) struct Observer {
    bin: PathBuf,
    files: Option<tempfile::TempDir>,
    published: PathBuf,
    offset: f64,
}
impl Observer {
    pub(super) fn install(root: &Path, peer: &Peer) -> Result<Option<Self>> {
        if env::var_os("AMPLEFILE_BENCH_PI_WIRE").as_deref() != Some(std::ffi::OsStr::new("1")) {
            return Ok(None);
        }
        let bin = root.join("state/engine/tools/pi/bin");
        let pi = bin.join("pi");
        let target = fs::read_link(&pi)?;
        let resolved = pi.canonicalize()?;
        ensure(
            resolved.starts_with(root.join("state/engine/tools/pi/lib/node_modules"))
                && resolved.is_file(),
            "Wire timing requires the genuine release's managed external Pi launcher.",
        )?;
        let files = tempfile::Builder::new()
            .prefix(".timing-")
            .tempdir_in(&bin)?;
        fs::copy(env::current_exe()?, files.path().join(INTERPOSER))?;
        symlink(&resolved, files.path().join(ORIGINAL))?;
        symlink(target, files.path().join("restore"))?;
        fs::File::create_new(files.path().join(TRACE))?;
        let published = files.path().strip_prefix(&bin)?.join(INTERPOSER);
        symlink(&published, files.path().join("publish"))?;
        fs::rename(files.path().join("publish"), pi)?;
        Ok(Some(Self {
            bin,
            files: Some(files),
            published,
            offset: monotonic_ms() - peer.ms(),
        }))
    }
    pub(super) fn expect(&self, marker: &str) -> Result<()> {
        fs::write(self.files.as_ref().unwrap().path().join(EXPECT), marker)?;
        Ok(())
    }
    pub(super) fn times(&self, marker: &str) -> Result<(f64, f64, f64, f64)> {
        let log = fs::read_to_string(self.files.as_ref().unwrap().path().join(TRACE))?;
        let events = log
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v["marker"] == marker)
            .collect::<Vec<_>>();
        let get = |key: &str| -> Result<f64> {
            events
                .iter()
                .find(|v| v["event"] == key)
                .and_then(|v| v["ms"].as_f64())
                .map(|t| t - self.offset)
                .ok_or_else(|| {
                    format!(
                        "Missing actual Pi {key} boundary. Observed {:?}",
                        events.iter().map(|v| &v["event"]).collect::<Vec<_>>()
                    )
                    .into()
                })
        };
        Ok((
            get("prompt")?,
            get("agent-start")?,
            get("first-text")?,
            get("agent-end")?,
        ))
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        if fs::read_link(self.bin.join("pi")).ok().as_ref() == Some(&self.published) {
            let files = self.files.take().unwrap();
            if fs::rename(files.path().join("restore"), self.bin.join("pi")).is_err() {
                // A failed restore must leave a working launcher in place.
                let _ = files.keep();
            }
        }
    }
}
#[derive(Default)]
struct Trace {
    marker: String,
    first_text: bool,
}
fn mark(file: &mut fs::File, label: &str, event: &str, ms: f64) -> io::Result<()> {
    let mut line = serde_json::to_vec(&json!({"marker":label,"event":event,"ms":ms}))?;
    line.push(b'\n');
    file.write_all(&line)
}
pub(in super::super) fn vendor_entry() -> Result<bool> {
    let own = env::current_exe()?;
    if own.file_name() != Some(std::ffi::OsStr::new(INTERPOSER)) {
        return Ok(false);
    }
    let dir = own.parent().ok_or("Invalid timing executable path")?;
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let mut cmd = Command::new(dir.join(ORIGINAL));
    cmd.args(&args);
    if !args.windows(2).any(|a| a[0] == "--mode" && a[1] == "rpc") {
        return Err(cmd.exec().into());
    }
    // If the owning host kills only the benchmark wrapper, its external
    // child must also terminate. The product normally signals its whole group.
    let parent = std::process::id() as i32;
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "Parent exited"));
            }
            Ok(())
        });
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take().ok_or("Missing Pi stdin")?;
    let output = child.stdout.take().ok_or("Missing Pi stdout")?;
    let trace = Arc::new(Mutex::new(Trace::default()));
    let mut file = fs::OpenOptions::new().append(true).open(dir.join(TRACE))?;
    let into = trace.clone();
    let mut inbound = file.try_clone()?;
    let expected = dir.join(EXPECT);
    thread::spawn(move || -> io::Result<()> {
        let stdin = io::stdin();
        let mut src = stdin.lock();
        let mut line = Vec::new();
        loop {
            line.clear();
            if src.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            let t = monotonic_ms();
            if let Ok(v) = serde_json::from_slice::<Value>(&line)
                && v["type"] == "prompt"
            {
                let message = v["message"].as_str().unwrap_or_default();
                let want = fs::read_to_string(&expected).unwrap_or_default();
                let marker = if !want.is_empty() && message.contains(&want) {
                    want.as_str()
                } else {
                    ""
                };
                let mut state = into.lock().unwrap();
                state.marker = marker.into();
                state.first_text = false;
                if !marker.is_empty() {
                    mark(&mut inbound, marker, "prompt", t)?;
                }
            }
            input.write_all(&line)?;
            input.flush()?;
        }
        Ok(())
    });
    let mut src = BufReader::new(output);
    let mut line = Vec::new();
    let stdout = io::stdout();
    let mut dest = stdout.lock();
    loop {
        line.clear();
        if src.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let t = monotonic_ms();
        dest.write_all(&line)?;
        dest.flush()?;
        let Ok(v) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let mut state = trace.lock().unwrap();
        if state.marker.is_empty() {
            continue;
        }
        if v["type"] == "message_update"
            && v["assistantMessageEvent"]["type"] == "text_delta"
            && !state.first_text
            && v["assistantMessageEvent"]["delta"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
        {
            mark(&mut file, &state.marker, "first-text", t)?;
            state.first_text = true;
        } else if v["type"] == "agent_start" {
            mark(&mut file, &state.marker, "agent-start", t)?;
        } else if v["type"] == "agent_end" {
            mark(&mut file, &state.marker, "agent-end", t)?;
        }
    }
    let status = child.wait()?;
    std::process::exit(
        status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(1)),
    )
}
