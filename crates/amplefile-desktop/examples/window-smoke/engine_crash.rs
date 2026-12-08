//! Kill the actual window process, let its Worker finish, and reopen its Chat.
use super::*;
use amplefile_engine::{Harness, TurnRequest, TurnStatus};
use amplefile_host::HostClient;

struct Desktop {
    state: PathBuf,
    folder: PathBuf,
    home: PathBuf,
    bin: PathBuf,
    bundle: PathBuf,
    children: Vec<Child>,
}
impl Desktop {
    fn launch(&mut self) -> Result<()> {
        let child = Command::new(self.bundle.join("amplefile-desktop"))
            .arg(&self.folder)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env("XDG_SESSION_TYPE", "x11")
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("XDG_CACHE_HOME", self.home.join(".cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &self.state)
            .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
            .env(
                "PATH",
                env::join_paths([self.bin.as_path(), Path::new("/usr/bin")])?,
            )
            .spawn()?;
        let pid = child.id().to_string();
        self.children.push(child);
        wait_until(
            || {
                xd(&[
                    "search",
                    "--onlyvisible",
                    "--pid",
                    &pid,
                    "--name",
                    "Crash Workshop",
                ])
                .is_ok_and(|id| !id.is_empty())
            },
            "private GPUI window",
        )?;
        wait_until(
            || HostClient::connect(&self.state).is_ok(),
            "interactive Engine",
        )
    }
    fn crash(&mut self) -> Result<()> {
        let child = self.children.last_mut().ok_or("no fixture desktop")?;
        child.kill()?;
        child.wait()?;
        Ok(())
    }
    fn engine(&self) -> Result<(u32, PathBuf)> {
        let parent = self.children.last().ok_or("no fixture desktop")?.id();
        let exe = fs::canonicalize(self.bundle.join("amplefile-engine"))?;
        for proc in fs::read_dir("/proc")?.flatten() {
            let path = proc.path();
            if fs::read_link(path.join("exe")).ok().as_ref() != Some(&exe) {
                continue;
            }
            let status = fs::read_to_string(path.join("status")).unwrap_or_default();
            if status.lines().any(|l| {
                l.strip_prefix("PPid:").and_then(|s| s.trim().parse().ok()) == Some(parent)
            }) {
                return Ok((proc.file_name().to_string_lossy().parse()?, exe));
            }
        }
        Err("the fixture desktop did not spawn the packaged Engine".into())
    }
    fn start(&self, folder_id: &str, chat: &str) -> Result<Uuid> {
        let gate = self.home.join("release-turn");
        if gate.exists() {
            fs::remove_file(gate)?;
        }
        let ready = self.home.join("turn-started");
        if ready.exists() {
            fs::remove_file(&ready)?;
        }
        let host = HostClient::connect(&self.state)?;
        let id = Uuid::new_v4();
        host.start_worker(
            TurnRequest {
                id,
                chat_id: chat.into(),
                cwd: self.folder.clone(),
                harness: Harness::ClaudeCode,
                prompt: "Wait across closed windows. Crash continuity.".into(),
                model: Some("smoke-model".into()),
            },
            folder_id,
        )?;
        wait_until(
            || ready.is_file(),
            "accepted Worker reached the fixture provider",
        )?;
        Ok(id)
    }
    fn check_reply(&self, task: Uuid, chat: &str) -> Result<()> {
        let host = HostClient::connect(&self.state)?;
        wait_until(
            || {
                host.get(task).is_ok_and(|r| {
                    r.status == TurnStatus::Succeeded
                        && r.reply == "The native window received this reply."
                })
            },
            "durable successful turn",
        )?;
        let messages = amplefile_core::read_chat(&self.folder, chat)?;
        let replies = messages
            .iter()
            .filter(|m| {
                m.role == "assistant" && m.content == "The native window received this reply."
            })
            .count();
        if replies != 1 {
            return Err(format!("expected one portable Worker reply, found {replies}").into());
        }
        Ok(())
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Ok(host) = HostClient::connect(&self.state) {
            let _ = host.shutdown();
        }
    }
}
fn alive(engine: &(u32, PathBuf)) -> bool {
    fs::read_link(format!("/proc/{}/exe", engine.0))
        .ok()
        .as_ref()
        == Some(&engine.1)
}
pub(super) fn scenario(evidence: &Path) -> Result<()> {
    let exe = env::current_exe()?;
    let mut desktop = Desktop {
        state: evidence.join("state"),
        folder: evidence.join("Crash Workshop"),
        home: evidence.join("home"),
        bin: evidence.join("bin"),
        bundle: exe
            .parent()
            .and_then(Path::parent)
            .ok_or("missing package")?
            .into(),
        children: vec![],
    };
    for p in [&desktop.home, &desktop.folder, &desktop.bin] {
        fs::create_dir(p)?;
    }
    previously_onboarded(&desktop.state)?;
    symlink(&exe, desktop.bin.join("claude"))?;
    let folder = amplefile_core::Registry::connect(&desktop.state, &desktop.folder)?;
    desktop.launch()?;
    let idle = desktop.engine()?;
    let start = Instant::now();
    desktop.crash()?;
    wait_until(
        || !alive(&idle),
        "idle Engine exit after SIGKILL of private window",
    )?;
    let idle_ms = start.elapsed().as_millis();

    desktop.launch()?;
    let busy = desktop.engine()?;
    let first = desktop.start(&folder.id, "chat-crash-detached")?;
    desktop.crash()?;
    thread::sleep(Duration::from_millis(450));
    if !alive(&busy) {
        return Err("Engine exited before detached Worker could finish".into());
    }
    fs::write(desktop.home.join("release-turn"), b"finish")?;
    wait_until(
        || !alive(&busy),
        "Engine exit after detached Worker settles",
    )?;

    desktop.launch()?;
    desktop.check_reply(first, "chat-crash-detached")?;
    let attached = desktop.engine()?;
    let second = desktop.start(&folder.id, "chat-crash-reattach")?;
    desktop.crash()?;
    desktop.launch()?;
    if !alive(&attached) {
        return Err("replacement window lost its active Engine".into());
    }
    fs::write(desktop.home.join("release-turn"), b"finish")?;
    desktop.check_reply(second, "chat-crash-reattach")?;
    thread::sleep(Duration::from_millis(450));
    if !alive(&attached) {
        return Err("Engine retired under the replacement window".into());
    }
    desktop.crash()?;
    wait_until(|| !alive(&attached), "Engine exit after last owner crashes")?;

    let proof = json!({"idleExitMs":idle_ms,"killedRealWindowProcesses":4,"detachedTurnCompletedExactlyOnce":true,"reattachedToOriginalEngine":true,"reattachedTurnCompletedExactlyOnce":true,"lastOrphanExited":true});
    fs::write(
        evidence.join("engine-crash.json"),
        serde_json::to_vec_pretty(&proof)?,
    )?;
    println!("{proof}");
    Ok(())
}
