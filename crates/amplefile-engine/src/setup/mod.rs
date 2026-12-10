//! User-initiated harness setup. Each operation is machine-local, survives
//! window changes, and owns cancellation until its child and stage have drained.
use amplefile_core::RecoverPoison;
pub(crate) mod auth;
mod codex_install;
mod install;
pub(crate) mod node_runtime;
mod terminal;
pub(crate) mod updates;
use crate::{Engine, Harness, Uuid, invalid, lock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
pub use updates::{HarnessUpdate, InstallOwner};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetupAction {
    Install,
    Update,
    SignIn,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum SetupRequest {
    Install,
    Update { version: String },
    SignIn,
    Cancel { id: Uuid },
    SubmitCode { id: Uuid, code: String },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetupPhase {
    Waiting,
    Working,
    Code,
    Failed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupState {
    pub id: Uuid,
    pub action: SetupAction,
    pub phase: SetupPhase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
pub(super) struct Operation {
    pub action: SetupAction,
    offer: Option<updates::Offer>,
    state: Mutex<SetupState>,
    cancel: Arc<AtomicBool>,
    code: Mutex<Option<String>>,
    oauth_state: Mutex<Option<String>>,
}
impl Operation {
    fn new(action: SetupAction) -> Self {
        Self {
            action,
            offer: None,
            state: Mutex::new(SetupState {
                id: Uuid::new_v4(),
                action,
                phase: SetupPhase::Waiting,
                percent: None,
                error: None,
            }),
            cancel: Default::default(),
            code: Default::default(),
            oauth_state: Default::default(),
        }
    }
    pub(super) fn verify_version(&self, version: &str) -> crate::EngineResult<()> {
        self.check()?;
        if self
            .offer
            .as_ref()
            .is_some_and(|offer| offer.version.to_string() != version)
        {
            return Err(invalid("The available version changed. Check for updates again.").into());
        }
        Ok(())
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    pub fn progress(&self, percent: u8) {
        lock(&self.state).percent = Some(percent.min(100));
    }
    pub fn check(&self) -> crate::EngineResult<()> {
        if self.cancelled() {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::Interrupted,
                "Setup was cancelled.",
            ));
        }
        Ok(())
    }
    fn phase(&self, p: SetupPhase) {
        lock(&self.state).phase = p;
    }
    pub(super) fn active(&self) -> bool {
        lock(&self.state).phase != SetupPhase::Failed
    }
    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Engine {
    pub fn setup_state(&self, h: Harness) -> Option<SetupState> {
        lock(&self.inner.state)
            .setups
            .get(&h)
            .map(|op| lock(&op.state).clone())
    }
    pub fn setup(
        &self,
        h: Harness,
        request: SetupRequest,
    ) -> crate::EngineResult<Option<SetupState>> {
        let _writer = lock(&self.inner.turn_writer);
        let mut state = lock(&self.inner.state);
        if state.shutting_down {
            return Err(invalid("The Engine is shutting down.").into());
        }
        let mut offer = None;
        let action = match request {
            SetupRequest::Cancel { id } => {
                if let Some(op) = state.setups.get(&h)
                    && lock(&op.state).id == id
                {
                    op.cancel();
                    if !op.active() {
                        state.setups.remove(&h);
                    }
                }
                self.inner.drained.notify_all();
                drop(state);
                return Ok(self.setup_state(h));
            }
            SetupRequest::SubmitCode { id, code } => {
                let op = state
                    .setups
                    .get(&h)
                    .ok_or_else(|| invalid("This sign-in has already finished."))?;
                let mut row = lock(&op.state);
                if h != Harness::Antigravity
                    || row.id != id
                    || row.phase != SetupPhase::Code
                    || op.cancelled()
                {
                    return Err(invalid("This sign-in is no longer accepting a code.").into());
                }
                let pending = lock(&op.oauth_state);
                let accepted = auth::login_response(pending.as_deref().unwrap_or(""), &code)
                    .ok_or_else(|| {
                        invalid("Paste the code or callback URL from this Google sign-in.")
                    })?;
                *lock(&op.code) = Some(accepted);
                row.phase = SetupPhase::Working;
                return Ok(Some(row.clone()));
            }
            SetupRequest::Install => SetupAction::Install,
            SetupRequest::Update { version } => {
                if let Some(existing) = state.setups.get(&h).filter(|op| op.active()) {
                    return Ok(Some(lock(&existing.state).clone()));
                }
                offer = Some(self.update_offer(h, &version)?);
                SetupAction::Update
            }
            SetupRequest::SignIn => SetupAction::SignIn,
        };
        if let Some(existing) = state.setups.get(&h)
            && existing.active()
        {
            return Ok(Some(lock(&existing.state).clone()));
        }
        let mut op = Operation::new(action);
        op.offer = offer;
        let op = Arc::new(op);
        state.setups.insert(h, op.clone());
        let first = lock(&op.state).clone();
        let engine = self.clone();
        let running = op.clone();
        if let Err(err) = self.spawn_work(format!("{} setup", h.id()), move || {
            engine.run_setup(h, running)
        }) {
            state.setups.remove(&h);
            return Err(err);
        }
        Ok(Some(first))
    }
    fn run_setup(&self, h: Harness, op: Arc<Operation>) {
        let outcome = (|| -> crate::EngineResult<()> {
            let mut state = lock(&self.inner.state);
            while state.active.values().any(|a| a.record.request.harness == h) && !op.cancelled() {
                state = self.inner.drained.wait(state).recover_poison();
            }
            op.check()?;
            drop(state);
            op.phase(SetupPhase::Working);
            if let Some(offer) = &op.offer {
                offer.verify(self, h)?;
                if offer.external_update(self, h, &op)? {
                    return Ok(());
                }
            }
            match op.action {
                SetupAction::Install if self.executable(h).is_some() => Ok(()),
                SetupAction::SignIn if self.executable(h).is_none() => {
                    Err(invalid("Install this AI agent app first.").into())
                }
                SetupAction::SignIn => match h {
                    Harness::Codex => auth::codex(self, &op),
                    Harness::Antigravity => auth::antigravity(self, &op),
                    _ => terminal::launch(self, h, op.action),
                },
                _ => {
                    match h {
                        Harness::ClaudeCode if op.action == SetupAction::Install => {
                            return terminal::launch(self, h, op.action);
                        }
                        Harness::ClaudeCode => {
                            return Err(
                                invalid("Use the original installer to update this app.").into()
                            );
                        }
                        Harness::Codex => codex_install::install(self, &op)?,
                        Harness::Antigravity => install::antigravity(self, &op)?,
                        Harness::Pi | Harness::Copilot => install::npm(self, h, &op)?,
                    }
                    save_settings(self, h)
                }
            }
        })();
        let mut state = lock(&self.inner.state);
        let _ = lock(&op.code).take();
        let _ = lock(&op.oauth_state).take();
        if let Err(err) = outcome
            && !op.cancelled()
        {
            let mut row = lock(&op.state);
            row.phase = SetupPhase::Failed;
            row.error = Some(err.to_string().chars().take(500).collect());
        } else {
            state.setups.remove(&h);
        }
        self.inner.drained.notify_all();
        drop(state);
        if op.action != SetupAction::SignIn {
            lock(&self.inner.update_cache).remove(&h);
        }
        *lock(&self.inner.catalog) = None;
    }
}

fn private_dir(path: &Path) -> crate::EngineResult<()> {
    use std::os::unix::fs::DirBuilderExt;
    if !path.is_absolute() {
        return Err(invalid("An absolute setup directory is required.").into());
    }
    let mut current = std::path::PathBuf::new();
    for component in path.components() {
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() => continue,
            Ok(_) => return Err(invalid("The setup directory changed.").into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        match fs::DirBuilder::new().mode(0o700).create(&current) {
            Ok(_) => {}
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&current)?.is_dir() => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
fn save_settings(engine: &Engine, h: Harness) -> crate::EngineResult<()> {
    let _guard = lock(&engine.inner.choice_writer);
    let root = engine.inner.store.base.join("engine");
    let dir = root.join("userdata");
    private_dir(&dir)?;
    let path = dir.join("settings.json");
    let mut settings: Value = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.into()),
    };
    if !settings.is_object()
        || !(settings["providerInstances"].is_null() || settings["providerInstances"].is_object())
    {
        return Err(invalid("The existing harness settings could not be updated.").into());
    }
    let (driver, config) = match h {
        Harness::Codex => (
            "codex",
            json!({"setupMode":"managed","homePath":root.join("codex-managed")}),
        ),
        Harness::Antigravity => ("antigravity", json!({})),
        Harness::Pi => (
            "pi",
            json!({
                "launchArgs": "--no-extensions --no-skills --no-prompt-templates",
                "binaryPath": root.join("tools/pi/bin/pi")
            }),
        ),
        Harness::Copilot => (
            "acpRegistry",
            json!({
                "agentId": "github-copilot-cli",
                "distribution": "auto",
                "registryIconUrl": "https://cdn.agentclientprotocol.com/registry/v1/latest/github-copilot-cli.svg"
            }),
        ),
        Harness::ClaudeCode => return Ok(()),
    };
    let row = &mut settings["providerInstances"][h.id()];
    if !row.is_object() {
        *row = json!({});
    }
    row["driver"] = driver.into();
    row["enabled"] = true.into();
    if !row["config"].is_object() {
        row["config"] = json!({});
    }
    if matches!(h, Harness::Codex | Harness::Antigravity)
        && let Some(c) = row["config"].as_object_mut()
    {
        c.remove("binaryPath");
        c.remove("commandPath");
    }
    for (k, v) in config
        .as_object()
        .expect("Each managed provider configuration above is constructed as an object")
    {
        row["config"][k] = v.clone();
    }
    if h == Harness::Copilot {
        row["displayName"] = "GitHub Copilot".into();
    }
    crate::store::atomic(&path, &serde_json::to_vec_pretty(&settings)?).map_err(Into::into)
}

fn await_child(
    child: &mut std::process::Child,
    op: &Operation,
    timeout: Duration,
) -> crate::EngineResult<()> {
    let status = await_status(child, op, timeout)?;
    if status.success() {
        Ok(())
    } else {
        Err(crate::EngineError::failure(
            "The vendor setup program did not complete.",
        ))
    }
}
fn await_status(
    child: &mut std::process::Child,
    op: &Operation,
    timeout: Duration,
) -> crate::EngineResult<std::process::ExitStatus> {
    let until = std::time::Instant::now() + timeout;
    loop {
        if op.cancelled() || std::time::Instant::now() >= until {
            // SAFETY: the unreaped setup child owns the process group configured at launch.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
            op.check()?;
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::TimedOut,
                "The setup process did not finish in time.",
            ));
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}
