//! Run AT-SPI and X11 in a disposable process. The running Engine image is the
//! helper artifact: execute that exact inode and negotiate the wire version.
use crate::{linux, state, ErrorCode, ProtocolError};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Write},
    os::unix::process::CommandExt,
    process::Stdio,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::Mutex as AsyncMutex,
};

const VERSION: u32 = 4;
const MAX_REQUEST: usize = 256 * 1024;
const MAX_REPLY: usize = 40 * 1024 * 1024;
const CHANGED: &str = "The Linux Computer Control helper changed. Reinstall AmpleFile.";

#[derive(Default)]
pub(crate) struct HelperState {
    process: AsyncMutex<Option<Helper>>,
    generation: AtomicU64,
}

struct Helper {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

/// Dropping a dispatched call (including on Stop) drops its unreplied helper.
struct Dispatch<'a> {
    helper: Option<Helper>,
    generation: &'a AtomicU64,
}
impl Drop for Dispatch<'_> {
    fn drop(&mut self) {
        if self.helper.is_some() {
            self.generation.fetch_add(1, Ordering::Release);
        }
    }
}

impl Helper {
    fn spawn() -> io::Result<Self> {
        let parent = std::process::id();
        let mut command = Command::new(format!("/proc/{parent}/exe"));
        command
            .arg("--linux-computer-helper")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        // The Engine owns this helper even if the Engine itself crashes.
        // SAFETY: The pre-exec closure uses only syscalls and constructs errors from errno or a kind.
        unsafe {
            command.as_std_mut().pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(io::Error::from(io::ErrorKind::Interrupted));
                }
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other(CHANGED))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other(CHANGED))?;
        Ok(Self {
            child,
            input,
            output: BufReader::new(output),
        })
    }

    async fn receive(&mut self) -> io::Result<Value> {
        let mut bytes = Vec::new();
        let end = AsyncReadExt::take(&mut self.output, (MAX_REPLY + 1) as u64)
            .read_until(b'\n', &mut bytes)
            .await?;
        if end == 0 || end > MAX_REPLY || bytes.last() != Some(&b'\n') {
            return Err(io::Error::other(CHANGED));
        }
        let frame: Value = serde_json::from_slice(&bytes).map_err(|_| io::Error::other(CHANGED))?;
        if frame["version"] != VERSION {
            return Err(io::Error::other(CHANGED));
        }
        Ok(frame)
    }
}

impl HelperState {
    pub(crate) async fn generation(&self) -> u64 {
        let mut slot = self.process.lock().await;
        if slot
            .as_mut()
            .is_some_and(|helper| !matches!(helper.child.try_wait(), Ok(None)))
        {
            slot.take();
            self.generation.fetch_add(1, Ordering::Release);
        }
        self.generation.load(Ordering::Acquire)
    }

    async fn call(&self, method: &str, args: &Value) -> Result<Value, ProtocolError> {
        let request = serde_json::to_vec(&json!({"method":method,"args":args}))
            .map_err(|error| ProtocolError::new(error.to_string(), ErrorCode::InternalError))?;
        if request.len() >= MAX_REQUEST {
            return Err(ProtocolError::new(
                "Computer Control request is too large.",
                ErrorCode::InvalidRequest,
            ));
        }
        let interrupted = |reason: &str| {
            ProtocolError::new(
                format!("Computer helper '{method}' {reason}; its external effects are uncertain."),
                ErrorCode::InterruptedUnknown,
            )
        };
        let failed =
            |error: io::Error| ProtocolError::new(error.to_string(), ErrorCode::InternalError);
        let mut slot = self.process.lock().await;
        let mut dispatch = Dispatch {
            helper: slot.take(),
            generation: &self.generation,
        };
        if dispatch.helper.is_none() {
            // Linux binds the parent-death signal to the thread that spawns.
            // The runtime worker outlives the host's individual request thread.
            let helper = tokio::spawn(async { Helper::spawn() })
                .await
                .map_err(|error| failed(io::Error::other(error)))?
                .map_err(failed)?;
            dispatch.helper = Some(helper);
            let helper = dispatch
                .helper
                .as_mut()
                .ok_or_else(|| failed(io::Error::other(CHANGED)))?;
            let hello = tokio::time::timeout(Duration::from_secs(5), helper.receive())
                .await
                .map_err(|_| failed(io::Error::other(CHANGED)))?
                .map_err(failed)?;
            if hello["ready"] != true {
                return Err(failed(io::Error::other(CHANGED)));
            }
        }
        let helper = dispatch
            .helper
            .as_mut()
            .ok_or_else(|| failed(io::Error::other(CHANGED)))?;
        let exchange = async {
            helper.input.write_all(&request).await?;
            helper.input.write_all(b"\n").await?;
            helper.receive().await
        };
        let frame = tokio::time::timeout(budget(method, args), exchange)
            .await
            .map_err(|_| interrupted("timed out"))?
            .map_err(|error| {
                if method == "act" {
                    interrupted("was interrupted")
                } else {
                    failed(error)
                }
            })?;
        if let Some(error) = frame.get("error") {
            let error: ProtocolError = serde_json::from_value(error.clone())
                .map_err(|_| failed(io::Error::other(CHANGED)))?;
            if error.code != ErrorCode::InterruptedUnknown {
                *slot = dispatch.helper.take();
            }
            return Err(error);
        }
        let result = frame
            .get("result")
            .cloned()
            .ok_or_else(|| failed(io::Error::other(CHANGED)))?;
        *slot = dispatch.helper.take();
        Ok(result)
    }
}

