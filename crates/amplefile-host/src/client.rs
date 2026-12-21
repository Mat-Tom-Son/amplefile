//! Host connection, Engine startup and typed socket requests.
use crate::{
    ConversationAct, FolderAct, IO_TIMEOUT, ManagementAct, Surface, WindowAction, desktop_lifetime,
    endpoint::{Endpoint, state_directory},
    login_environment,
    wire::{self, Command, Request, Response},
};
use amplefile_core::RecoverPoison;
use amplefile_engine::{TurnRecord, TurnRequest};
use serde::de::DeserializeOwned;
use std::{
    fs, io,
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command as Process, Stdio},
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

fn spawn_engine(mut command: Process, binary: &Path) -> crate::HostResult<()> {
    #[cfg(target_os = "linux")]
    amplefile_core::rpm_installation::require_current()?;
    let mut child = command.spawn().map_err(|source| ConnectProblem::Spawn {
        binary: binary.into(),
        source,
    })?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

type EngineStartResult = Result<HostClient, (io::ErrorKind, String)>;

#[derive(Default)]
struct EngineStart {
    result: Mutex<Option<EngineStartResult>>,
    finished: Condvar,
}

impl EngineStart {
    fn wait(&self, root: &Path) -> crate::HostResult<HostClient> {
        let failure = {
            let result = self.result.lock().recover_poison();
            let completed = self
                .finished
                .wait_while(result, |result| result.is_none())
                .recover_poison();
            match completed.as_ref() {
                Some(Ok(client)) => return Ok(client.clone()),
                Some(Err((kind, message))) => io::Error::new(*kind, message.clone()),
                None => io::Error::other("AmpleFile Engine startup did not report a result."),
            }
        };
        // The Engine may have become ready as the shared attempt timed out.
        HostClient::connect(root).or(Err(failure.into()))
    }
}

#[derive(Default)]
struct DesktopStartup {
    active: Option<Arc<EngineStart>>,
    closing: bool,
}

// One interactive process owns one profile. Only a terminal desktop shutdown
// closes admission. CLI connections and standalone Engine launches are separate.
static STARTING: Mutex<DesktopStartup> = Mutex::new(DesktopStartup {
    active: None,
    closing: false,
});

fn stop_starting_engines(starting: &Mutex<DesktopStartup>, deadline: Instant) -> io::Result<()> {
    let active = {
        let mut startup = starting.lock().recover_poison();
        startup.closing = true;
        startup.active.clone()
    };
    if let Some(start) = active {
        let result = start.result.lock().recover_poison();
        let (result, _) = start
            .finished
            .wait_timeout_while(
                result,
                deadline.saturating_duration_since(Instant::now()),
                |result| result.is_none(),
            )
            .recover_poison();
        if result.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "The Engine was still starting when AmpleFile quit.",
            ));
        }
    }
    Ok(())
}

struct EngineStartGuard<'a> {
    starting: &'a Mutex<DesktopStartup>,
    start: &'a EngineStart,
    result: Option<EngineStartResult>,
}

impl Drop for EngineStartGuard<'_> {
    fn drop(&mut self) {
        let result = self.result.take().unwrap_or_else(|| {
            Err((
                io::ErrorKind::Other,
                "AmpleFile Engine startup was interrupted.".into(),
            ))
        });
        *self.start.result.lock().recover_poison() = Some(result);
        self.starting.lock().recover_poison().active = None;
        self.start.finished.notify_all();
    }
}

fn start_desktop_engine(
    mut command: Process,
    binary: &Path,
    root: &Path,
) -> crate::HostResult<HostClient> {
    // One desktop process owns one interactive profile. Concurrent calls
    // keep the same attempt alive until each has received its result.
    let mut current = STARTING.lock().recover_poison();
    if current.closing {
        return Err(
            io::Error::new(io::ErrorKind::ConnectionAborted, "AmpleFile is quitting.").into(),
        );
    }
    if let Some(start) = current.active.clone() {
        drop(current);
        return start.wait(root);
    }
    let start = Arc::new(EngineStart::default());
    let mut guard = EngineStartGuard {
        starting: &STARTING,
        start: &start,
        result: None,
    };
    current.active = Some(start.clone());
    drop(current);
    let result = HostClient::connect(root).or_else(|_| {
        #[cfg(target_os = "macos")]
        if amplefile_core::identity::MAC_PACKAGED {
            crate::release_handoff::check_mac_profile(root)?;
        }
        login_environment::apply(&mut command);
        spawn_engine(command, binary)?;
        HostClient::wait_for_engine(root)
    });
    guard.result = Some(
        result
            .as_ref()
            .cloned()
            .map_err(|error| (error.kind(), error.to_string())),
    );
    result
}

#[derive(Debug)]
pub struct CliTransportTimeout {
    timeout_ms: u128,
    request_id: Uuid,
    receipt: Option<Uuid>,
}

impl std::fmt::Display for CliTransportTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(id) = self.receipt {
            write!(
                f,
                "AmpleFile did not answer act {id} within {} ms. ",
                self.timeout_ms
            )?;
            receipt_hint(f, id)
        } else {
            write!(
                f,
                "AmpleFile did not answer CLI request {} within {} ms. Open AmpleFile and check for a dialog, then try again.",
                self.request_id, self.timeout_ms
            )
        }
    }
}

