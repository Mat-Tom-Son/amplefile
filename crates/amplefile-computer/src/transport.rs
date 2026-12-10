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
        Self::spawn(move || {
            // Execute the exact descriptor whose bytes were verified.
            let mut command = Command::new(format!("/proc/self/fd/{}", binary.as_raw_fd()));
            command.arg("--stdio");
            Self::spawn_piped(&mut command)
        })
    }

    fn spawn_piped(command: &mut Command) -> io::Result<Child> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    }

    fn spawn(make_child: impl FnOnce() -> io::Result<Child> + Send + 'static) -> io::Result<Self> {
        let (started, launch) = mpsc::sync_channel(0);
        let (tx, rx) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("amplefile-wayland".into())
            .spawn(move || {
                // Linux delivers the helper's parent-death signal when its spawning
                // thread exits. The pipe reader lives for the grant, including
                // after the Engine's Start Sharing request has returned.
                let mut child = match make_child() {
                    Ok(child) => child,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = started.send(Err(invalid("Missing Wayland helper pipes.")));
                    return;
                };
                if let Err(mpsc::SendError(Ok((mut child, _)))) = started.send(Ok((child, input))) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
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
            })?;
        let (child, input) = launch
            .recv()
            .map_err(|_| invalid("Wayland helper startup did not finish."))??;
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
        // SAFETY: The unreaped direct child still owns the PID being signalled.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;

    #[test]
    fn grant_survives_the_end_of_the_start_sharing_request() -> io::Result<()> {
        let request = thread::spawn(|| {
            Transport::spawn(|| {
                let mut command = Command::new("/bin/sh");
                command.args([
                    "-c",
                    r#"while IFS= read -r line; do
                        id=${line#*'"id":"'}
                        id=${id%%\"*}
                        printf '{"version":1,"id":"%s","result":{"state":"active"}}\n' "$id"
                    done"#,
                ]);
                // SAFETY: The pre-exec hook only calls prctl and reads errno on failure.
                unsafe {
                    command.pre_exec(|| {
                        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == -1 {
                            return Err(io::Error::last_os_error());
                        }
                        Ok(())
                    });
                }
                Transport::spawn_piped(&mut command)
            })
        });
        let transport = request.join().expect("sharing request returned")?;
        assert_eq!(
            transport.call("status", json!({}))?,
            json!({"state":"active"})
        );
        transport.stop()?;
        assert!(!transport.alive());
        Ok(())
    }
}
