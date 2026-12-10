//! Launch the exact separately signed helper so macOS attributes TCC grants
//! to AmpleFile Computer. A verified socket peer handles one request per call.
use amplefile_sync::RecoverPoison;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
            net::UnixStream,
        },
    },
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use uuid::Uuid;
fn err(msg: impl ToString) -> io::Error {
    io::Error::other(msg.to_string())
}
fn regular(path: &Path, max: u64) -> io::Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !f.metadata()?.is_file() || f.metadata()?.len() > max {
        return Err(err("Invalid AmpleFile Computer bundle."));
    }
    Ok(f)
}
fn digest(path: &Path) -> io::Result<String> {
    let mut f = regular(path, 128 * 1024 * 1024)?;
    let mut sha = Sha256::new();
    io::copy(&mut f, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}
fn marker(folder: &Path, session: &str) -> PathBuf {
    folder.join(format!("turn-{:x}", Sha256::digest(session.as_bytes())))
}
fn directory(path: &Path) -> io::Result<()> {
    if let Err(e) = fs::DirBuilder::new().mode(0o700).create(path) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e);
        }
    }
    let m = fs::symlink_metadata(path)?;
    // SAFETY: geteuid takes no pointers and only reads process credentials.
    if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o022 != 0 {
        return Err(err("The helper profile directory is not private."));
    }
    Ok(())
}
fn verify(app: &Path, hash: &str) -> io::Result<()> {
    if fs::symlink_metadata(app)?.is_symlink() || app.canonicalize()? != app {
        return Err(err("The helper bundle is not at its expected path."));
    }
    let spec: Value = serde_json::from_reader(regular(
        &app.join("Contents/Resources/source.json"),
        1024 * 1024,
    )?)?;
    if spec["implementation"] != "rust"
        || spec["protocolVersion"] != 7
        || spec["schema"] != "amplefile.computer-helper-source.v2"
        || spec["target"] != "arm64-apple-macosx14.0"
        || digest(&app.join("Contents/MacOS/bridge"))? != hash
    {
        return Err(err(
            "The Mac Computer Control helper does not match this installation.",
        ));
    }
    if !Command::new("/usr/bin/codesign")
        .args([
            "--verify",
            "--strict",
            "-R=identifier \"com.amplefile.desktop.computer\"",
        ])
        .arg(app)
        .output()?
        .status
        .success()
    {
        return Err(err("AmpleFile Computer's signature could not be verified."));
    }
    Ok(())
}
fn install(profile: &Path) -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let contents = exe
        .ancestors()
        .find(|p| {
            p.file_name().is_some_and(|n| n == "Contents")
                && p.parent()
                    .is_some_and(|p| p.extension().is_some_and(|x| x == "app"))
        })
        .ok_or_else(|| err("Open the installed AmpleFile app to use Computer Control."))?;
    let folder = contents.join("Resources/computer-helper");
    let source = folder.join("AmpleFile Computer.app");
    let m: Value = serde_json::from_reader(regular(&folder.join("manifest.json"), 16384)?)?;
    let hash = m["binarySha256"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| err("Missing Computer Control bundle digest."))?;
    verify(&source, hash)?;
    let root = profile.canonicalize()?;
    let native = root.join("native-helpers");
    directory(&native)?;
    let computer = native.join("computer");
    directory(&computer)?;
    let dest = computer.join(hash);
    let app = dest.join("AmpleFile Computer.app");
    if dest.exists() {
        verify(&app, hash)?;
        return Ok(app);
    }
    let stage = TempDir::new_in(&computer)?;
    let staged = stage.path().join("AmpleFile Computer.app");
    if !Command::new("/usr/bin/ditto")
        .arg(&source)
        .arg(&staged)
        .status()?
        .success()
    {
        return Err(err("Could not install the signed Computer Control helper."));
    }
    verify(&staged, hash)?;
    if let Err(e) = fs::rename(stage.path(), &dest) {
        if !dest.exists() {
            return Err(e);
        }
    }
    verify(&app, hash)?;
    Ok(app)
}
struct Daemon {
    dir: TempDir,
    exe: PathBuf,
    pid: i32,
}
#[derive(Default)]
struct Live {
    daemon: Option<Arc<Daemon>>,
    turns: HashMap<String, String>,
}
#[derive(Default)]
pub(crate) struct Bridge {
    profile: Option<PathBuf>,
    live: Mutex<Live>,
}
impl Bridge {
    pub fn new(profile: Option<PathBuf>) -> Self {
        Self {
            profile,
            ..Default::default()
        }
    }
    pub fn begin(&self, key: &str) {
        self.live
            .lock()
            .recover_poison()
            .turns
            .entry(key.into())
            .or_insert_with(|| Uuid::new_v4().to_string());
    }
    pub fn release(&self, key: &str) {
        let mut l = self.live.lock().recover_poison();
        if let Some(id) = l.turns.remove(key) {
            if let Some(d) = &l.daemon {
                let _ = fs::remove_file(marker(d.dir.path(), &id));
            }
        }
    }
    fn daemon(&self, l: &mut Live) -> io::Result<Arc<Daemon>> {
        if let Some(d) = &l.daemon {
            return Ok(d.clone());
        }
        let profile = self
            .profile
            .as_deref()
            .ok_or_else(|| err("Start Computer Control from an interactive AmpleFile profile."))?;
        let app = install(profile)?;
        let exe = app.join("Contents/MacOS/bridge");
        let dir = tempfile::Builder::new()
            .prefix("af-c-")
            .tempdir_in("/tmp")?;
        let socket = dir.path().join("s");
        let status = Command::new("/usr/bin/open")
            .args(["-n", "-g"])
            .arg(&app)
            .args(["--args", "serve", "--socket"])
            .arg(&socket)
            .arg("--host")
            .arg(std::process::id().to_string())
            .status()?;
        if !status.success() {
            return Err(err("macOS could not open AmpleFile Computer."));
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match UnixStream::connect(&socket) {
                Ok(s) => {
                    let pid = peer(&s)?;
                    if pid_path(pid)?.canonicalize()? != exe {
                        return Err(err("Unexpected desktop helper process."));
                    }
                    let d = Arc::new(Daemon { dir, exe, pid });
                    l.daemon = Some(d.clone());
                    return Ok(d);
                }
                Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(e),
            }
        }
    }
    fn call(&self, turn: Option<&str>, cmd: &str, args: &Value) -> io::Result<Value> {
        let (d, id) = {
            let mut l = self.live.lock().recover_poison();
            let id = turn
                .map(|t| {
                    l.turns
                        .get(t)
                        .cloned()
                        .ok_or_else(|| err("This turn has ended."))
                })
                .transpose()?;
            let d = self.daemon(&mut l)?;
            if let Some(id) = &id {
                let marker = marker(d.dir.path(), id);
                if let Err(e) = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(marker)
                {
                    if e.kind() != io::ErrorKind::AlreadyExists {
                        return Err(e);
                    }
                }
            }
            (d, id)
        };
        let mut stream = UnixStream::connect(d.dir.path().join("s"))?;
        if peer(&stream)? != d.pid || pid_path(d.pid)?.canonicalize()? != d.exe {
            return Err(err("The helper process changed."));
        }
        stream.set_read_timeout(Some(Duration::from_secs(35)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;
        let rid = Uuid::new_v4().to_string();
        let mut bytes = serde_json::to_vec(&json!({"id":rid,"cmd":cmd,"session":id,"args":args}))?;
        bytes.push(b'\n');
        stream.write_all(&bytes)?;
        let mut line = Vec::new();
        BufReader::new(stream)
            .take(16 * 1024 * 1024 + 1)
            .read_until(b'\n', &mut line)?;
        if line.len() > 16 * 1024 * 1024 || line.last() != Some(&b'\n') {
            return Err(err("The Mac helper's response was interrupted."));
        }
        let v: Value = serde_json::from_slice(&line)?;
        if v["id"] != rid {
            return Err(err(
                "The Mac helper response has the wrong request identity.",
            ));
        }
        if v["ok"] != true {
            return Err(err(v["error"]
                .as_str()
                .unwrap_or("The Mac helper refused the operation.")));
        }
        Ok(v["result"].clone())
    }
    pub fn setup(&self, action: &str) -> io::Result<Value> {
        let d = self.call(
            None,
            if action == "request" {
                "requestPermissions"
            } else {
                "diagnostics"
            },
            &json!({}),
        )?;
        if d["protocolVersion"] != 7 {
            return Err(err("Unexpected Mac helper protocol."));
        }
        let ready = d["accessibility"] == true;
        Ok(json!({
            "state": if ready{"ready"}else{"setup_required"},
            "detail": if ready{"Mac accessibility is ready."}else{"Allow AmpleFile Computer in Privacy & Security → Accessibility."},
            "checkedAt": chrono::Utc::now().to_rfc3339(),
            "facts": {
                "supportedOS": true,
                "platform": "macos",
                "accessibility": ready,
                "screenRecording": d["screenRecording"],
                "visualCapture": false
            }
        }))
    }
}
fn peer(s: &UnixStream) -> io::Result<i32> {
    let mut pid = 0i32;
    let mut sz = std::mem::size_of::<i32>() as libc::socklen_t;
    // SAFETY: The live socket and the writable PID and length buffers remain valid for the call.
    let rc = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut pid as *mut i32).cast(),
            &mut sz,
        )
    };
    if rc != 0 || pid <= 1 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}