impl std::error::Error for CliTransportTimeout {}

fn receipt_hint(f: &mut std::fmt::Formatter<'_>, id: Uuid) -> std::fmt::Result {
    write!(
        f,
        "'{} receipts show --id {id}' tells whether it ran.",
        amplefile_core::identity::CLI_COMMAND
    )
}

#[derive(Debug)]
enum ConnectProblem {
    Spawn { binary: PathBuf, source: io::Error },
    EngineNotReady(io::Error),
    Disconnected { receipt: Uuid, source: io::Error },
}

impl std::fmt::Display for ConnectProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn { binary, source } => {
                write!(f, "Could not start {}: {source}", binary.display())
            }
            Self::EngineNotReady(source) => {
                write!(f, "AmpleFile Engine did not become ready: {source}")
            }
            Self::Disconnected { receipt, .. } => {
                write!(f, "AmpleFile disconnected before answering act {receipt}. ")?;
                receipt_hint(f, *receipt)
            }
        }
    }
}

impl std::error::Error for ConnectProblem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self {
            Self::Spawn { source, .. }
            | Self::Disconnected { source, .. }
            | Self::EngineNotReady(source) => source,
        })
    }
}

impl From<ConnectProblem> for crate::HostError {
    fn from(problem: ConnectProblem) -> Self {
        let kind = match &problem {
            ConnectProblem::Spawn { source, .. } => source.kind(),
            ConnectProblem::EngineNotReady(_) => io::ErrorKind::TimedOut,
            ConnectProblem::Disconnected { .. } => io::ErrorKind::NotConnected,
        };
        Self::with_kind(kind, problem)
    }
}

fn cli_transport_error(
    error: io::Error,
    timeout: Duration,
    request_id: Uuid,
    receipt: Option<Uuid>,
) -> io::Error {
    match (error.kind(), receipt) {
        (io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut, _) => io::Error::new(
            io::ErrorKind::TimedOut,
            CliTransportTimeout {
                timeout_ms: timeout.as_millis(),
                request_id,
                receipt,
            },
        ),
        (io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset, Some(id)) => {
            crate::HostError::from(ConnectProblem::Disconnected {
                receipt: id,
                source: error,
            })
            .into()
        }
        _ => error,
    }
}

