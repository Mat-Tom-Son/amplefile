//! A person-granted portal session lives in its own native process so a hung
//! compositor, abandoned chooser, or closed host can release the OS grant.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{mpsc, Mutex},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
pub(crate) struct Transport {
    child: Mutex<Child>,
    wire: Mutex<(ChildStdin, mpsc::Receiver<io::Result<Value>>)>,
}
#[derive(Debug)]
pub(crate) struct HelperRefusal(String);

impl std::fmt::Display for HelperRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for HelperRefusal {}
const MAX_LINE: usize = 40 * 1024 * 1024;
fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
fn regular(path: &Path, max: u64) -> io::Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let m = f.metadata()?;
    if !m.is_file() || m.len() > max {
        return Err(invalid("Invalid Wayland helper or manifest."));
    }
    Ok(f)
}
impl Transport {
    pub fn launch() -> io::Result<Self> {
        let executable = std::env::current_exe()?;
        let folder = executable
            .parent()
            .ok_or_else(|| invalid("Missing installed helper directory."))?;
        let manifest: Value =
            serde_json::from_reader(regular(&folder.join("wayland-helper.json"), 64 * 1024)?)?;
        let mut binary = regular(&folder.join("amplefile-wayland"), 128 * 1024 * 1024)?;
        let mut hash = Sha256::new();
        io::copy(&mut binary, &mut hash)?;
        if manifest["schema"] != "amplefile.wayland-helper-source.v1"
            || manifest["protocolVersion"] != 1
            || manifest["target"] != "x86_64-unknown-linux-gnu"
            || manifest["binarySha256"] != format!("{:x}", hash.finalize())
            || binary.metadata()?.mode() & 0o111 == 0
        {
            return Err(invalid(
                "The bundled Wayland helper changed. Reinstall AmpleFile.",
            ));
        }
        // Execute the exact descriptor whose bytes were verified.
        let mut child = Command::new(format!("/proc/self/fd/{}", binary.as_raw_fd()))
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| invalid("Missing Wayland helper input."))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| invalid("Missing Wayland helper output."))?;
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut reader = BufReader::new(output);
            loop {
                let mut buf = Vec::new();
                let r = reader
                    .by_ref()
                    .take((MAX_LINE + 1) as u64)
                    .read_until(b'\n', &mut buf)
                    .and_then(|n| {
                        if n == 0 || n > MAX_LINE || buf.last() != Some(&b'\n') {
                            return Err(invalid("Invalid Wayland helper reply."));
                        }
                        serde_json::from_slice(&buf).map_err(io::Error::other)
                    });
                let failed = r.is_err();
                if tx.send(r).is_err() || failed {
                    break;
                }
            }
        });
        Ok(Self {
            child: Mutex::new(child),
            wire: Mutex::new((input, rx)),
        })
    }
    pub fn alive(&self) -> bool {
        self.child
            .lock()
            .is_ok_and(|mut c| c.try_wait().is_ok_and(|s| s.is_none()))
    }
    pub fn call(&self, method: &str, mut args: Value) -> io::Result<Value> {
        let id = Uuid::new_v4().to_string();
        args["method"] = method.into();
        let mut bytes = serde_json::to_vec(&json!({"id":id,"command":args}))?;
        bytes.push(b'\n');
        if bytes.len() > 65536 {
            return Err(invalid("Desktop input exceeds the operation limit."));
        }
        let timeout = match method {
            "start" => 188,
            "act" => 35,
            "observe" => 15,
            _ => 5,
        };
        let mut wire = self
            .wire
            .lock()
            .map_err(|_| invalid("Sharing session closed."))?;
        wire.0.write_all(&bytes)?;
        wire.0.flush()?;
        let value = wire
            .1
            .recv_timeout(Duration::from_secs(timeout))
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "The desktop helper stopped responding.",
                )
            })??;
        if value["version"] != 1 || value["id"] != id {
            return Err(invalid("Unexpected Wayland helper response."));
        }
        if let Some(reason) = value["error"].as_str() {
            return Err(io::Error::other(HelperRefusal(reason.to_owned())));
        }
        value
            .get("result")
            .cloned()
            .ok_or_else(|| invalid("Missing Wayland helper response."))
    }
    pub fn stop(&self) -> io::Result<()> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| invalid("Sharing helper is unavailable."))?;
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        // The direct, unreaped child owns this PID. SIGTERM also cancels an OS
        // chooser while another thread is blocked reading its response.
        unsafe {
            libc::kill(child.id() as i32, libc::SIGTERM);
        }
        let end = Instant::now() + Duration::from_secs(4);
        while Instant::now() < end {
            if child.try_wait()?.is_some() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(20));
        }
        child.kill()?;
        child.wait()?;
        Ok(())
    }
}
impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