fn pid_path(pid: i32) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut b = [0u8; 4096];
    // SAFETY: b is initialized writable storage of the size passed to proc_pidpath.
    let n = unsafe { libc::proc_pidpath(pid, b.as_mut_ptr().cast(), b.len() as u32) };
    if n <= 0 {
        return Err(io::Error::last_os_error());
    }
    let end = b.iter().position(|b| *b == 0).unwrap_or(n as usize);
    Ok(Path::new(std::ffi::OsStr::from_bytes(&b[..end])).to_owned())
}
pub(crate) struct HelperState {
    pub bridge: Arc<Bridge>,
    pub session: String,
}
async fn rpc(s: &Arc<Mutex<HelperState>>, name: &'static str, p: &Value) -> io::Result<Value> {
    let (b, id) = {
        let m = s.lock().recover_poison();
        (m.bridge.clone(), m.session.clone())
    };
    let p = p.clone();
    tokio::task::spawn_blocking(move || b.call(Some(&id), name, &p))
        .await
        .map_err(io::Error::other)?
}
pub(crate) async fn list_roots(s: &Arc<Mutex<HelperState>>, p: &Value) -> io::Result<Value> {
    rpc(s, "listRoots", p).await
}
pub(crate) async fn look(s: &Arc<Mutex<HelperState>>, p: &Value) -> io::Result<Value> {
    rpc(s, "look", p).await
}
pub(crate) async fn act(s: &Arc<Mutex<HelperState>>, p: &Value) -> io::Result<Value> {
    rpc(s, "act", p).await
}
pub(crate) async fn read_text(s: &Arc<Mutex<HelperState>>, p: &Value) -> io::Result<Value> {
    rpc(s, "readText", p).await
}
pub(crate) async fn wait_for(s: &Arc<Mutex<HelperState>>, p: &Value) -> io::Result<Value> {
    let deadline = Instant::now()
        + Duration::from_millis(p["timeoutMs"].as_u64().unwrap_or(10000).clamp(100, 60000));
    loop {
        let result = rpc(s, "testCondition", p).await?;
        if result["found"] == true || Instant::now() >= deadline {
            return Ok(result);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}
pub(crate) fn visual_supported() -> bool {
    false
}

pub(crate) fn error_value(e: &io::Error) -> Value {
    json!({"message":e.to_string()})
}