#[derive(Clone)]
pub struct HostClient {
    engine_needs_restart: bool,
    parent: Option<String>,
    receipt_warning: Option<fn()>,
    cli_timeout: Option<Duration>,
    pub(super) socket: Endpoint,
    pub(super) token: String,
}
impl HostClient {
    /// Attribute subsequent CLI acts to the explicitly named turn.
    pub fn with_parent(mut self, parent: Option<String>) -> Self {
        self.parent = parent;
        self
    }
    pub fn with_receipt_warning(mut self, handler: fn()) -> Self {
        self.receipt_warning = Some(handler);
        self
    }
    /// Attach to a running interactive session. Read-only CLI commands need no session.
    pub fn connect(root: &Path) -> io::Result<Self> {
        Self::attach(root, "session").map_err(std::io::Error::from)
    }
    pub fn connect_cli(root: &Path) -> crate::HostResult<Self> {
        Self::connect_cli_with_timeout(root, Duration::from_secs(1800))
    }
    pub fn connect_cli_with_timeout(root: &Path, timeout: Duration) -> crate::HostResult<Self> {
        let mut client = Self::client_for(root, "cli-session")?;
        client.cli_timeout = Some(timeout);
        client.read_build()?;
        #[cfg(target_os = "linux")]
        if client.engine_needs_restart() {
            return Err(crate::HostError::failure(
                amplefile_core::rpm_installation::RESTART_REQUIRED,
            ));
        }
        Ok(client)
    }
    pub fn engine_needs_restart(&self) -> bool {
        self.engine_needs_restart
    }
    /// A vendor's MCP process may call tools for its one live turn.
    pub fn for_harness(root: &Path, token: &str) -> crate::HostResult<Self> {
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::PermissionDenied,
                "Invalid harness session",
            ));
        }
        Ok(Self {
            engine_needs_restart: false,
            socket: Endpoint::locate(&state_directory(root)?)?,
            token: token.to_owned(),
            parent: None,
            receipt_warning: None,
            cli_timeout: None,
        })
    }
    fn attach(root: &Path, name: &str) -> crate::HostResult<Self> {
        let mut client = Self::client_for(root, name)?;
        client.read_build()?;
        Ok(client)
    }

    fn read_build(&mut self) -> crate::HostResult<()> {
        let engine: Option<wire::Build> = self.call(Command::Ping)?;
        self.engine_needs_restart =
            wire::Build::current().is_some_and(|build| Some(build) != engine);
        if amplefile_core::identity::MAC_PACKAGED && self.engine_needs_restart {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::WouldBlock,
                "A different version of AmpleFile is still finishing work. Try again when it has quit.",
            ));
        }
        Ok(())
    }
    pub(super) fn client_for(root: &Path, name: &str) -> crate::HostResult<Self> {
        let state = state_directory(root)?;
        let endpoint = Endpoint::locate(&state)?;
        let endpoint = if name == "session" {
            endpoint.prefer_window()?
        } else {
            endpoint
        };
        let token = fs::read_to_string(state.join(name))?;
        if token.len() != 64 {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::InvalidData,
                "Invalid Engine session",
            ));
        }
        Ok(Self {
            engine_needs_restart: false,
            socket: endpoint,
            token,
            parent: None,
            receipt_warning: None,
            cli_timeout: None,
        })
    }
    /// File windows are disposable on Linux. The Engine keeps an explicitly
    /// closed desktop session alive until Quit or until a new desktop takes over.
    pub fn desktop_backgrounded(root: &Path, backgrounded: bool) -> crate::HostResult<()> {
        Self::client_for(root, "session")?.call(Command::DesktopBackgrounded { backgrounded })
    }
    /// Called by a desktop session; command-line writes only use connect.
    pub fn launch(root: &Path) -> io::Result<Self> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)?;
        let binary = std::env::current_exe()?.with_file_name("amplefile-engine");
        let profile = root.canonicalize()?;
        let mut command = Process::new(&binary);
        let interactive = desktop_lifetime::owns(&profile);
        if !interactive && let Ok(client) = Self::connect(&profile) {
            return Ok(client);
        }
        command
            .arg(if interactive {
                "--desktop-state-root"
            } else {
                "--state-root"
            })
            .arg(&profile)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        if interactive {
            return start_desktop_engine(command, &binary, &profile).map_err(std::io::Error::from);
        }
        spawn_engine(command, &binary)?;
        Self::wait_for_engine(root).map_err(std::io::Error::from)
    }
    fn wait_for_engine(root: &Path) -> crate::HostResult<Self> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match Self::connect(root) {
                Ok(client) => return Ok(client),
                Err(e) if Instant::now() >= deadline => {
                    return Err(ConnectProblem::EngineNotReady(e).into());
                }
                Err(_) => thread::sleep(Duration::from_millis(25)),
            }
        }
    }
    pub(super) fn call<T: DeserializeOwned>(&self, command: Command) -> crate::HostResult<T> {
        self.call_with_deadline(command, None)
    }

    fn call_with_deadline<T: DeserializeOwned>(
        &self,
        command: Command,
        deadline: Option<Instant>,
    ) -> crate::HostResult<T> {
        let remaining = |deadline: Instant| {
            let duration = deadline.saturating_duration_since(Instant::now());
            if duration.is_zero() {
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "AmpleFile Engine did not finish quitting.",
                ))
            } else {
                Ok(duration)
            }
        };
        let mut stream = self.socket.connect()?;
        if !matches!(
            &command,
            Command::WindowAction {
                action: WindowAction::Compress { .. } | WindowAction::Extract { .. },
                ..
            }
        ) {
            let timeout = if matches!(&command, Command::DesktopBackgrounded { .. }) {
                Duration::from_millis(600)
            } else {
                self.cli_timeout.unwrap_or(Duration::from_secs(120))
            };
            stream.set_read_timeout(Some(timeout))?;
        }
        stream.set_write_timeout(Some(
            deadline.map(remaining).transpose()?.unwrap_or(IO_TIMEOUT),
        ))?;
        let receipt = command.cli_receipt_id();
        let report_build = matches!(&command, Command::Ping);
        let request_id = self
            .cli_timeout
            .map(|_| receipt.unwrap_or_else(Uuid::new_v4));
        wire::write_request(
            &mut stream,
            &Request {
                version: wire::VERSION,
                token: self.token.clone(),
                report_build,
                request_id,
                created_at_ms: request_id.map(|_| chrono::Utc::now().timestamp_millis()),
                command,
            },
        )?;
        if let Some(deadline) = deadline {
            amplefile_platform::unix_socket::set_read_timeout(&stream, remaining(deadline)?)?;
        }
        let response = wire::read_response(&stream).map_err(|error| {
            match self.cli_timeout.zip(request_id) {
                Some((timeout, request_id)) => {
                    cli_transport_error(error.into(), timeout, request_id, receipt)
                }
                None => error.into(),
            }
        })?;
        let response = response.decode::<T>()?;
        if matches!(response, Response::SuccessWithReceiptWarning(_))
            && let Some(handler) = self.receipt_warning
        {
            handler();
        }
        response.result()
    }
    pub fn harness_updates(
        &self,
        refresh: bool,
    ) -> crate::HostResult<Vec<amplefile_engine::HarnessUpdate>> {
        self.call(Command::HarnessUpdates { refresh })
    }
    pub fn terminal_setup_command(
        &self,
        harness: amplefile_engine::Harness,
        action: amplefile_engine::SetupAction,
    ) -> crate::HostResult<String> {
        self.call(Command::TerminalSetupCommand { harness, action })
    }
    pub fn harness_setup_states(
        &self,
    ) -> crate::HostResult<Vec<(amplefile_engine::Harness, amplefile_engine::SetupState)>> {
        self.call(Command::HarnessSetupStates)
    }
    pub fn harness_setup(
        &self,
        harness: amplefile_engine::Harness,
        request: amplefile_engine::SetupRequest,
    ) -> io::Result<Option<amplefile_engine::SetupState>> {
        self.call(Command::HarnessSetup { harness, request })
            .map_err(std::io::Error::from)
    }
    pub fn continuation_settings(&self) -> crate::HostResult<serde_json::Value> {
        self.call(Command::ContinuationSettings)
    }
    pub fn model_catalog(&self, refresh: bool) -> io::Result<Vec<amplefile_engine::HarnessModels>> {
        self.call(Command::Catalog { refresh })
            .map_err(std::io::Error::from)
    }
    pub fn model_preferences(&self) -> crate::HostResult<amplefile_engine::ModelChoices> {
        self.call(Command::ModelPreferences)
    }
    pub fn saved_model(
        &self,
        scope: Option<&str>,
        chat: Option<&str>,
    ) -> crate::HostResult<Option<amplefile_engine::ModelChoice>> {
        self.call(Command::SavedModel {
            scope: scope.map(str::to_owned),
            chat: chat.map(str::to_owned),
        })
    }
    pub fn resolve_model(
        &self,
        scope: Option<&str>,
        chat: Option<&str>,
    ) -> io::Result<amplefile_engine::ModelChoice> {
        self.call(Command::ResolveModel {
            scope: scope.map(str::to_owned),
            chat: chat.map(str::to_owned),
        })
        .map_err(std::io::Error::from)
    }
    pub fn choose_model(
        &self,
        scope: Option<&str>,
        chat: Option<&str>,
        choice: Option<amplefile_engine::ModelChoice>,
    ) -> io::Result<()> {
        self.call(Command::ChooseModel {
            id: Uuid::new_v4(),
            surface: Surface::MainWindow,
            scope: scope.map(str::to_owned),
            chat: chat.map(str::to_owned),
            choice,
        })
        .map_err(std::io::Error::from)
    }
    pub fn compact_chat(
        &self,
        scope: Option<String>,
        chat: String,
        instructions: Option<String>,
    ) -> crate::HostResult<TurnRecord> {
        self.call(Command::CompactChat {
            id: Uuid::new_v4(),
            scope,
            chat,
            instructions,
        })
    }

    pub fn set_model_reasoning(
        &self,
        scope: String,
        chat: Option<String>,
        expected: amplefile_engine::ModelChoice,
        level: String,
    ) -> io::Result<()> {
        self.call(Command::SetModelReasoning {
            id: Uuid::new_v4(),
            scope,
            chat,
            expected,
            level,
        })
        .map_err(std::io::Error::from)
    }
    pub fn smart_search_activity(
        &self,
        folders: Vec<String>,
    ) -> io::Result<std::collections::BTreeMap<String, amplefile_core::IndexActivity>> {
        self.call(Command::SmartSearchActivity { folders })
            .map_err(std::io::Error::from)
    }

    pub fn window_action(&self, action: WindowAction) -> io::Result<serde_json::Value> {
        self.window_action_with_id(Uuid::new_v4(), action)
    }
    pub fn window_action_with_id(
        &self,
        id: Uuid,
        action: WindowAction,
    ) -> io::Result<serde_json::Value> {
        self.call(Command::WindowAction { id, action })
            .map_err(std::io::Error::from)
    }
    pub fn file_operation_status(
        &self,
        operation: Uuid,
    ) -> crate::HostResult<Option<amplefile_core::FileOperationStatus>> {
        self.call(Command::FileOperationStatus { operation })
    }
    pub fn answer_interaction(
        &self,
        turn: Uuid,
        interaction: &str,
        answers: &serde_json::Value,
    ) -> crate::HostResult<()> {
        self.call(Command::AnswerInteraction {
            turn,
            interaction: interaction.to_owned(),
            answers: answers.clone(),
        })
    }
    pub fn start_agent(&self, request: TurnRequest) -> crate::HostResult<TurnRecord> {
        self.start_agent_attached(request, vec![])
    }
    pub fn start_agent_attached(
        &self,
        request: TurnRequest,
        attachments: Vec<String>,
    ) -> crate::HostResult<TurnRecord> {
        self.start_agent_message(request, attachments, vec![])
            .map_err(crate::HostError::from)
    }
    pub fn start_agent_message(
        &self,
        request: TurnRequest,
        attachments: Vec<String>,
        addressed_connected_folder_ids: Vec<String>,
    ) -> io::Result<TurnRecord> {
        self.call(Command::StartAgent {
            attachments,
            request,
            surface: Surface::Popover,
            addressed_connected_folder_ids,
        })
        .map_err(std::io::Error::from)
    }
    pub fn child_chats(
        &self,
        folders: Vec<String>,
    ) -> io::Result<Vec<amplefile_engine::ChildChat>> {
        self.call(Command::ChildChats { folders })
            .map_err(std::io::Error::from)
    }
    pub fn list_agent(&self) -> crate::HostResult<Vec<TurnRecord>> {
        self.call(Command::ListAgent)
    }
    pub fn conversation(
        &self,
        id: Uuid,
        folder: Option<&str>,
        act: ConversationAct,
        surface: Surface,
    ) -> io::Result<serde_json::Value> {
        self.conversation_for(id, folder, act, surface, None)
            .map_err(std::io::Error::from)
    }
    pub fn conversation_for(
        &self,
        id: Uuid,
        folder: Option<&str>,
        act: ConversationAct,
        surface: Surface,
        reader: Option<&str>,
    ) -> crate::HostResult<serde_json::Value> {
        self.call(Command::Conversation {
            parent: self.parent.clone(),
            reader: reader.map(str::to_owned),
            id,
            selector: folder.map(str::to_owned),
            act,
            surface,
        })
    }
    pub fn engine_operation(
        &self,
        id: Uuid,
        selector: Option<&str>,
        op: amplefile_engine::EngineOperation,
    ) -> crate::HostResult<serde_json::Value> {
        self.call(Command::EngineOperation {
            parent: self.parent.clone(),
            id,
            selector: selector.map(str::to_owned),
            op,
        })
    }
    pub fn harness_tool(
        &self,
        task: Uuid,
        id: Uuid,
        name: String,
        arguments: serde_json::Value,
    ) -> crate::HostResult<serde_json::Value> {
        self.call(Command::HarnessTool {
            task,
            id,
            name,
            arguments,
        })
    }
    pub fn management(
        &self,
        id: Uuid,
        act: ManagementAct,
        surface: Surface,
    ) -> io::Result<serde_json::Value> {
        self.call(Command::Management {
            id,
            act,
            surface,
            parent: self.parent.clone(),
        })
        .map_err(std::io::Error::from)
    }
    pub fn worker_chat_activity(
        &self,
    ) -> crate::HostResult<Vec<amplefile_engine::WorkerChatActivity>> {
        self.call(Command::WorkerChatActivity)
    }

    pub fn chat_work(
        &self,
        folder: String,
        chat: String,
    ) -> crate::HostResult<Option<amplefile_engine::ChatWork>> {
        self.call(Command::ChatWork { folder, chat })
    }

    pub fn continue_chat_work(
        &self,
        folder: String,
        chat: String,
        request: String,
    ) -> crate::HostResult<TurnRecord> {
        self.call(Command::ContinueChatWork {
            id: Uuid::new_v4(),
            folder,
            chat,
            request,
        })
    }

    pub fn request_read(
        &self,
        receipt: Uuid,
        cwd: &Path,
        id: Option<&str>,
    ) -> crate::HostResult<serde_json::Value> {
        self.call(Command::Requests {
            id: receipt,
            cwd: cwd.to_owned(),
            target: id.map(str::to_owned),
        })
    }
    pub fn active_tasks(&self, id: &str) -> crate::HostResult<Vec<serde_json::Value>> {
        self.call(Command::ActiveTasks {
            folder_id: id.into(),
        })
    }
    pub fn act(
        &self,
        id: Uuid,
        selector: &str,
        act: FolderAct,
        surface: Surface,
    ) -> io::Result<serde_json::Value> {
        self.call_folder_act(id, selector, act, surface, self.parent.clone())
            .map_err(std::io::Error::from)
    }
    pub fn act_for(
        &self,
        id: Uuid,
        selector: &str,
        act: FolderAct,
        surface: Surface,
        parent: Option<Uuid>,
    ) -> crate::HostResult<serde_json::Value> {
        self.call_folder_act(id, selector, act, surface, parent.map(|id| id.to_string()))
    }
    fn call_folder_act(
        &self,
        id: Uuid,
        selector: &str,
        act: FolderAct,
        surface: Surface,
        parent: Option<String>,
    ) -> crate::HostResult<serde_json::Value> {
        self.call(Command::FolderAct {
            parent,
            id,
            selector: selector.to_owned(),
            act,
            surface,
        })
    }
    pub fn start(&self, request: TurnRequest) -> crate::HostResult<TurnRecord> {
        self.start_from(request, Surface::MainWindow)
    }
    pub fn start_worker(
        &self,
        request: TurnRequest,
        expected_id: &str,
    ) -> crate::HostResult<TurnRecord> {
        self.start_worker_message(request, expected_id, vec![], vec![])
            .map_err(crate::HostError::from)
    }
    pub fn start_worker_message(
        &self,
        request: TurnRequest,
        expected_id: &str,
        attachments: Vec<String>,
        addressed_connected_folder_ids: Vec<String>,
    ) -> io::Result<TurnRecord> {
        self.call(Command::Start {
            attachments,
            addressed_connected_folder_ids,
            request,
            surface: Surface::MainWindow,
            expected: Some(expected_id.into()),
        })
        .map_err(std::io::Error::from)
    }
    pub fn start_from(
        &self,
        request: TurnRequest,
        surface: Surface,
    ) -> crate::HostResult<TurnRecord> {
        self.call(Command::Start {
            attachments: vec![],
            addressed_connected_folder_ids: vec![],
            request,
            surface,
            expected: None,
        })
    }
    pub fn register(
        &self,
        id: Uuid,
        folder: &Path,
        surface: Surface,
    ) -> crate::HostResult<serde_json::Value> {
        serde_json::to_value(self.register_folder(id, folder, surface)?)
            .map_err(io::Error::other)
            .map_err(Into::into)
    }

    pub fn register_folder(
        &self,
        id: Uuid,
        folder: &Path,
        surface: Surface,
    ) -> crate::HostResult<crate::FolderReference> {
        self.call(Command::Register {
            parent: self.parent.clone(),
            id,
            folder: folder.to_owned(),
            surface,
            container: None,
        })
    }
    pub fn register_nested(
        &self,
        id: Uuid,
        container: String,
        folder: &Path,
    ) -> crate::HostResult<serde_json::Value> {
        self.call(Command::Register {
            parent: None,
            id,
            folder: folder.to_owned(),
            surface: Surface::MainWindow,
            container: Some(container),
        })
    }

    pub fn receipt(&self, id: Uuid, target: impl ToString) -> crate::HostResult<serde_json::Value> {
        self.call(Command::Receipt {
            id,
            target: target.to_string(),
        })
    }
    pub fn stop_from(
        &self,
        id: Uuid,
        receipt_id: Uuid,
        surface: Surface,
    ) -> crate::HostResult<TurnRecord> {
        self.call(Command::Stop {
            id,
            receipt_id,
            surface,
        })
    }
    pub fn get(&self, id: Uuid) -> io::Result<TurnRecord> {
        self.call(Command::Get { id }).map_err(std::io::Error::from)
    }
    pub fn stop(&self, id: Uuid) -> io::Result<TurnRecord> {
        self.stop_from(id, Uuid::new_v4(), Surface::MainWindow)
            .map_err(std::io::Error::from)
    }
    pub fn list(&self, chat_id: Option<&str>) -> io::Result<Vec<TurnRecord>> {
        self.call(Command::List {
            chat_id: chat_id.map(String::from),
        })
        .map_err(std::io::Error::from)
    }
    pub fn shutdown(&self) -> io::Result<()> {
        self.call(Command::Shutdown).map_err(std::io::Error::from)
    }

    /// A desktop Quit is complete once the Engine has settled work and
    /// withdrawn this session. An acknowledgment alone only starts shutdown.
    pub fn shutdown_desktop(root: &Path) -> crate::HostResult<()> {
        Self::shutdown_desktop_with_timeout(root, Duration::from_secs(3))
    }

    #[cfg(target_os = "macos")]
    pub fn restart_runs(&self) -> crate::HostResult<amplefile_engine::RestartRuns> {
        self.call(Command::RestartRuns)
    }

    /// Serialize the last restart decision with desktop Engine startup. A
    /// declined restart leaves the current session fully usable. On success
    /// the Engine is already draining, so no second Shutdown should be sent.
    #[cfg(target_os = "macos")]
    pub fn begin_update_shutdown(
        root: &Path,
        turns: std::collections::BTreeSet<Uuid>,
        runs: amplefile_engine::RestartRuns,
    ) -> crate::HostResult<bool> {
        let deadline = Instant::now() + IO_TIMEOUT;
        let interactive = desktop_lifetime::owns(&root.canonicalize()?);
        let result = (|| {
            if interactive {
                stop_starting_engines(&STARTING, deadline)?;
            }
            Self::client_for(root, "session")?
                .call_with_deadline(Command::ShutdownForUpdate { turns, runs }, Some(deadline))
        })();
        if interactive && !matches!(result, Ok(true)) {
            STARTING.lock().recover_poison().closing = false;
        }
        result
    }

    #[cfg(target_os = "macos")]
    pub fn finish_update_shutdown(root: &Path) -> crate::HostResult<()> {
        wait_for_owner_release(
            &state_directory(root)?,
            Instant::now() + Duration::from_secs(30),
        )?;
        Ok(())
    }

    pub fn shutdown_desktop_for_restart(root: &Path) -> crate::HostResult<()> {
        let timeout = Duration::from_secs(30);
        let deadline = Instant::now() + timeout;
        Self::shutdown_desktop_with_timeout(root, timeout)?;
        // The session token goes away before the old Engine drops its profile
        // and the compatibility listener. A relaunch must wait for both.
        wait_for_owner_release(&state_directory(root)?, deadline)?;
        Ok(())
    }

    fn shutdown_desktop_with_timeout(root: &Path, timeout: Duration) -> crate::HostResult<()> {
        let deadline = Instant::now() + timeout;
        if desktop_lifetime::owns(&root.canonicalize()?) {
            stop_starting_engines(&STARTING, deadline)?;
        }
        let session = state_directory(root)?.join("session");
        let client = match Self::client_for(root, "session") {
            Ok(client) => client,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        client.call_with_deadline::<()>(Command::Shutdown, Some(deadline))?;
        loop {
            match fs::read_to_string(&session) {
                Ok(token) if token != client.token => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error.into()),
                Ok(_) if Instant::now() >= deadline => {
                    return Err(crate::HostError::with_kind(
                        io::ErrorKind::TimedOut,
                        "AmpleFile Engine did not finish quitting.",
                    ));
                }
                Ok(_) => thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

fn wait_for_owner_release(state: &Path, deadline: Instant) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let lock = match fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(state.join("owner.lock"))
    {
        Ok(file) if file.metadata()?.is_file() => file,
        Ok(_) => return Err(io::Error::other("Unexpected Engine lock.")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::Error(error)) => return Err(error),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "The previous Engine still owns this profile.",
                ));
            }
        }
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    use crate::{private_directory, publish_token};

    fn with_engine(
        root: &Path,
        check: impl FnOnce(&HostClient, &HostClient) -> io::Result<()>,
    ) -> io::Result<()> {
        let profile = root.to_owned();
        let engine = thread::spawn(move || crate::serve(&profile));
        let desktop = HostClient::wait_for_engine(root)?;
        let result = HostClient::connect_cli(root)
            .and_then(|client| check(&desktop, &client).map_err(Into::into));
        desktop.shutdown()?;
        engine.join().expect("Engine test thread panicked")?;
        result.map_err(std::io::Error::from)
    }

    #[test]
    fn stale_or_future_cli_frames_cannot_admit_a_folder_registration() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path().join("profile");
        let folder = scratch.path().join("Selected Folder");
        fs::create_dir(&folder)?;
        with_engine(&root, |desktop, client| {
            let id = Uuid::new_v4();
            let send = |created_at_ms| {
                let mut stream = client.socket.connect()?;
                stream.set_read_timeout(Some(IO_TIMEOUT))?;
                wire::write_request(
                    &mut stream,
                    &Request {
                        version: wire::VERSION,
                        token: client.token.clone(),
                        report_build: false,
                        request_id: Some(id),
                        created_at_ms: Some(created_at_ms),
                        command: Command::Register {
                            id,
                            folder: folder.clone(),
                            surface: Surface::Cli,
                            parent: None,
                            container: None,
                        },
                    },
                )?;
                wire::read_response(&stream)?.into_result::<serde_json::Value>()
            };
            let now = chrono::Utc::now().timestamp_millis();
            let stale = send(now - 301_000).unwrap_err();
            let future = send(now + 90_000).unwrap_err();
            let receipt = desktop.receipt(Uuid::new_v4(), id)?;
            assert!(!folder.join(".amplefile").exists());
            assert_eq!(receipt["state"], "not_found");
            assert_eq!(stale.kind(), io::ErrorKind::TimedOut);
            assert_eq!(
                stale.to_string(),
                "CLI request expired before AmpleFile could process it."
            );
            assert_eq!(future.kind(), io::ErrorKind::InvalidData);
            assert_eq!(
                future.to_string(),
                "CLI request timestamp is too far in the future."
            );
            client.register(id, &folder, Surface::Cli)?;
            assert_eq!(
                client
                    .register(id, &folder, Surface::Cli)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::AlreadyExists
            );
            Ok(())
        })
    }

    #[test]
    fn desktop_requests_pass_a_full_general_queue() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        with_engine(scratch.path(), |desktop, client| {
            let mut held = (0..32)
                .map(|_| client.socket.connect())
                .collect::<crate::HostResult<Vec<_>>>()?;
            let mut stream = client.socket.connect()?;
            stream.set_read_timeout(Some(Duration::from_millis(250)))?;
            wire::write_request(
                &mut stream,
                &Request {
                    version: wire::VERSION,
                    token: client.token.clone(),
                    report_build: false,
                    request_id: Some(Uuid::new_v4()),
                    created_at_ms: Some(chrono::Utc::now().timestamp_millis()),
                    command: Command::Ping,
                },
            )?;
            let wait = wire::read_response(&stream)
                .err()
                .expect("the Engine still has 32 open peers");
            assert!(matches!(
                wait.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ));
            desktop.call_with_deadline::<()>(
                Command::Ping,
                Some(Instant::now() + Duration::from_secs(1)),
            )?;
            let mut general_token_on_window = client.clone();
            general_token_on_window.socket = desktop.socket.clone();
            let denied = general_token_on_window
                .call_with_deadline::<()>(
                    Command::Ping,
                    Some(Instant::now() + Duration::from_secs(1)),
                )
                .unwrap_err();
            assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);

            drop(held.pop());
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            wire::read_response(&stream)?.into_result::<()>()?;
            Ok(())
        })
    }

    #[test]
    fn desktop_shutdown_times_out_if_the_window_listener_does_not_answer() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = state_directory(root.path())?;
        private_directory(&state)?;
        let (endpoint, _general) = Endpoint::listen(&state)?;
        endpoint.publish(&state)?;
        let listener = endpoint.window().bind()?;
        publish_token(&state, "session")?;
        let (release, held) = std::sync::mpsc::channel::<()>();
        let server = thread::spawn(move || -> io::Result<()> {
            listener.set_nonblocking(true)?;
            let deadline = Instant::now() + Duration::from_secs(4);
            let (stream, _) = loop {
                match listener.accept() {
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(10))
                    }
                    result => break result?,
                }
            };
            // Accepted sockets inherit nonblocking mode on macOS.
            stream.set_nonblocking(false)?;
            let budget = wire::RequestBudget::default();
            let (request, _reservation) = wire::read_request(&stream, &budget, deadline)?;
            assert!(
                matches!(request.command, Command::Shutdown),
                "Shutdown can go straight to the window socket"
            );
            let _ = held.recv_timeout(Duration::from_secs(5));
            Ok(())
        });
        let started = Instant::now();
        let result = HostClient::shutdown_desktop(root.path());
        let elapsed = started.elapsed();
        drop(release);
        server.join().expect("test listener panicked")?;
        endpoint.window().remove_socket();
        endpoint.remove(&state);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(elapsed < Duration::from_secs(4), "{elapsed:?}");
        Ok(())
    }

    #[test]
    fn restart_waits_for_the_engine_lock_even_after_the_session_disappears() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let state = tempfile::tempdir()?;
        wait_for_owner_release(state.path(), Instant::now())?;
        let path = state.path().join("owner.lock");
        let owner = fs::File::create(&path)?;
        owner.lock()?;
        assert_eq!(
            wait_for_owner_release(state.path(), Instant::now())
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(40));
                drop(owner);
            });
            wait_for_owner_release(state.path(), Instant::now() + Duration::from_secs(5))
        })?;
        let target = state.path().join("other");
        fs::rename(&path, &target)?;
        symlink(target, path)?;
        assert!(wait_for_owner_release(state.path(), Instant::now()).is_err());
        Ok(())
    }

    #[test]
    fn shutdown_quiesces_an_inflight_start_and_keeps_admission_closed() -> io::Result<()> {
        let start = Arc::new(EngineStart::default());
        let starting = Mutex::new(DesktopStartup {
            active: Some(start.clone()),
            closing: false,
        });
        let guard = EngineStartGuard {
            starting: &starting,
            start: &start,
            result: None,
        };
        assert_eq!(
            stop_starting_engines(&starting, Instant::now())
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        assert!(starting.lock().unwrap().closing);
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(40));
                drop(guard);
            });
            stop_starting_engines(&starting, Instant::now() + Duration::from_secs(5))
        })?;
        let startup = starting.lock().unwrap();
        assert!(startup.closing);
        assert!(startup.active.is_none());
        Ok(())
    }

    #[test]
    fn startup_panic_releases_waiters_and_clears_the_attempt() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let start = Arc::new(EngineStart::default());
        let starting = Mutex::new(DesktopStartup {
            active: Some(start.clone()),
            closing: false,
        });
        let panic = std::panic::catch_unwind(|| {
            let _guard = EngineStartGuard {
                starting: &starting,
                start: &start,
                result: None,
            };
            panic!("interrupted Engine startup fixture");
        });
        assert!(panic.is_err());
        assert!(starting.lock().unwrap().active.is_none());
        assert!(start.result.lock().unwrap().is_some());
        let error = start
            .wait(root.path())
            .err()
            .expect("the Engine never started");
        assert_eq!(
            error.to_string(),
            "AmpleFile Engine startup was interrupted."
        );
        Ok(())
    }

    #[test]
    fn startup_waiter_connects_to_an_engine_that_became_ready_after_failure() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = state_directory(root.path())?;
        private_directory(&state)?;
        let (endpoint, listener) = Endpoint::listen(&state)?;
        endpoint.publish(&state)?;
        publish_token(&state, "session")?;
        let start = EngineStart {
            result: Mutex::new(Some(Err((io::ErrorKind::TimedOut, "not ready".into())))),
            ..EngineStart::default()
        };
        let profile = root.path().to_owned();
        let waiter = thread::spawn(move || start.wait(&profile));
        listener.set_nonblocking(true)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let (mut stream, _) = loop {
            match listener.accept() {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                result => break result?,
            }
        };
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        let budget = wire::RequestBudget::default();
        let (request, _reservation) =
            wire::read_request(&stream, &budget, Instant::now() + Duration::from_secs(2))?;
        assert!(matches!(request.command, Command::Ping));
        wire::write_response(&mut stream, &Response::from_result(Ok(())))?;
        waiter.join().expect("the startup waiter panicked")?;
        assert_eq!(
            listener.accept().err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        endpoint.remove(&state);
        Ok(())
    }

    #[test]
    fn non_act_timeout_reports_the_id_sent_to_the_engine() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let state = state_directory(root.path())?;
        private_directory(&state)?;
        let (endpoint, listener) = Endpoint::listen(&state)?;
        endpoint.publish(&state)?;
        publish_token(&state, "cli-session")?;
        let (release, hold) = std::sync::mpsc::channel::<()>();
        let request = thread::spawn(move || -> io::Result<Uuid> {
            let (stream, _) = listener.accept()?;
            let budget = wire::RequestBudget::default();
            let (request, _reservation) =
                wire::read_request(&stream, &budget, Instant::now() + Duration::from_secs(2))?;
            assert!(matches!(request.command, Command::Ping));
            let _ = hold.recv();
            request
                .request_id
                .ok_or_else(|| io::Error::other("Missing request id."))
        });
        let error = HostClient::connect_cli_with_timeout(root.path(), Duration::from_millis(100))
            .err()
            .expect("The server did not respond.");
        drop(release);
        let id = request.join().expect("The test server panicked.")?;
        endpoint.remove(&state);
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(
            error.to_string(),
            format!(
                "AmpleFile did not answer CLI request {id} within 100 ms. Open AmpleFile and check for a dialog, then try again."
            )
        );
        Ok(())
    }
}
