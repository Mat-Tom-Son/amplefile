//! A window can disappear while its Worker runs. One private Engine process
//! per app profile owns turns; windows and the CLI only hold client handles.
mod agent_submission;
pub use agent_submission::{AgentDraft, AgentSendReply, AgentSubmission, agent_submission_path};
mod appearance;
mod chat_edit;
mod chat_queue;
mod cli_input;
pub use chat_queue::{ChatQueue, QueueEdit, QueueVersion, QueuedMessage, queue_event};
mod desktop_lifetime;
pub use desktop_lifetime::own_desktop_session;
mod conversation;
#[cfg(target_os = "linux")]
mod linux_tray;
#[cfg(target_os = "linux")]
mod termination;
#[cfg(target_os = "linux")]
pub use termination::watch_termination;
mod person_questions;
pub use appearance::AppearanceAct;
pub use chat_edit::{ChatEdit, desktop_chat_draft_path};
pub use person_questions::PersonQuestion;
mod endpoint;
mod folder_act;
pub use cli_input::{ActText, CliFile, InputPath};
pub use conversation::{ConversationAct, Selection};
mod history;
mod window;
mod window_undo;
pub use history::{HistoryAct, Page};
pub use window::WindowAction;
mod wire;
pub use folder_act::{FolderAct, folder_ref};
mod command_line;
pub use command_line::outside_agent_skill;
mod computer_control;
pub mod folder_setup;
mod pictures;
pub use computer_control::ComputerControlAction;
mod automation_proposals;
mod automation_settings;
mod ledger;
mod lineage;
mod login_environment;
mod management;
mod receipt_journal;
mod suggestions;
mod templates;
use ledger::Ledger;
pub use management::ManagementAct;
pub use suggestions::FolderSuggestions;
pub use wire::{ReceiptError, Surface};

use amplefile_engine::{Engine, TurnRecord, TurnRequest};
use endpoint::{Endpoint, private_directory, state_directory};
use serde::de::DeserializeOwned;
use std::{
    fs, io,
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt},
        net::UnixStream,
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command as Process, Stdio},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
use wire::{Command, Request, Response};

pub fn normalize_cli_request_id(value: &str) -> Result<Uuid, &'static str> {
    let value = value.trim().to_ascii_lowercase();
    value
        .parse::<Uuid>()
        .ok()
        .filter(|id| {
            id.hyphenated().to_string() == value
                && matches!(value.as_bytes()[14], b'1'..=b'8')
                && matches!(value.as_bytes()[19], b'8' | b'9' | b'a' | b'b')
        })
        .ok_or("--request-id must be a UUID.")
}

pub fn normalize_receipt_target(value: &str) -> Result<String, &'static str> {
    let value = value.trim();
    if let Ok(id) = normalize_cli_request_id(value) {
        return Ok(id.to_string());
    }
    if value.len() <= 256
        && !value.chars().any(char::is_control)
        && let Some((prefix @ ("settings" | "work-ui"), suffix)) = value.split_once(':')
        && !suffix.is_empty()
    {
        return Ok(match normalize_cli_request_id(suffix) {
            Ok(id) => format!("{prefix}:{id}"),
            Err(_) => value.to_owned(),
        });
    }
    Err("Provide a UUID or a Settings or Work UI receipt id of up to 256 bytes.")
}

fn spawn_engine(mut command: Process, binary: &Path) -> io::Result<()> {
    let mut child = command.spawn().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("Could not start {}: {error}", binary.display()),
        )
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
    fn wait(&self, root: &Path) -> io::Result<HostClient> {
        let failure = {
            let result = self
                .result
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let completed = self
                .finished
                .wait_while(result, |result| result.is_none())
                .unwrap_or_else(|error| error.into_inner());
            match completed.as_ref() {
                Some(Ok(client)) => return Ok(client.clone()),
                Some(Err((kind, message))) => io::Error::new(*kind, message.clone()),
                None => io::Error::other("AmpleFile Engine startup did not report a result."),
            }
        };
        // The Engine may have become ready as the shared attempt timed out.
        HostClient::connect(root).or(Err(failure))
    }
}

struct EngineStartGuard<'a> {
    starting: &'a Mutex<Option<Arc<EngineStart>>>,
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
        *self
            .start
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(result);
        *self
            .starting
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        self.start.finished.notify_all();
    }
}

fn start_desktop_engine(
    mut command: Process,
    binary: &Path,
    root: &Path,
) -> io::Result<HostClient> {
    // One desktop process owns one interactive profile. Concurrent calls
    // keep the same attempt alive until each has received its result.
    static STARTING: Mutex<Option<Arc<EngineStart>>> = Mutex::new(None);
    let mut current = STARTING.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(start) = current.as_ref().cloned() {
        drop(current);
        return start.wait(root);
    }
    let start = Arc::new(EngineStart::default());
    let mut guard = EngineStartGuard {
        starting: &STARTING,
        start: &start,
        result: None,
    };
    *current = Some(start.clone());
    drop(current);
    let result = HostClient::connect(root).or_else(|_| {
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

/// Resolve the same trimmed scope for local CLI reads and admitted CLI acts.
pub fn select_cli_folder<'a>(
    registry: &'a amplefile_core::Registry,
    selector: &str,
) -> io::Result<&'a amplefile_core::ConnectedFolder> {
    let selector = selector.trim();
    registry.select(selector).map_err(|error| {
        let label = if selector.is_empty() { "(empty)" } else { selector };
        match error.kind() {
            io::ErrorKind::InvalidData => io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("Connected Folder name is ambiguous: {label}. Use an exact Connected Folder id."),
            ),
            io::ErrorKind::NotFound if Path::new(selector).is_absolute() => io::Error::new(
                io::ErrorKind::NotFound,
                format!("No Connected Folder is connected at {label}. Name one by its id, its exact name, or its own folder's path."),
            ),
            io::ErrorKind::NotFound => io::Error::new(
                io::ErrorKind::NotFound,
                format!("Connected Folder not found: {label}. Use 'amplefile-native connected-folders list' to find its name or id."),
            ),
            _ => error,
        }
    })
}

