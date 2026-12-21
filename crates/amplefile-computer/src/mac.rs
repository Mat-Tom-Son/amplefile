//! Launch the exact separately signed helper so macOS attributes TCC grants
//! to AmpleFile Computer. A verified socket peer handles one request per call.
use amplefile_sync::RecoverPoison;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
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
    // Neither the bundle nor the manifest under inspection can choose the
    // signing requirement. Production also checks the Developer ID team.
    use crate::identity::{APP_ID, MAC_PRODUCTION, MAC_TEAM_ID};
    let mut requirement = format!("-R=identifier \"{APP_ID}.computer\"");
    if MAC_PRODUCTION {
        requirement.push_str(&format!(
            " and anchor apple generic and certificate leaf[subject.OU] = \"{MAC_TEAM_ID}\" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
        ));
    }
    if !Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict"])
        .arg(requirement)
        .arg(app)
        .output()?
        .status
        .success()
    {
        return Err(err("AmpleFile Computer's signature could not be verified."));
    }
    Ok(())
}
// The helper rejects group/world access before binding its socket. tempfile
// otherwise inherits the process umask, commonly producing a 0755 directory.
fn private_dir(parent: &Path) -> io::Result<TempDir> {
    tempfile::Builder::new()
        .prefix("af-c-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
}
/// Run the normal materialization and reuse paths without launching a helper
/// or opening a real profile. The verifier never requests OS permissions.
pub fn verify_mac_installation() -> io::Result<()> {
    if std::env::var_os("AMPLEFILE_MAC_COMPUTER_HELPER").is_some() {
        return Err(err("The installer probe requires the bundled helper."));
    }
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().canonicalize()?;
    let first = install(&root)?;
    if !first.starts_with(&root) || install(&root)? != first {
        return Err(err("Could not reuse the verified standalone Computer app."));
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
    let source = if crate::identity::MAC_PACKAGED {
        contents.join("Helpers/AmpleFile Computer.app")
    } else {
        folder.join("AmpleFile Computer.app")
    };
    let m: Value = serde_json::from_reader(regular(&folder.join("manifest.json"), 16384)?)?;
    let hash = m["binarySha256"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| err("Missing Computer Control bundle digest."))?;
    verify(&source, hash)?;
    // A disposable profile may reuse the installed helper executable. macOS
    // can show a new direct-capture alert for each distinct filesystem path.
    // The executable, signature and Engine pin must still match this build.
    // No profile state, sockets, processes or turn leases are shared.
    if let Some(path) = std::env::var_os("AMPLEFILE_MAC_COMPUTER_HELPER") {
        let app = PathBuf::from(path);
        verify(&app, hash)?;
        return Ok(app);
    }
    let root = profile.canonicalize()?;
    let native = root.join("native-helpers");
    directory(&native)?;
    let computer = native.join("computer");
    directory(&computer)?;
    let dest = computer.join(hash);
    let name = format!("{}.app", crate::mac_helper_name());
    let app = dest.join(&name);
    if dest.exists() {
        verify(&app, hash)?;
        return Ok(app);
    }
    let stage = private_dir(&computer)?;
    let staged = stage.path().join(name);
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
    last_check: Arc<Mutex<Value>>,
    live: Mutex<Live>,
}
impl Bridge {
    pub fn new(profile: PathBuf, last_check: Arc<Mutex<Value>>) -> Self {
        Self {
            profile: Some(profile),
            last_check,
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
        // Restart a lost helper only on a new call. Never replay an action
        // whose response may have been lost after the effect.
        if let Some(d) = &l.daemon {
            if pid_path(d.pid)
                .and_then(|p| p.canonicalize())
                .is_ok_and(|p| p == d.exe)
                && d.dir.path().join("s").exists()
            {
                return Ok(d.clone());
            }
            l.daemon = None;
        }
        let profile = self
            .profile
            .as_deref()
            .ok_or_else(|| err("Start Computer Control from an interactive AmpleFile profile."))?;
        let app = install(profile)?;
        let exe = app.join("Contents/MacOS/bridge");
        let dir = private_dir(Path::new("/tmp"))?;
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
                Err(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!(
                            "{} did not start. Check Accessibility again.",
                            crate::mac_helper_name()
                        ),
                    ))
                }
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
        let read_timeout = if cmd == "act" {
            Duration::from_millis(args["timeoutMs"].as_u64().unwrap_or(35_000).min(90_000))
        } else {
            Duration::from_secs(35)
        };
        stream.set_read_timeout(Some(read_timeout))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;
        let rid = Uuid::new_v4().to_string();
        let mut bytes = serde_json::to_vec(&json!({"id":rid,"cmd":cmd,"session":id,"args":args}))?;
        bytes.push(b'\n');
        // After dispatch, a missing or malformed response does not mean
        // the application refused the action. Keep that distinction in the
        // transaction result and never send the input again.
        stream.write_all(&bytes)?;
        let v = read_response(stream, &rid).map_err(|e| {
            if cmd == "act" {
                io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    format!("The action may have been delivered. {e}"),
                )
            } else {
                e
            }
        })?;
        // Use only explicit permission evidence from the verified helper.
        // Invalid refs, Take Over and timeouts say nothing about macOS access.
        if let Some(ready) = v["accessibility"].as_bool() {
            *self.last_check.lock().recover_poison() =
                access_status(ready, v["screenRecording"].clone());
        }
        if v["ok"] != true {
            if v["uncertain"] == true {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    v["error"]
                        .as_str()
                        .unwrap_or("Partial input. Observe again.")
                        .to_owned(),
                ));
            }
            return Err(err(v["error"]
                .as_str()
                .unwrap_or("The Mac helper refused the operation.")));
        }
        Ok(v["result"].clone())
    }
    // AXIsProcessTrusted can continue reporting the old denial after the
    // person enables Accessibility. A deliberate recheck can start a fresh
    // process, but must never discard an active turn's observation handles.
    fn retire_denied_helper(&self) {
        let mut live = self.live.lock().recover_poison();
        if live.turns.is_empty()
            && self.last_check.lock().recover_poison()["state"] == "setup_required"
        {
            live.daemon = None;
        }
    }
    pub fn setup(&self, action: &str) -> io::Result<Value> {
        if action == "check" {
            self.retire_denied_helper();
        }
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
        Ok(access_status(
            d["accessibility"] == true,
            d["screenRecording"].clone(),
        ))
    }
}
fn read_response(stream: UnixStream, rid: &str) -> io::Result<Value> {
    let mut line = Vec::new();
    BufReader::new(stream).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(err("The Mac helper's response was interrupted."));
    }
    let v: Value = serde_json::from_slice(&line)?;
    if v["id"] != rid {
        return Err(err(
            "The Mac helper response has the wrong request identity.",
        ));
    }
    if !v["ok"].is_boolean() || (v["ok"] == true && !v["result"].is_object()) {
        return Err(err("The Mac helper's response was incomplete."));
    }
    Ok(v)
}
fn access_status(ready: bool, screen_recording: Value) -> Value {
    let screen = screen_recording == true;
    let detail = match (ready,screen) {
        (true,true) => "Accessibility and Screen Recording are ready.".to_owned(),
        (true,false) => format!("Accessibility is ready. For screenshots, allow Screen Recording for {} in Privacy & Security, then check again.",crate::mac_helper_name()),
        (false,true) => crate::mac_setup_guidance(),
        (false,false) => format!("Allow {} in Privacy & Security under Accessibility and Screen Recording, then check again.",crate::mac_helper_name()),
    };
    json!({
        "state": if ready && screen {"ready"}else{"setup_required"},
        "detail": detail,
        "checkedAt": chrono::Utc::now().to_rfc3339(),
        "facts": {
            "supportedOS": true,
            "platform": "macos",
            "accessibility": ready,
            "screenRecording": screen_recording,
            "visualCapture": screen && ready
        }
    })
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
    let mut p = p.clone();
    if name == "act" {
        // Include queueing behind another window or a slow capture. The
        // caller can drop a blocking task without stopping its thread.
        let budget = p["timeoutMs"].as_u64().unwrap_or(15_000).min(90_000);
        p["deadlineMs"] = json!(crate::mac_clock_ms()?.saturating_add(budget.saturating_sub(200)));
    }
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
    true
}

