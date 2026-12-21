use super::ax;
use core_foundation::runloop::{kCFRunLoopDefaultMode, CFRunLoop, CFRunLoopRunResult};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{self, BufRead, BufReader, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{MetadataExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    thread,
    time::Duration,
};
use uuid::Uuid;

extern "C" {
    fn af_initialize_appkit() -> bool;
}

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "The active Computer Control session is unavailable.",
    )
}
fn lease(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("turn-{:x}", Sha256::digest(id.as_bytes())))
}
fn valid_lease(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| {
        // SAFETY: geteuid takes no pointers and only reads process credentials.
        m.is_file() && m.mode() & 0o077 == 0 && m.uid() == unsafe { libc::geteuid() }
    })
}
fn pending(s: &UnixStream, deadline: Option<u64>) -> bool {
    if let Some(end) = deadline {
        if !amplefile_computer::mac_clock_ms().is_ok_and(|now| now < end) {
            return false;
        }
    }
    let mut byte = 0u8;
    // SAFETY: The stream is live. Peek never consumes input and the buffer
    // holds one byte. EOF means the caller no longer expects an action.
    let result = unsafe {
        libc::recv(
            s.as_raw_fd(),
            (&mut byte as *mut u8).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    result < 0 && io::Error::last_os_error().kind() == io::ErrorKind::WouldBlock
}
fn trusted_peer(s: &UnixStream, host: i32) -> bool {
    let mut uid = 0;
    let mut gid = 0;
    let mut pid = 0i32;
    let mut size = std::mem::size_of::<i32>() as libc::socklen_t;
    // SAFETY: The socket is open and every output pointer refers to initialized writable storage.
    unsafe {
        libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) == 0
            && uid == libc::geteuid()
            && libc::getsockopt(
                s.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&mut pid as *mut i32).cast(),
                &mut size,
            ) == 0
            && pid == host
    }
}
// NSWorkspace delivers application arrivals and departures on the main
// run loop. Sleeping here leaves runningApplications at its initial snapshot.
fn wait_for_client() {
    let interval = Duration::from_millis(15);
    let result = objc2::rc::autoreleasepool(|_| {
        // SAFETY: Core Foundation owns the constant mode string for process life.
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, interval, false)
    });
    if matches!(
        result,
        CFRunLoopRunResult::Finished | CFRunLoopRunResult::Stopped
    ) {
        // A run loop without input sources can return immediately.
        thread::sleep(interval);
    }
}
fn configure_client(stream: &UnixStream) -> io::Result<()> {
    // Darwin inherits O_NONBLOCK from the listening socket. Read/write
    // deadlines alone cannot keep a large outline from ending at EAGAIN.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))
}
pub fn serve() -> io::Result<()> {
    let a: Vec<_> = std::env::args_os().skip(1).collect();
    if a.len() != 5 || a[0] != "serve" || a[1] != "--socket" || a[3] != "--host" {
        return Err(denied());
    }
    let host = a[4]
        .to_str()
        .and_then(|v| v.parse::<i32>().ok())
        .filter(|p| *p > 1)
        .ok_or_else(denied)?;
    let socket = PathBuf::from(&a[2]);
    let dir = socket.parent().ok_or_else(denied)?;
    let m = fs::symlink_metadata(dir)?;
    // SAFETY: geteuid takes no pointers and only reads process credentials.
    let owner = unsafe { libc::geteuid() };
    if !m.is_dir()
        || m.uid() != owner
        || m.mode() & 0o077 != 0
        || socket.file_name().is_none_or(|v| v != "s")
    {
        return Err(denied());
    }
    let expected = super::trust::requirement()?;
    if !super::trust::matches(host, &expected) {
        return Err(denied());
    }
    // SAFETY: serve runs on the process main thread. Initialize once, after
    // validating the signed host and before publishing the helper socket.
    if !unsafe { af_initialize_appkit() } {
        return Err(io::Error::other("Cannot start the AppKit session."));
    }
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    ax::configure_timeouts();
    let mut sessions: HashMap<String, ax::Session> = HashMap::new();
    let mut seen = VecDeque::new();
    // All AX handles and their stable ancestry evidence live on this thread.
    loop {
        // SAFETY: The validated positive PID and signal zero only check process liveness.
        if unsafe { libc::kill(host, 0) } != 0 || !dir.is_dir() {
            break;
        }
        let (mut stream, _) = match listener.accept() {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                wait_for_client();
                continue;
            }
            Err(e) => return Err(e),
        };
        if !trusted_peer(&stream, host) || !super::trust::matches(host, &expected) {
            continue;
        }
        configure_client(&stream)?;
        let mut raw = Vec::new();
        if BufReader::new(&stream).read_until(b'\n', &mut raw).is_err()
            || raw.last() != Some(&b'\n')
        {
            continue;
        }
        let Ok(req) = serde_json::from_slice::<Value>(&raw) else {
            continue;
        };
        let Some(id) = req["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) else {
            continue;
        };
        sessions.retain(|id, _| valid_lease(&lease(dir, id)));
        let mut accessibility = None;
        let result = (|| -> io::Result<Value> {
            if seen.contains(&id) {
                return Err(io::Error::other("Duplicate native request."));
            }
            if seen.len() == 4096 {
                seen.pop_front();
            }
            seen.push_back(id);
            let cmd = req["cmd"].as_str().ok_or_else(denied)?;
            if cmd == "diagnostics" || cmd == "requestPermissions" {
                return Ok(ax::diagnostics(cmd == "requestPermissions"));
            }
            let key = req["session"]
                .as_str()
                .filter(|v| Uuid::parse_str(v).is_ok())
                .ok_or_else(denied)?;
            let marker = lease(dir, key);
            if !valid_lease(&marker) {
                return Err(denied());
            }
            let deadline = if cmd == "act" {
                Some(req["args"]["deadlineMs"].as_u64().ok_or_else(denied)?)
            } else {
                None
            };
            if !pending(&stream, deadline) {
                return Err(denied());
            }
            let ready = ax::accessible();
            accessibility = Some(ready);
            if !ready {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    amplefile_computer::mac_setup_guidance(),
                ));
            }
            if sessions.len() >= 128 && !sessions.contains_key(key) {
                return Err(io::Error::other(
                    "Too many active Computer Control sessions.",
                ));
            }
            objc2::rc::autoreleasepool(|_| {
                sessions
                    .entry(key.into())
                    .or_default()
                    .run(cmd, &req["args"], || {
                        // SAFETY: The validated positive PID and signal zero only check process liveness.
                        pending(&stream, deadline)
                            && valid_lease(&marker)
                            && unsafe { libc::kill(host, 0) } == 0
                    })
            })
        })();
        let mut body = match result {
            Ok(v) => json!({"id":id.to_string(),"ok":true,"result":v}),
            Err(e) => json!({"id":id.to_string(),"ok":false,"error":e.to_string(),
                "uncertain":e.kind()==io::ErrorKind::ConnectionAborted}),
        };
        if let Some(ready) = accessibility {
            body["accessibility"] = json!(ready);
            body["screenRecording"] = json!(super::visual::allowed());
        }
        let mut buf = serde_json::to_vec(&body)?;
        buf.push(b'\n');
        let _ = stream.write_all(&buf);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn timed_out_or_disconnected_callers_cannot_send_late_input() {
        let (caller, server) = UnixStream::pair().unwrap();
        assert!(pending(
            &server,
            Some(amplefile_computer::mac_clock_ms().unwrap() + 1000)
        ));
        assert!(!pending(&server, Some(0)));
        drop(caller);
        assert!(!pending(&server, None));
    }

    #[test]
    fn a_slow_reader_receives_a_full_outline_from_the_nonblocking_listener() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("s");
        let listener = UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut reader = UnixStream::connect(&path).unwrap();
        let (mut writer, _) = listener.accept().unwrap();
        configure_client(&writer).unwrap();
        let response = json!({"outline": "A".repeat(160_000)}).to_string() + "\n";
        let read = thread::spawn(move || {
            thread::sleep(Duration::from_millis(35));
            let mut data = String::new();
            reader.read_to_string(&mut data).unwrap();
            data
        });
        writer.write_all(response.as_bytes()).unwrap();
        drop(writer);
        assert_eq!(read.join().unwrap(), response);
    }
}