const IO_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub struct CliTransportTimeout(String);

impl std::fmt::Display for CliTransportTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CliTransportTimeout {}

fn cli_transport_error(
    error: io::Error,
    timeout: Duration,
    request_id: Uuid,
    receipt: Option<Uuid>,
) -> io::Error {
    let timeout_ms = timeout.as_millis();
    let hint = |id| format!("'amplefile-native receipts show --id {id}' tells whether it ran.");
    match (error.kind(), receipt) {
        (io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut, Some(id)) => io::Error::new(
            io::ErrorKind::TimedOut,
            CliTransportTimeout(format!(
                "AmpleFile did not answer act {id} within {timeout_ms} ms. {}",
                hint(id)
            )),
        ),
        (io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset, Some(id)) => {
            io::Error::new(
                io::ErrorKind::NotConnected,
                format!(
                    "AmpleFile disconnected before answering act {id}. {}",
                    hint(id)
                ),
            )
        }
        (io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut, None) => io::Error::new(
            io::ErrorKind::TimedOut,
            CliTransportTimeout(format!(
                "AmpleFile did not answer CLI request {request_id} within {timeout_ms} ms. Open AmpleFile and check for a dialog, then try again."
            )),
        ),
        _ => error,
    }
}

#[derive(Clone)]
pub struct HostClient {
    parent: Option<String>,
    receipt_warning: Option<fn()>,
    cli_timeout: Option<Duration>,
    socket: Endpoint,
    token: String,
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
        Self::attach(root, "session")
    }
    pub fn connect_cli(root: &Path) -> io::Result<Self> {
        Self::connect_cli_with_timeout(root, Duration::from_secs(1800))
    }
    pub fn connect_cli_with_timeout(root: &Path, timeout: Duration) -> io::Result<Self> {
        let mut client = Self::client_for(root, "cli-session")?;
        client.cli_timeout = Some(timeout);
        client.call::<()>(Command::Ping)?;
        Ok(client)
    }
    /// A vendor's MCP process may call tools for its one live turn.
    pub fn for_harness(root: &Path, token: &str) -> io::Result<Self> {
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Invalid harness session",
            ));
        }
        Ok(Self {
            socket: Endpoint::locate(&state_directory(root)?)?,
            token: token.to_owned(),
            parent: None,
            receipt_warning: None,
            cli_timeout: None,
        })
    }
    fn attach(root: &Path, name: &str) -> io::Result<Self> {
        let client = Self::client_for(root, name)?;
        client.call::<()>(Command::Ping)?;
        Ok(client)
    }
    fn client_for(root: &Path, name: &str) -> io::Result<Self> {
        let state = state_directory(root)?;
        let endpoint = Endpoint::locate(&state)?;
        let token = fs::read_to_string(state.join(name))?;
        if token.len() != 64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid Engine session",
            ));
        }
        Ok(Self {
            socket: endpoint,
            token,
            parent: None,
            receipt_warning: None,
            cli_timeout: None,
        })
    }
    /// File windows are disposable on Linux. The Engine keeps an explicitly
    /// closed desktop session alive until Quit or until a new desktop takes over.
    pub fn desktop_backgrounded(root: &Path, backgrounded: bool) -> io::Result<()> {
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
            return start_desktop_engine(command, &binary, &profile);
        }
        spawn_engine(command, &binary)?;
        Self::wait_for_engine(root)
    }
    fn wait_for_engine(root: &Path) -> io::Result<Self> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match Self::connect(root) {
                Ok(client) => return Ok(client),
                Err(e) if Instant::now() >= deadline => {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!("AmpleFile Engine did not become ready: {e}"),
                    ));
                }
                Err(_) => thread::sleep(Duration::from_millis(25)),
            }
        }
    }
    fn call<T: DeserializeOwned>(&self, command: Command) -> io::Result<T> {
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
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        let receipt = command.cli_receipt_id();
        let request_id = self
            .cli_timeout
            .map(|_| receipt.unwrap_or_else(Uuid::new_v4));
        wire::write_request(
            &mut stream,
            &Request {
                version: wire::VERSION,
                token: self.token.clone(),
                request_id,
                command,
            },
        )?;
        let response = wire::read_response(&stream).map_err(|error| {
            match self.cli_timeout.zip(request_id) {
                Some((timeout, request_id)) => {
                    cli_transport_error(error, timeout, request_id, receipt)
                }
                None => error,
            }
        })?;
        if matches!(response, Response::ValueWithReceiptWarning(_))
            && let Some(handler) = self.receipt_warning
        {
            handler();
        }
        response.into_result()
    }
    pub fn harness_updates(
        &self,
        refresh: bool,
    ) -> io::Result<Vec<amplefile_engine::HarnessUpdate>> {
        self.call(Command::HarnessUpdates { refresh })
    }
    pub fn terminal_setup_command(
        &self,
        harness: amplefile_engine::Harness,
        action: amplefile_engine::SetupAction,
    ) -> io::Result<String> {
        self.call(Command::TerminalSetupCommand { harness, action })
    }
    pub fn harness_setup_states(
        &self,
    ) -> io::Result<Vec<(amplefile_engine::Harness, amplefile_engine::SetupState)>> {
        self.call(Command::HarnessSetupStates)
    }
    pub fn harness_setup(
        &self,
        harness: amplefile_engine::Harness,
        request: amplefile_engine::SetupRequest,
    ) -> io::Result<Option<amplefile_engine::SetupState>> {
        self.call(Command::HarnessSetup { harness, request })
    }
    pub fn continuation_settings(&self) -> io::Result<serde_json::Value> {
        self.call(Command::ContinuationSettings)
    }
    pub fn model_catalog(&self, refresh: bool) -> io::Result<Vec<amplefile_engine::HarnessModels>> {
        self.call(Command::Catalog { refresh })
    }
    pub fn model_preferences(&self) -> io::Result<amplefile_engine::ModelChoices> {
        self.call(Command::ModelPreferences)
    }
    pub fn saved_model(
        &self,
        scope: Option<&str>,
        chat: Option<&str>,
    ) -> io::Result<Option<amplefile_engine::ModelChoice>> {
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
    }
    pub fn compact_chat(
        &self,
        scope: Option<String>,
        chat: String,
        instructions: Option<String>,
    ) -> io::Result<TurnRecord> {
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
    }
    pub fn file_operation_status(
        &self,
        operation: Uuid,
    ) -> io::Result<Option<amplefile_core::FileOperationStatus>> {
        self.call(Command::FileOperationStatus { operation })
    }
    pub fn answer_interaction(
        &self,
        turn: Uuid,
        interaction: &str,
        answers: &serde_json::Value,
    ) -> io::Result<()> {
        self.call(Command::AnswerInteraction {
            turn,
            interaction: interaction.to_owned(),
            answers: answers.clone(),
        })
    }
    pub fn start_agent(&self, request: TurnRequest) -> io::Result<TurnRecord> {
        self.start_agent_attached(request, vec![])
    }
    pub fn start_agent_attached(
        &self,
        request: TurnRequest,
        attachments: Vec<String>,
    ) -> io::Result<TurnRecord> {
        self.start_agent_message(request, attachments, vec![])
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
    }
    pub fn child_chats(
        &self,
        folders: Vec<String>,
    ) -> io::Result<Vec<amplefile_engine::ChildChat>> {
        self.call(Command::ChildChats { folders })
    }
    pub fn list_agent(&self) -> io::Result<Vec<TurnRecord>> {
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
    }
    pub fn conversation_for(
        &self,
        id: Uuid,
        folder: Option<&str>,
        act: ConversationAct,
        surface: Surface,
        reader: Option<&str>,
    ) -> io::Result<serde_json::Value> {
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
    ) -> io::Result<serde_json::Value> {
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
    ) -> io::Result<serde_json::Value> {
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
    }
    pub fn worker_chat_activity(&self) -> io::Result<Vec<amplefile_engine::WorkerChatActivity>> {
        self.call(Command::WorkerChatActivity)
    }

    pub fn chat_work(
        &self,
        folder: String,
        chat: String,
    ) -> io::Result<Option<amplefile_engine::ChatWork>> {
        self.call(Command::ChatWork { folder, chat })
    }

    pub fn continue_chat_work(
        &self,
        folder: String,
        chat: String,
        request: String,
    ) -> io::Result<TurnRecord> {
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
    ) -> io::Result<serde_json::Value> {
        self.call(Command::Requests {
            id: receipt,
            cwd: cwd.to_owned(),
            target: id.map(str::to_owned),
        })
    }
    pub fn active_tasks(&self, id: &str) -> io::Result<Vec<serde_json::Value>> {
        self.call(Command::ActiveTasks {
            folder_id: id.into(),
        })
    }
    pub fn probe(
        &self,
        harness: amplefile_engine::Harness,
    ) -> io::Result<amplefile_engine::HarnessStatus> {
        self.call(Command::Probe { harness })
    }
    pub fn act(
        &self,
        id: Uuid,
        selector: &str,
        act: FolderAct,
        surface: Surface,
    ) -> io::Result<serde_json::Value> {
        self.call_folder_act(id, selector, act, surface, self.parent.clone())
    }
    pub fn act_for(
        &self,
        id: Uuid,
        selector: &str,
        act: FolderAct,
        surface: Surface,
        parent: Option<Uuid>,
    ) -> io::Result<serde_json::Value> {
        self.call_folder_act(id, selector, act, surface, parent.map(|id| id.to_string()))
    }
    fn call_folder_act(
        &self,
        id: Uuid,
        selector: &str,
        act: FolderAct,
        surface: Surface,
        parent: Option<String>,
    ) -> io::Result<serde_json::Value> {
        self.call(Command::FolderAct {
            parent,
            id,
            selector: selector.to_owned(),
            act,
            surface,
        })
    }
    pub fn start(&self, request: TurnRequest) -> io::Result<TurnRecord> {
        self.start_from(request, Surface::MainWindow)
    }
    pub fn start_worker(&self, request: TurnRequest, expected_id: &str) -> io::Result<TurnRecord> {
        self.start_worker_message(request, expected_id, vec![], vec![])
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
    }
    pub fn start_from(&self, request: TurnRequest, surface: Surface) -> io::Result<TurnRecord> {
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
    ) -> io::Result<serde_json::Value> {
        self.call(Command::Register {
            parent: self.parent.clone(),
            id,
            folder: folder.to_owned(),
            surface,
        })
    }
    pub fn receipt(&self, id: Uuid, target: impl ToString) -> io::Result<serde_json::Value> {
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
    ) -> io::Result<TurnRecord> {
        self.call(Command::Stop {
            id,
            receipt_id,
            surface,
        })
    }
    pub fn get(&self, id: Uuid) -> io::Result<TurnRecord> {
        self.call(Command::Get { id })
    }
    pub fn stop(&self, id: Uuid) -> io::Result<TurnRecord> {
        self.stop_from(id, Uuid::new_v4(), Surface::MainWindow)
    }
    pub fn list(&self, chat_id: Option<&str>) -> io::Result<Vec<TurnRecord>> {
        self.call(Command::List {
            chat_id: chat_id.map(String::from),
        })
    }
    pub fn shutdown(&self) -> io::Result<()> {
        self.call(Command::Shutdown)
    }
}