pub(crate) fn error_value(e: &io::Error) -> Value {
    if e.kind() == io::ErrorKind::ConnectionAborted {
        json!({"code":"interrupted_unknown","message":e.to_string()})
    } else {
        json!({"message":e.to_string()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_complete_frames_beyond_the_old_response_limit() {
        let (mut peer, client) = UnixStream::pair().unwrap();
        let length = 16 * 1024 * 1024 + 1;
        let writer = thread::spawn(move || {
            let response = json!({"id":"r","ok":true,"result":{"text":"x".repeat(length)}});
            writeln!(peer, "{response}").unwrap();
        });
        let response = read_response(client, "r").unwrap();
        assert_eq!(response["result"]["text"].as_str().unwrap().len(), length);
        writer.join().unwrap();
    }

    #[test]
    fn helper_socket_directory_is_private_at_creation() {
        let dir = private_dir(Path::new("/tmp")).unwrap();
        let meta = fs::symlink_metadata(dir.path()).unwrap();
        assert!(meta.is_dir());
        assert_eq!(meta.mode() & 0o777, 0o700);
        std::os::unix::net::UnixListener::bind(dir.path().join("s")).unwrap();
    }

    #[test]
    fn permission_recheck_retires_only_an_idle_denied_helper() {
        let bridge = Bridge::default();
        bridge.live.lock().unwrap().daemon = Some(Arc::new(Daemon {
            dir: private_dir(Path::new("/tmp")).unwrap(),
            exe: std::env::current_exe().unwrap(),
            pid: std::process::id() as i32,
        }));
        *bridge.last_check.lock().unwrap() = access_status(true, json!(true));
        bridge.retire_denied_helper();
        assert!(bridge.live.lock().unwrap().daemon.is_some());
        bridge.begin("worker");
        *bridge.last_check.lock().unwrap() = access_status(false, Value::Null);
        bridge.retire_denied_helper();
        assert!(bridge.live.lock().unwrap().daemon.is_some());
        bridge.release("worker");
        bridge.retire_denied_helper();
        assert!(bridge.live.lock().unwrap().daemon.is_none());
    }

    // Drive the real session, targeting and transport code with a local
    // protocol peer. No native permissions or on-screen input in unit tests.
    fn test_session() -> (
        crate::ComputerControl,
        Arc<Daemon>,
        std::os::unix::net::UnixListener,
    ) {
        use std::os::unix::net::UnixListener;
        let dir = private_dir(Path::new("/tmp")).unwrap();
        let listener = UnixListener::bind(dir.path().join("s")).unwrap();
        let control = crate::ComputerControl::for_profile(dir.path());
        let daemon = Arc::new(Daemon {
            dir,
            exe: std::env::current_exe().unwrap().canonicalize().unwrap(),
            pid: std::process::id() as i32,
        });
        control.service.mac.live.lock().unwrap().daemon = Some(daemon.clone());
        (control, daemon, listener)
    }

    #[test]
    fn open_panel_offers_a_fresh_observation_without_replaying_the_shortcut() {
        check_panel_transition("Open", "openPanel");
    }

    #[test]
    fn save_panel_offers_a_fresh_observation_without_replaying_the_shortcut() {
        check_panel_transition("Save", "savePanel");
    }

    fn check_panel_transition(title: &'static str, flag: &'static str) {
        let (control, _daemon, listener) = test_session();
        let peer = thread::spawn(move || {
            let responses = [
                (
                    "listRoots",
                    json!({"roots":[{"pid":123,"rootRef":"panel","title":title,"kind":"dialog"}]}),
                ),
                (
                    "look",
                    json!({"lookId":"panel-look",(flag):true,"outline":{"role":"Window","ref":"panel"}}),
                ),
                ("act", json!({"outcome":"unknown"})),
                ("look", Value::Null),
                (
                    "listRoots",
                    json!({"closedRoot":false,"roots":[
                        {"pid":123,"rootRef":"other","kind":"dialog","isFocused":false},
                        {"pid":123,"rootRef":"sheet","title":"Go to Folder","kind":"dialog","isFocused":true,"panelTransition":true}
                    ]}),
                ),
                (
                    "look",
                    json!({"lookId":"sheet-look","outline":{"role":"Sheet","ref":"sheet"}}),
                ),
            ];
            for (cmd, result) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let req: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(req["cmd"], cmd);
                if result["lookId"] == "sheet-look" {
                    assert_eq!(req["args"]["rootRef"], "sheet");
                }
                let response = json!({"id":req["id"],"ok":!result.is_null(), "result":result,
                    "error":"Active sheet changed.","accessibility":true});
                writeln!(stream, "{response}").unwrap();
            }
        });
        control.begin("worker").unwrap();
        let call = |tool, args| control.call("worker", tool, args).unwrap();
        call("find_roots", json!({"pid":123}));
        let first = call("observe_ui", json!({"root":"@r1"}));
        let text = first["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Command-Shift-G"));
        assert!(text.contains(&format!("Mac {title} panel")));
        assert_eq!(text.contains("Save As"), title == "Save");
        let state = &first["structuredContent"]["stateId"];
        let act =
            json!({"stateId":state,"actions":[{"action":"keypress","keys":["cmd","shift","g"]}]});
        let reply = call("act_ui", act.clone());
        assert_eq!(reply["structuredContent"]["nextRoot"], "@r2");
        assert_eq!(reply["structuredContent"]["outcome"], "uncertain");
        assert!(reply["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains(r#"observe_ui({ "root": "@r2" })"#));
        assert!(control.call("worker", "act_ui", act).is_err());
        let new = call("observe_ui", json!({"root":"@r2"}));
        assert!(!new["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Command-Shift-G"));
        assert_ne!(&new["structuredContent"]["stateId"], state);
        peer.join().unwrap();
    }

    #[test]
    fn mac_session_targets_observed_controls_and_never_replays_lost_input() {
        let (control, daemon, listener) = test_session();
        let peer = thread::spawn(move || {
            let mut value = String::new();
            let mut actions = 0;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                if line.is_empty() {
                    break;
                }
                let req: Value = serde_json::from_str(&line).unwrap();
                let args = &req["args"];
                let result = match req["cmd"].as_str().unwrap() {
                    "listRoots" => {
                        assert_eq!(args["pid"], 123);
                        json!({"roots":[{"pid":123,"rootRef":"window","appName":"Bench","title":"Orders","kind":"window"}]})
                    }
                    "look" => {
                        assert_eq!(args["rootRef"], "window");
                        if args["includeImage"] == true {
                            assert_eq!(args["recognizeText"], true);
                            json!({"lookId":"visual-look","complete":true,
                            "image":{"width":200,"height":120,"pngBase64":"cGl4ZWxz"},
                            "outline":{"role":"Window","ref":"win","children":[
                                {"role":"RecognizedText","pictureOnly":true,"ref":"line",
                                 "title":"Orchid","rect":{"x":20,"y":12,"w":28,"h":10}}
                            ]}})
                        } else {
                            json!({"lookId":"look","complete":true,"outline":{
                            "role":"Window","ref":"win","children":[
                                {"ref":"field","role":"TextField","title":"Quantity","value":value,
                                 "canSetValue":true,"valueReadable":true,"isTextInput":true},
                                {"ref":"save","role":"Button","title":"Save","canPress":true},
                                {"ref":"left","role":"Button","title":"Details","canPress":true},
                                {"ref":"right","role":"Button","title":"Details","canPress":true}
                            ]}})
                        }
                    }
                    "act" => {
                        actions += 1;
                        if args["lookId"] == "visual-look" {
                            if args["action"] == "click" {
                                assert_eq!(args["target"]["x"].as_f64(), Some(34.));
                                assert_eq!(args["target"]["y"].as_f64(), Some(17.));
                                assert!(args["target"].get("ref").is_none());
                            }
                            json!({"outcome":"unknown"})
                        } else {
                            if args["action"] == "press" {
                                assert_eq!(args["target"]["ref"], "save");
                                assert_eq!(args["params"]["label"], "Save");
                                continue; // The response was lost after dispatch.
                            }
                            assert_eq!(args["action"], "setText");
                            assert_eq!(args["target"]["ref"], "field");
                            value = args["params"]["text"].as_str().unwrap().to_owned();
                            json!({"outcome":"unknown"})
                        }
                    }
                    "testCondition" => {
                        assert_eq!(args["scopeRef"], "field");
                        json!({"found":args["value"] == value,"complete":true})
                    }
                    "readText" => {
                        assert_eq!(args["elementRef"], "field");
                        json!({"text":value})
                    }
                    name => panic!("unexpected helper operation {name}"),
                };
                let response = json!({"id":req["id"],"ok":true,"result":result,"accessibility":true,"screenRecording":true});
                writeln!(stream, "{response}").unwrap();
            }
            actions
        });
        control.begin("worker").unwrap();
        let call = |tool, args| control.call("worker", tool, args).unwrap();
        let roots = call("find_roots", json!({"pid":123}));
        assert!(roots.to_string().contains("@r1"));
        assert_eq!(control.status()["state"], "ready");
        let first = call("observe_ui", json!({"root":"@r1"}));
        let id = &first["structuredContent"]["stateId"];
        let result = call("search_ui", json!({"stateId":id,"text":"Quantity"}));
        assert!(result.to_string().contains("@e2"));
        assert!(call("inspect_ui", json!({"stateId":id,"ref":"@e3"}))
            .to_string()
            .contains("Save"));
        assert!(call("expand_ui", json!({"stateId":id,"ref":"@e1"}))
            .to_string()
            .contains("Quantity"));
        for invalid in [
            json!({"action":"press","label":"Details"}),
            json!({"action":"press","label":"Save","ref":"@e4"}),
            json!({"action":"press","label":"Sav"}),
            json!({"action":"press","label":"Quantity"}),
        ] {
            let error = control
                .call(
                    "worker",
                    "act_ui",
                    json!({"stateId":id,
                "actions":[{"action":"press","label":"Save"}, invalid]}),
                )
                .unwrap_err();
            assert!(error.to_string().contains("No actions ran"));
        }
        let next = call(
            "act_ui",
            json!({"stateId":id,
            "actions":[{"action":"setText","ref":"@e2","text":"48"}],
            "expect":{"ref":"@e2","value":"48","timeoutMs":200}}),
        );
        assert_eq!(next["structuredContent"]["postcondition"], "verified");
        let next_id = &next["structuredContent"]["stateId"];
        assert!(control
            .call("worker", "read_text", json!({"stateId":id,"ref":"@e2"}))
            .is_err());
        let read = call("read_text", json!({"stateId":next_id,"ref":"@e2"}));
        assert_eq!(read["structuredContent"]["text"], "48");
        let latest = call(
            "wait_for",
            json!({"stateId":next_id,"ref":"@e2","value":"48","timeoutMs":200}),
        );
        let long_text = "字".repeat(50_000);
        let mut edits = (0..20)
            .map(|i| json!({"action":"setText","ref":"@e2","text":i.to_string()}))
            .collect::<Vec<_>>();
        edits.push(json!({"action":"setText","ref":"@e2","text":long_text}));
        let updated = call(
            "act_ui",
            json!({"stateId":latest["structuredContent"]["stateId"],
            "actions":edits,
            "expect":{"ref":"@e2","value":long_text,"timeoutMs":500}}),
        );
        assert_eq!(updated["structuredContent"]["postcondition"], "verified");
        let lost = call(
            "act_ui",
            json!({"stateId":updated["structuredContent"]["stateId"],
            "actions":[{"action":"press","label":"Save"}]}),
        );
        assert_eq!(lost["structuredContent"]["outcome"], "uncertain");

        let picture = call("observe_ui", json!({"root":"@r1","mode":"visualText"}));
        let state = &picture["structuredContent"]["stateId"];
        assert_eq!(picture["content"][1]["mimeType"], "image/png");
        let rejected = control
            .call(
                "worker",
                "act_ui",
                json!({"stateId":state,
            "actions":[{"action":"press","label":"Orchid"}]}),
            )
            .unwrap_err();
        assert!(rejected
            .to_string()
            .contains("click with the matching RecognizedText ref"));
        let found = call("search_ui", json!({"stateId":state,"text":"Orchid"}));
        let target = &found["structuredContent"]["result"]["matches"][0]["ref"];
        assert!(target.is_string(), "{found}");
        let line = call("read_text", json!({"stateId":state,"ref":target}));
        assert_eq!(line["structuredContent"]["text"], "Orchid");
        let after = call(
            "act_ui",
            json!({"stateId":state,"actions":[
                {"action":"focus"},
                {"action":"moveMouse","x":35,"y":16},
                {"action":"click","ref":target},
                {"action":"typeText","text":"Café 🌸"},
                {"action":"keypress","keys":["cmd","+"]},
                {"action":"drag","path":[{"x":5,"y":10},{"x":110,"y":50}]},
                {"action":"scroll","x":60,"y":40,"scrollY":24}
            ]}),
        );
        assert_eq!(after["structuredContent"]["mode"], "visualText");
        assert_eq!(after["structuredContent"]["image"]["width"], 200);
        assert_eq!(after["content"][1]["data"], "cGl4ZWxz");
        assert_ne!(after["structuredContent"]["stateId"], *state);
        control.take_over("worker");
        assert!(control.call("worker", "find_roots", json!({})).is_err());
        drop(UnixStream::connect(daemon.dir.path().join("s")).unwrap());
        assert_eq!(peer.join().unwrap(), 30);
    }
}
