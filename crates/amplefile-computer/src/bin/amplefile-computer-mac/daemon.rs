use super::ax;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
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
    if !m.is_dir()
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o077 != 0
        || socket.file_name().is_none_or(|v| v != "s")
    {
        return Err(denied());
    }
    let expected = super::trust::requirement()?;
    if !super::trust::matches(host, &expected) {
        return Err(denied());
    }
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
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
                thread::sleep(Duration::from_millis(15));
                continue;
            }
            Err(e) => return Err(e),
        };
        if !trusted_peer(&stream, host) || !super::trust::matches(host, &expected) {
            continue;
        }
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;
        let mut raw = Vec::new();
        if BufReader::new(&stream)
            .take(131073)
            .read_until(b'\n', &mut raw)
            .is_err()
            || raw.len() > 131072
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
            if sessions.len() >= 128 && !sessions.contains_key(key) {
                return Err(io::Error::other(
                    "Too many active Computer Control sessions.",
                ));
            }
            sessions
                .entry(key.into())
                .or_default()
                .run(cmd, &req["args"], || {
                    // SAFETY: The validated positive PID and signal zero only check process liveness.
                    valid_lease(&marker) && unsafe { libc::kill(host, 0) } == 0
                })
        })();
        let body = match result {
            Ok(v) => json!({"id":id.to_string(),"ok":true,"result":v}),
            Err(e) => json!({"id":id.to_string(),"ok":false,"error":e.to_string()}),
        };
        let mut buf = serde_json::to_vec(&body)?;
        buf.push(b'\n');
        let _ = stream.write_all(&buf);
    }
    Ok(())
}