enum ChatAdmission {
    Send,
    FollowUp,
}

struct ChatStart<'a> {
    expected_folder: Option<&'a str>,
    surface: Surface,
    parent: Option<Uuid>,
    attachments: &'a [String],
    addressed_connected_folder_ids: &'a [String],
    admission: ChatAdmission,
}

struct Server {
    chat_queues: Mutex<chat_queue::Queues>,
    file_undo: Mutex<window_undo::Tokens>,
    file_operations: Mutex<std::collections::HashMap<Uuid, amplefile_core::FileOperation>>,
    suggestions: Mutex<suggestions::SuggestionsCache>,
    appearance_slots: Mutex<std::collections::HashMap<String, appearance::Slot>>,
    automations: amplefile_engine::Automations,
    scheduler: management::Scheduler,
    ledger: Mutex<Ledger>,
    work_fence: std::sync::RwLock<()>,
    index: amplefile_core::SmartSearchService,
    engine: Engine,
    root: PathBuf,
    cli_token: String,
    token: String,
    quitting: AtomicBool,
    desktop_detached: AtomicBool,
    desktop_background: Arc<desktop_lifetime::Background>,
    peers: AtomicUsize,
    request_budget: wire::RequestBudget,
}
impl Server {
    fn dispatch(self: &Arc<Self>, request: Request) -> Response {
        let cli_session = request.token == self.cli_token && request.command.available_to_cli();
        let harness_session = matches!(&request.command,
            Command::HarnessTool { task, .. } if self.engine.authorize_harness_token(*task, &request.token)
        );
        if request.version != wire::VERSION
            || !(request.token == self.token || cli_session || harness_session)
        {
            return Response::from_result::<()>(Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Invalid Engine session",
            )));
        }
        if self.quitting.load(Ordering::Acquire) {
            return Response::from_result::<()>(Err(io::Error::other(
                "AmpleFile Engine is quitting",
            )));
        }
        let _work = match self.engine.begin_work() {
            Ok(work) => work,
            Err(error) => return Response::from_result::<()>(Err(error)),
        };
        match request.command {
            Command::FileOperationStatus{operation}=>Response::from_result(self.file_operations.lock().map(|ops|ops.get(&operation).map(|op|op.status())).map_err(|_|io::Error::other("File operations unavailable"))),
            Command::WindowAction{id,action}=>self.perform(id,action.name(),Surface::MainWindow,||{
                let mut value=self.window_action(id,action)?;
                value["receiptId"]=serde_json::json!(id);
                Ok(value)
            }),
            Command::SubmitAgentDraft { id } => self.submit_agent_draft(id),
            Command::StartAgent { request, surface, attachments, addressed_connected_folder_ids } =>
                self.perform(request.id, "agent.send", surface, || {
                    let _fence = self.work_fence.read()
                        .map_err(|_| io::Error::other("Chat reservation unavailable"))?;
                    self.engine.start_agent_message(request, surface.label(), None, &attachments, &addressed_connected_folder_ids)
                }),
            Command::AnswerInteraction{turn,interaction,answers}=>Response::from_result(self.engine.answer_interaction(turn,&interaction,answers)),
            Command::ChildChats{folders}=>Response::from_result(self.engine.child_chats(&folders)),
            Command::ListAgent=>Response::from_result(self.engine.list(None).map(|all|all.into_iter().filter(|r|r.is_agent).collect::<Vec<_>>())),
            Command::Conversation{id,selector,mut act,surface,reader,parent}=>{
                let name = act.name(selector.is_none());
                if act.has_text_file()
                    && let Err(response) = ledger::preflight(&self.ledger, id, name, surface, || act.resolve_text_files())
                {
                    return response;
                }
                self.perform_attributed(id,name,surface,parent.as_deref().or(reader.as_deref()),|task|{

                match &mut act {
                    ConversationAct::Send { parent, .. } if task.is_some() => *parent = task,
                    ConversationAct::Copy { agent_parent, .. } if task.is_some() => *agent_parent = task,
                    _ => {}
                }
                let reg=amplefile_core::Registry::load(&self.root)?;
                let folder=selector.as_deref().map(|s| match surface {
                    Surface::Cli => select_cli_folder(&reg, s),
                    _ => reg.select(s),
                }).transpose()?;
                if let Some(folder) = folder {
                    let _ = amplefile_core::Registry::repair_identity(&self.root, folder);
                }
                let child = match &act {
                    ConversationAct::Status(Selection::Task(task)) => Some((task.clone(), false)),
                    ConversationAct::Result { selection: Selection::Task(task), .. } => Some((task.clone(), true)),
                    _ => None,
                };
                let data = self.conversation(id,folder,act,surface)?;
                if let (Some(task), Some((child, result))) = (task, child) {
                    self.engine.note_child_read(&task.to_string(), &child, result)?;
                }
                Ok(data)
            })
            },
            Command::HarnessTool {id, task, name, arguments} => {
                if name.is_empty() || name.len()>96 || !name.bytes().all(|b|b.is_ascii_lowercase() || b.is_ascii_digit() || b==b'_') {
                    return Response::from_result::<()>(Err(io::Error::new(io::ErrorKind::InvalidInput, "Unknown harness tool.")));
                }
                let execute = |tool: &str, args: &serde_json::Value| self.perform_for(
                    id, &format!("harness.{tool}"), Surface::System, Some(task),
                    || self.engine.harness_tool(task, id, tool.to_owned(), args.clone()),
                );
                if harness_session {
                    Response::from_result(self.engine.execute_harness_tool(
                        task, id, &name, arguments, |tool, args| execute(tool, args).into_result()
                    ))
                } else {
                    execute(&name, &arguments)
                }
            }
            Command::Management{id,surface,act,parent}=>self.perform_attributed(id,act.name(),surface,parent.as_deref(),|_|self.management(id,surface,act)),
            Command::Requests{id,cwd,target}=>self.perform(id,if target.is_some(){"requests.show"}else{"requests.list"},Surface::Cli,||self.request_read(&cwd,target.as_deref())),
            Command::HarnessUpdates{refresh} => Response::from_result(Ok(self.engine.harness_updates(refresh))),
            Command::TerminalSetupCommand { harness, action } => Response::from_result(self.engine.terminal_setup_command(harness, action)),
            Command::HarnessSetupStates => Response::from_result(Ok(amplefile_engine::Harness::ALL.into_iter().filter_map(|h| self.engine.setup_state(h).map(|s|(h,s))).collect::<Vec<_>>())),
            Command::HarnessSetup{harness,request} => Response::from_result(self.engine.setup(harness,request)),
            Command::Catalog{refresh}=>Response::from_result(Ok(self.engine.model_catalog(refresh))),
            Command::ComputerControl{id,action}=>match action {
                ComputerControlAction::RequestPermissions=>self.perform(id,"computer-control.request-permissions",Surface::MainWindow,||self.computer_control(action)),
                ComputerControlAction::StartSharing=>self.perform(id,"computer-control.start-sharing",Surface::MainWindow,||self.computer_control(action)),
                ComputerControlAction::StopSharing=>self.perform(id,"computer-control.stop-sharing",Surface::MainWindow,||self.computer_control(action)),
                ComputerControlAction::TakeOver{task}=>self.perform_for(id,"computer-control.take-over",Surface::MainWindow,Some(task),||self.computer_control(action)),
                _=>Response::from_result(self.computer_control(action))
            },
            Command::AutomationSettings{selected,folder,proposals}=>Response::from_result(self.automation_settings(selected.as_deref(),folder.as_deref(),proposals)),
            Command::ContinuationSettings=>Response::from_result(self.engine.continuation_settings()),
            Command::ImageSettings=>Response::from_result(self.engine.image_settings()),
            Command::SetImageProviderKey{provider,key}=>Response::from_result(self.engine.set_image_provider_key(&provider,key.as_deref())),
            Command::ChangeImageProviderKey { provider, key, revision } => Response::from_result(
                self.engine.change_image_provider_key(&provider, key.as_deref(), Some(&revision))
            ),
            Command::SetImageModel{model}=>Response::from_result(self.engine.set_image_model(model)),
            Command::AddGeneratedImage{id,folder,picture}=>self.perform(id,"files.add-generated-image",Surface::MainWindow,||{
                let _guard=self.work_fence.read().map_err(|_|io::Error::other("Connected Folder reservation unavailable"))?;
                let registry=amplefile_core::Registry::load(&self.root)?;
                let placed=amplefile_engine::add_generated_image(&self.root, registry.select(&folder)?, &picture)?;
                Ok(serde_json::json!({"receiptId":id,"result":placed}))
            }),
            Command::GeneratedImagePlacement{folder,picture}=>Response::from_result((||{
                let registry=amplefile_core::Registry::load(&self.root)?;
                amplefile_engine::generated_image_placement(&self.root,registry.select(&folder)?,&picture)
            })()),
            Command::WorkerChatActivity => Response::from_result(Ok(self.engine.worker_chat_activity())),
            Command::ChatWork { folder, chat } => Response::from_result(self.chat_work(&folder, &chat)),
            Command::ContinueChatWork { id, folder, chat, request } => {
                let surface = if folder == "amplefile-agent" { Surface::Popover } else { Surface::MainWindow };
                self.perform(id, "chat.continue", surface, || {
                    let _reservation = self.work_fence.read()
                        .map_err(|_| io::Error::other("Active work reservation unavailable."))?;
                    self.engine.continue_chat_work(id, &folder, &chat, &request)
                })
            }
            Command::ReadChatQueue { folder, chat } => self.read_queue(folder, chat),
            Command::EditChatQueue { folder, chat, expected, draft } => {
                Response::from_result(self.edit_queue(folder, chat, expected, draft))
            }
            Command::PersonQuestions{folder,chat} => Response::from_result(Ok(self.engine.open_person_questions(folder.as_deref(), &chat))),
            Command::ModelPreferences=>Response::from_result(self.engine.saved_models()),
            Command::SavedModel{scope,chat}=>Response::from_result(self.engine.saved_model(scope.as_deref(),chat.as_deref())),
            Command::ResolveModel{scope,chat}=>Response::from_result(self.engine.resolve_model(scope.as_deref(),chat.as_deref())),
            Command::ChooseModel{id,surface,scope,chat,choice}=>self.perform(id,"connected-folders.worker.model",surface,||self.engine.choose_model(scope.as_deref(),chat.as_deref(),choice)),
            Command::CompactChat { id, scope, chat, instructions } => self.perform(id, "chat.compact", Surface::MainWindow, || {
                let _read = self.work_fence.read()
                    .map_err(|_| io::Error::other("Active work reservation unavailable"))?;
                self.engine.compact(id, scope.as_deref(), &chat, instructions.as_deref())
            }),
            Command::SetModelReasoning{id,scope,chat,expected,level}=>self.perform(id,"connected-folders.worker.reasoning",Surface::MainWindow,||self.engine.set_reasoning(&scope,chat.as_deref(),Some(&expected),&level).map(|_| ())),
            Command::ActiveTasks { folder_id } => Response::from_result(self.active_tasks(&folder_id)),
            Command::Probe{harness}=>Response::from_result(Ok(self.engine.probe(harness))),
            Command::FolderAct {id,selector,act,surface,parent} => self.perform_attributed(id,act.name(),surface,parent.as_deref(),|task| {
                self.folder_act(id,selector,act,task,surface)
            }),
            Command::EngineOperation { id, selector, op, parent } => self.perform_attributed(
                id, op.name(), Surface::Cli, parent.as_deref(),
                |_| self.engine_operation(id, selector.as_deref(), op)
            ),
            Command::FolderSuggestions{folder,path}=>Response::from_result(self.begin_suggestions(folder,path)),
            Command::PollFolderSuggestions{reader,leave}=>Response::from_result(self.poll_suggestions(reader,leave)),
            Command::Ping=>Response::from_result(Ok(())),
            Command::DesktopBackgrounded { backgrounded } => {
                self.desktop_background.set(backgrounded);
                Response::from_result(Ok(()))
            },
            Command::Get{id}=>Response::from_result(self.engine.get(id)),
            Command::List{chat_id}=>Response::from_result(self.engine.list(chat_id.as_deref())),
            Command::Stop{id,receipt_id,surface}=>self.perform(receipt_id,"chat.abort",surface,||self.engine.stop(id)),
            Command::Start { request, surface, expected, attachments, addressed_connected_folder_ids } => {
                self.perform(request.id, "chat.send", surface, || {
                    self.start(request, ChatStart {
                        expected_folder: expected.as_deref(),
                        surface,
                        parent: None,
                        attachments: &attachments,
                        addressed_connected_folder_ids: &addressed_connected_folder_ids,
                        admission: ChatAdmission::Send,
                    })
                })
            },
            Command::Register{id,folder,surface,parent}=>self.perform_attributed(id,"connected-folders.register",surface,parent.as_deref(),|_|{
                let _fence=self.work_fence.write().map_err(|_|io::Error::other("Active work reservation unavailable"))?;
                let (folder,new_identity)=amplefile_core::Registry::connect_with_identity(&self.root,&folder)?;
                let _ = self.automations.note_folder_registered(&folder.id);
                if new_identity && matches!(surface, Surface::MainWindow) {folder_setup::offer(&self.root,&folder.id)?;}
                Ok(serde_json::json!({"id":folder.id,"name":folder.name,"connectedFolderRoot":folder.root}))
            }),
            Command::Receipt{id,target}=>self.perform(id,"receipts.show",Surface::Cli,||{
                let target = normalize_receipt_target(&target)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
                Ok(self.ledger.lock().map_err(|_|io::Error::other("Receipt journal unavailable"))?.lookup(&target))
            }),
            Command::Shutdown=>{
                self.quitting.store(true,Ordering::Release);
                self.desktop_background.set(false);
                Response::from_result(Ok(()))
            }
        }
    }
    fn active_tasks(&self, selector: &str) -> io::Result<Vec<serde_json::Value>> {
        let registry = amplefile_core::Registry::load(&self.root)?;
        let folder = registry.select(selector)?;
        let mut tasks = Vec::new();
        for task in self.engine.list(None)? {
            if task.connected_folder_id.as_ref() == Some(&folder.id) && !task.status.is_terminal() {
                tasks.push(serde_json::json!({
                    "id": task.request.id,
                    "label": if task.compaction {"Chat compaction"} else {"Worker turn"},
                    "status": "running",
                    "connectedFolderId": folder.id,
                    "updatedAt": conversation::timestamp(task.started_at_ms)
                }));
            }
        }
        Ok(tasks)
    }

    fn engine_operation(
        &self,
        id: Uuid,
        selector: Option<&str>,
        op: amplefile_engine::EngineOperation,
    ) -> io::Result<serde_json::Value> {
        let registry = amplefile_core::Registry::load(&self.root)?;
        let owner = selector
            .map(|s| select_cli_folder(&registry, s))
            .transpose()?
            .map(|f| f.id.as_str());
        let Some(removed) = self.engine.removed_folder(owner, &op)? else {
            return self.engine.operate(id, owner, op);
        };
        let folder = registry.select(&removed)?;
        self.remove_connected_folder_when_settled(folder, || self.engine.operate(id, owner, op))
    }

    fn perform<T: serde::Serialize>(
        &self,
        id: Uuid,
        name: &str,
        surface: Surface,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> Response {
        self.perform_for(id, name, surface, None, effect)
    }
    fn perform_for<T: serde::Serialize>(
        &self,
        id: Uuid,
        name: &str,
        surface: Surface,
        parent: Option<Uuid>,
        effect: impl FnOnce() -> io::Result<T>,
    ) -> Response {
        ledger::perform(
            &self.ledger,
            id,
            name,
            surface,
            parent.map(|id| id.to_string()).as_deref(),
            |_| true,
            |_| effect(),
        )
    }
    fn start(
        &self,
        mut request: TurnRequest,
        start: ChatStart<'_>,
    ) -> io::Result<TurnRecord> {
        let ChatStart {
            expected_folder,
            surface,
            parent,
            attachments,
            addressed_connected_folder_ids,
            admission,
        } = start;
        let _admission = self
            .work_fence
            .read()
            .map_err(|_| io::Error::other("Active work reservation unavailable"))?;
        let path = request.cwd.canonicalize()?;
        let reg = amplefile_core::Registry::load(&self.root)?;
        let folder = reg
            .folders()
            .iter()
            .find(|f| f.root == path)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Connect this folder before starting a Worker Chat",
                )
            })?;
        if expected_folder.is_some_and(|id| id != folder.id) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "The selected Connected Folder has changed.",
            ));
        }
        amplefile_core::Registry::repair_identity(&self.root, folder)?;
        let identity = amplefile_core::read_identity(&path)?;
        if identity.map(|manifest| manifest.id) != Some(folder.id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The Connected Folder identity has changed",
            ));
        }
        if matches!(admission, ChatAdmission::FollowUp) {
            // Chat deletion takes this same reservation exclusively. A queued
            // continuation can only enter the existing Chat it was written in.
            amplefile_core::chat_summary(&path, &request.chat_id)?;
        }
        request.cwd = path;
        self.engine.start_worker_message(
            request,
            &folder.id,
            surface.label(),
            parent,
            attachments,
            addressed_connected_folder_ids,
        )
    }
    fn handle(self: &Arc<Self>, stream: UnixStream) -> io::Result<()> {
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        let reply = match wire::read_request(&stream, &self.request_budget) {
            Ok((request, _reservation)) => self.dispatch(request),
            Err(e) => Response::from_result::<()>(Err(e)),
        };
        wire::write_response(stream, &reply)
    }
}