fn budget(method: &str, args: &Value) -> Duration {
    Duration::from_millis(match method {
        "look" => 33_000,
        "diagnostics" => 10_000,
        "wait_for" => args["timeoutMs"].as_u64().unwrap_or(10_000).min(60_000) + 3_000,
        "act" => {
            let units = args["params"]["text"]
                .as_str()
                .map_or(0, |text| text.encode_utf16().count());
            // Keep the per-character allowance without monopolizing the helper.
            (25 * units as u64 + 4000).clamp(15_000, 60_000)
        }
        _ => 15_000,
    })
}

pub(crate) use linux::{error_value, visual_supported};

pub(crate) async fn diagnostics() -> Result<Value, ProtocolError> {
    HelperState::default().call("diagnostics", &json!({})).await
}

macro_rules! native {
    ($($method:ident),+ $(,)?) => {$(
        pub(crate) async fn $method(
            helper: &Arc<HelperState>,
            args: &Value,
        ) -> Result<Value, ProtocolError> {
            helper.call(stringify!($method), args).await
        }
    )+};
}
native!(list_roots, look, act, read_text, wait_for);

/// Like the Engine's harness-tools mode, this is an internal process entry.
pub fn run() -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut send = |frame: &Value| -> io::Result<()> {
        serde_json::to_writer(&mut output, frame)?;
        output.write_all(b"\n")?;
        output.flush()
    };
    let state = Arc::new(Mutex::new(state::HelperState::new()?));
    send(&json!({"version":VERSION,"ready":true}))?;
    loop {
        let mut bytes = Vec::new();
        let n =
            std::io::Read::take(&mut input, MAX_REQUEST as u64).read_until(b'\n', &mut bytes)?;
        if n == 0 {
            return Ok(());
        }
        if bytes.last() != Some(&b'\n') {
            return Err(io::Error::other(
                "Invalid Linux Computer Control helper request.",
            ));
        }
        let request: Value = serde_json::from_slice(&bytes)?;
        let method = request["method"].as_str().unwrap_or_default();
        let args = &request["args"];
        let result = runtime.block_on(async {
            match method {
                "diagnostics" => Ok(linux::diagnostics().await),
                "list_roots" => linux::list_roots(&state, args).await,
                "look" => linux::look(&state, args).await,
                "act" => linux::act(&state, args).await,
                "read_text" => linux::read_text(&state, args).await,
                "wait_for" => linux::wait_for(&state, args).await,
                _ => Err(ProtocolError::new(
                    "Unknown Linux Computer Control command.",
                    ErrorCode::UnsupportedCommand,
                )),
            }
        });
        match result {
            Ok(value) => send(&json!({"version":VERSION,"result":value}))?,
            Err(error) => send(&json!({"version":VERSION,"error":error}))?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn act_budget_scales_with_utf16_units_up_to_one_minute() {
        for (text, millis) in [
            ("".into(), 15_000),
            ("a".repeat(440), 15_000),
            ("a".repeat(441), 15_025),
            ("🙂".repeat(221), 15_050),
            ("a".repeat(2239), 59_975),
            ("a".repeat(2240), 60_000),
            ("a".repeat(2241), 60_000),
            ("a".repeat(MAX_REQUEST / 2), 60_000),
        ] {
            assert_eq!(
                budget("act", &json!({"params": {"text": text}})),
                Duration::from_millis(millis)
            );
        }
    }
}