fn publish_token(directory: &Path, name: &str) -> io::Result<String> {
    use io::Write;
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let temporary = directory.join(format!("session-{}", Uuid::new_v4()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(token.as_bytes())?;
    file.sync_all()?;
    fs::rename(&temporary, directory.join(name))?;
    fs::File::open(directory)?.sync_all()?;
    Ok(token)
}
pub fn serve(root: &Path) -> io::Result<()> {
    serve_with_owner(root, None, false)
}

pub fn serve_desktop(root: &Path) -> io::Result<()> {
    serve_with_owner(root, Some(desktop_lifetime::monitor_lock(root)?), false)
}

/// Entry point for the separate Engine process. Library-owned test hosts
/// retain the caller's signal disposition.
pub fn serve_process(root: &Path, desktop: bool) -> io::Result<()> {
    let lease = desktop
        .then(|| desktop_lifetime::monitor_lock(root))
        .transpose()?;
    serve_with_owner(root, lease, true)
}

fn serve_with_owner(
    root: &Path,
    desktop_lease: Option<Arc<fs::File>>,
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] watch_signals: bool,
) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)?;
    let state = state_directory(root)?;
    private_directory(&state)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(state.join("owner.lock"))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(()),
        Err(fs::TryLockError::Error(e)) => return Err(e),
    }
    let (endpoint, listener) = Endpoint::listen(&state)?;
    endpoint.publish(&state)?;
    amplefile_core::recover_folder_edits(root)?;
    amplefile_core::recover_archive_work(root)?;
    for item in amplefile_core::recover_pending_transfers(root)? {
        if item.status == "held" {
            eprintln!(
                "Transfer {} needs recovery: {}",
                item.receipt,
                item.error
                    .as_deref()
                    .unwrap_or("source or destination changed")
            );
        }
    }
    let engine = Engine::open(root)?;
    if let Err(error) = agent_submission::recover(root, &engine) {
        eprintln!("Could not reconcile the AmpleFile Agent draft: {error}");
    }
    #[cfg(target_os = "linux")]
    let _status_item = linux_tray::start(root, &engine);
    #[cfg(target_os = "linux")]
    let index = amplefile_core::SmartSearchService::start_with_power(
        root,
        amplefile_platform::linux_power::pause_background_indexing,
    )?;
    #[cfg(not(target_os = "linux"))]
    let index = amplefile_core::SmartSearchService::start(root)?;
    let automations = amplefile_engine::Automations::open(root, engine.clone())?;
    let cli_dir = root.join("cli");
    private_directory(&cli_dir)?;
    let receipts = cli_dir.join("receipts");
    private_directory(&receipts)?;
    let mut ledger = Ledger::open(&receipts)?;
    ledger.import_prior(&state)?;
    let token = publish_token(&state, "session")?;
    let cli_token = publish_token(&state, "cli-session")?;
    let server = Arc::new(Server {
        chat_queues: Default::default(),
        file_operations: Default::default(),
        file_undo: Default::default(),
        suggestions: Default::default(),
        appearance_slots: Default::default(),
        automations,
        scheduler: management::Scheduler::default(),
        ledger: Mutex::new(ledger),
        cli_token,
        work_fence: std::sync::RwLock::default(),
        index,
        engine,
        root: root.canonicalize()?,
        token,
        quitting: AtomicBool::new(false),
        desktop_detached: AtomicBool::new(false),
        desktop_background: Default::default(),
        peers: AtomicUsize::new(0),
        request_budget: wire::RequestBudget::default(),
    });
    server.queue_changed();
    #[cfg(target_os = "linux")]
    if watch_signals {
        let owner = Arc::downgrade(&server);
        let socket = endpoint.clone();
        watch_termination(move || {
            if let Some(server) = owner.upgrade() {
                server.quitting.store(true, Ordering::Release);
                server.desktop_background.set(false);
                let _ = socket.connect();
            }
        })?;
    }
    #[cfg(target_os = "linux")]
    let power_watch = {
        let owner = Arc::downgrade(&server);
        server
            .automations
            .power_watch(move || {
                if let Some(owner) = owner.upgrade() {
                    owner.scheduler.wake();
                }
            })
            .ok()
    };
    let owner = Arc::clone(&server);
    let scheduler = thread::Builder::new()
        .name("amplefile-automations".into())
        .spawn(move || owner.scheduler.run(&owner))?;
    let owner = Arc::clone(&server);
    let retention = thread::Builder::new()
        .name("amplefile-retention".into())
        .spawn(move || owner.scheduler.run_retention(&owner))?;
    if let Some(lease) = desktop_lease.clone() {
        let owner = Arc::downgrade(&server);
        let socket = endpoint.clone();
        thread::Builder::new()
            .name("amplefile-desktop-lifetime".into())
            .spawn(move || {
                if let Err(error) = desktop_lifetime::watch(owner, &lease, &socket) {
                    eprintln!("Could not observe the desktop session: {error}");
                }
            })?;
    }
    // Blocking accept lets an idle Engine sleep without a polling timer.
    let accepted = loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if server.quitting.load(Ordering::Acquire) {
                    break Ok(());
                }
                if server.peers.fetch_add(1, Ordering::AcqRel) >= 32 {
                    server.peers.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                let owner = Arc::clone(&server);
                let wake = endpoint.clone();
                thread::spawn(move || {
                    let _ = owner.handle(stream);
                    owner.peers.fetch_sub(1, Ordering::AcqRel);
                    if owner.quitting.load(Ordering::Acquire) {
                        let _ = wake.connect();
                    }
                });
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => break Err(e),
        }
    };
    server.quitting.store(true, Ordering::Release);
    server.desktop_background.set(false);
    drop(listener);
    while server.peers.load(Ordering::Acquire) > 0 {
        thread::sleep(Duration::from_millis(10));
    }
    server.scheduler.wake();
    let _ = scheduler.join();
    let _ = retention.join();
    #[cfg(target_os = "linux")]
    drop(power_watch);
    server.index.shutdown();
    server.automations.shutdown();
    server.engine.shutdown();
    let _ = fs::remove_file(state.join("session"));
    let _ = fs::remove_file(state.join("cli-session"));
    endpoint.remove(&state);
    drop(server);
    drop(lock);
    drop(desktop_lease);
    accepted
}

#[cfg(test)]
mod transport_tests {
    use super::*;

    #[test]
    fn startup_panic_releases_waiters_and_clears_the_attempt() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let start = Arc::new(EngineStart::default());
        let starting = Mutex::new(Some(start.clone()));
        let panic = std::panic::catch_unwind(|| {
            let _guard = EngineStartGuard {
                starting: &starting,
                start: &start,
                result: None,
            };
            panic!("interrupted Engine startup fixture");
        });
        assert!(panic.is_err());
        assert!(starting.lock().unwrap().is_none());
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
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        let budget = wire::RequestBudget::default();
        let (request, _reservation) = wire::read_request(&stream, &budget)?;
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
            let (request, _reservation) = wire::read_request(&stream, &budget)?;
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
