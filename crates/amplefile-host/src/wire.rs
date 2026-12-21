use amplefile_core::RecoverPoison;
// The same bounded protocol is used by the desktop window and CLI.
use amplefile_engine::TurnRequest;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

const MAX_REQUEST: usize = 128 * 1024 * 1024;
const MAX_RESPONSE: usize = 256 * 1024 * 1024;
const REQUEST_BUDGET: usize = 256 * 1024 * 1024;
const CLI_REQUEST_MAX_AGE_MS: i64 = 5 * 60 * 1000;
const CLI_REQUEST_FUTURE_SKEW_MS: i64 = 60 * 1000;
pub const VERSION: u8 = 1;

#[derive(Default)]
pub(super) struct PeerSlots {
    active: Mutex<usize>,
    changed: Condvar,
}

impl PeerSlots {
    pub(super) fn wait_for_capacity(&self, capacity: usize, quitting: &AtomicBool) -> bool {
        let active = self.active.lock().recover_poison();
        drop(
            self.changed
                .wait_while(active, |active| {
                    *active == capacity && !quitting.load(Ordering::Acquire)
                })
                .recover_poison(),
        );
        !quitting.load(Ordering::Acquire)
    }

    /// The socket accept loop is the sole producer of peer slots.
    pub(super) fn take(self: &Arc<Self>) -> PeerSlot {
        *self.active.lock().recover_poison() += 1;
        PeerSlot(self.clone())
    }

    pub(super) fn wait_until_idle(&self) {
        let active = self.active.lock().recover_poison();
        drop(
            self.changed
                .wait_while(active, |active| *active != 0)
                .recover_poison(),
        );
    }

    pub(super) fn wake(&self) {
        let _active = self.active.lock().recover_poison();
        self.changed.notify_one();
    }
}

pub(super) struct PeerSlot(Arc<PeerSlots>);

impl Drop for PeerSlot {
    fn drop(&mut self) {
        let mut active = self.0.active.lock().recover_poison();
        *active -= 1;
        self.0.changed.notify_one();
    }
}

pub(super) fn cli_admission_deadline(created_at_ms: Option<i64>) -> crate::HostResult<Instant> {
    let received = Instant::now();
    let now = chrono::Utc::now().timestamp_millis();
    // Older preview CLI clients send directly to the session socket without
    // a timestamp. The age of those calls starts when the host receives them.
    let age = now.saturating_sub(created_at_ms.unwrap_or(now));
    if age > CLI_REQUEST_MAX_AGE_MS {
        return Err(crate::HostError::with_kind(
            io::ErrorKind::TimedOut,
            "CLI request expired before AmpleFile could process it.",
        ));
    }
    if age < -CLI_REQUEST_FUTURE_SKEW_MS {
        return Err(crate::HostError::with_kind(
            io::ErrorKind::InvalidData,
            "CLI request timestamp is too far in the future.",
        ));
    }
    Ok(received + Duration::from_millis((CLI_REQUEST_MAX_AGE_MS - age) as u64))
}

#[derive(Serialize, Deserialize)]
pub struct Request {
    pub version: u8,
    pub token: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report_build: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at_ms: Option<i64>,
    pub command: Command,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Build {
    pub version: String,
    pub release: u32,
}

impl Build {
    pub fn current() -> Option<Self> {
        Some(Self {
            version: amplefile_core::identity::VERSION.to_owned(),
            // Mac updates always advance the product version. Only RPMs can
            // ship a new package release with the same version.
            release: if amplefile_core::identity::MAC_PACKAGED {
                0
            } else {
                amplefile_core::identity::LINUX_RPM_RELEASE?
            },
        })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum Command {
    Ping,
    DesktopBackgrounded {
        backgrounded: bool,
    },
    FolderSuggestions {
        folder: String,
        path: PathBuf,
        #[serde(default)]
        dismissed: Vec<String>,
    },
    PollFolderSuggestions {
        reader: Uuid,
        leave: bool,
    },
    WorkerChatActivity,
    ChatWork {
        folder: String,
        chat: String,
    },
    ContinueChatWork {
        id: Uuid,
        folder: String,
        chat: String,
        request: String,
    },
    ReadChatQueue {
        folder: String,
        chat: String,
    },
    EditChatQueue {
        folder: String,
        chat: String,
        expected: crate::QueueVersion,
        draft: Option<(Uuid, crate::QueuedMessage)>,
    },
    PersonQuestions {
        folder: Option<String>,
        chat: String,
    },
    HarnessTool {
        id: Uuid,
        task: Uuid,
        name: String,
        arguments: serde_json::Value,
    },
    ContinuationSettings,
    SmartSearchActivity {
        folders: Vec<String>,
    },
    AutomationSettings {
        selected: Option<String>,
        folder: Option<String>,
        proposals: bool,
    },
    ImageSettings,
    SetImageModel {
        model: Option<amplefile_engine::ImageModelChoice>,
    },
    SetImageProviderKey {
        provider: String,
        key: Option<String>,
    },
    ChangeImageProviderKey {
        provider: String,
        key: Option<String>,
        revision: String,
    },
    AddGeneratedImage {
        id: Uuid,
        folder: String,
        picture: String,
    },
    GeneratedImagePlacement {
        folder: String,
        picture: String,
    },
    ComputerControl {
        id: Uuid,
        action: crate::ComputerControlAction,
    },
    HarnessSetupStates,
    #[allow(
        clippy::enum_variant_names,
        reason = "The existing name is a versioned host method."
    )]
    TerminalSetupCommand {
        harness: amplefile_engine::Harness,
        action: amplefile_engine::SetupAction,
    },
    HarnessUpdates {
        refresh: bool,
    },
    HarnessSetup {
        harness: amplefile_engine::Harness,
        request: amplefile_engine::SetupRequest,
    },
    EngineOperation {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        id: Uuid,
        selector: Option<String>,
        op: amplefile_engine::EngineOperation,
    },
    Management {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        id: Uuid,
        surface: Surface,
        act: crate::ManagementAct,
    },
    Conversation {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        id: Uuid,
        selector: Option<String>,
        act: crate::ConversationAct,
        #[serde(default)]
        reader: Option<String>,
        surface: Surface,
    },
    Requests {
        id: Uuid,
        cwd: PathBuf,
        target: Option<String>,
    },
    FileOperationStatus {
        operation: Uuid,
    },
    WindowAction {
        id: Uuid,
        action: crate::WindowAction,
    },
    SubmitAgentDraft {
        id: Uuid,
    },
    StartAgent {
        #[serde(default)]
        attachments: Vec<String>,
        #[serde(default)]
        addressed_connected_folder_ids: Vec<String>,
        request: TurnRequest,
        surface: Surface,
    },
    ChildChats {
        folders: Vec<String>,
    },
    ListAgent,
    AnswerInteraction {
        turn: Uuid,
        interaction: String,
        answers: serde_json::Value,
    },
    Catalog {
        refresh: bool,
    },
    ModelPreferences,
    SavedModel {
        scope: Option<String>,
        chat: Option<String>,
    },
    ResolveModel {
        scope: Option<String>,
        chat: Option<String>,
    },
    ChooseModel {
        id: Uuid,
        surface: Surface,
        scope: Option<String>,
        chat: Option<String>,
        choice: Option<amplefile_engine::ModelChoice>,
    },
    CompactChat {
        id: Uuid,
        scope: Option<String>,
        chat: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<String>,
    },
    SetModelReasoning {
        id: Uuid,
        scope: String,
        chat: Option<String>,
        expected: amplefile_engine::ModelChoice,
        level: String,
    },
    ActiveTasks {
        folder_id: String,
    },
    FolderAct {
        #[serde(default)]
        parent: Option<String>,
        id: Uuid,
        selector: String,
        act: crate::FolderAct,
        surface: Surface,
    },
    Start {
        #[serde(default)]
        attachments: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        addressed_connected_folder_ids: Vec<String>,
        expected: Option<String>,
        request: TurnRequest,
        surface: Surface,
    },
    Register {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        id: Uuid,
        folder: PathBuf,
        surface: Surface,
    },
    Receipt {
        id: Uuid,
        target: String,
    },
    Get {
        id: Uuid,
    },
    Stop {
        id: Uuid,
        receipt_id: Uuid,
        surface: Surface,
    },
    List {
        chat_id: Option<String>,
    },
    #[cfg(target_os = "macos")]
    RestartRuns,
    #[cfg(target_os = "macos")]
    ShutdownForUpdate {
        turns: std::collections::BTreeSet<Uuid>,
        runs: amplefile_engine::RestartRuns,
    },
    Shutdown,
}
impl Command {
    pub fn cli_receipt_id(&self) -> Option<Uuid> {
        match self {
            Self::EngineOperation { id, .. }
            | Self::Management { id, .. }
            | Self::Receipt { id, .. }
            | Self::Requests { id, .. }
            | Self::Register { id, .. }
            | Self::FolderAct { id, .. }
            | Self::Conversation { id, .. } => Some(*id),
            _ => None,
        }
    }

    pub fn available_to_cli(&self) -> bool {
        if let Self::Management { act, .. } = self
            && act.window_only()
        {
            return false;
        }
        if matches!(
            self,
            Self::FolderAct {
                act: crate::FolderAct::SmartSearchSet(_) | crate::FolderAct::SmartSearchRefresh,
                ..
            }
        ) {
            return false;
        }
        matches!(
            self,
            Self::EngineOperation { .. }
                | Self::Management {
                    surface: Surface::Cli,
                    ..
                }
                | Self::Ping
                | Self::ActiveTasks { .. }
                | Self::Receipt { .. }
                | Self::Requests { .. }
                | Self::Register {
                    surface: Surface::Cli,
                    container: None,
                    ..
                }
                | Self::FolderAct {
                    surface: Surface::Cli,
                    ..
                }
                | Self::Conversation {
                    surface: Surface::Cli,
                    ..
                }
        )
    }
}
#[derive(Debug)]
pub struct ReceiptError {
    pub receipt_id: Uuid,
    pub message: String,
}
impl std::fmt::Display for ReceiptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ReceiptError {}
/// Stable wire codes. The discriminants retain the spelling used by existing
/// desktop and CLI processes following an Engine restart.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ErrorCode {
    NotFound,
    AlreadyExists,
    PermissionDenied,
    InvalidInput,
    InvalidData,
    WouldBlock,
    NotConnected,
    TimedOut,
    Unsupported,
    #[serde(other)]
    Other,
}

impl From<&crate::HostError> for ErrorCode {
    fn from(error: &crate::HostError) -> Self {
        use crate::HostError;
        match error {
            HostError::Refused(_) => Self::InvalidInput,
            HostError::InvalidData(_) => Self::InvalidData,
            HostError::Missing(_) => Self::NotFound,
            HostError::Conflict(_) => Self::AlreadyExists,
            HostError::Busy(_) => Self::WouldBlock,
            HostError::Denied(_) => Self::PermissionDenied,
            HostError::Unavailable(_) => Self::NotConnected,
            HostError::TimedOut(_) => Self::TimedOut,
            _ => error.kind().into(),
        }
    }
}

impl From<io::ErrorKind> for ErrorCode {
    fn from(kind: io::ErrorKind) -> Self {
        match kind {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::AlreadyExists => Self::AlreadyExists,
            io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            io::ErrorKind::InvalidInput => Self::InvalidInput,
            io::ErrorKind::InvalidData => Self::InvalidData,
            io::ErrorKind::WouldBlock => Self::WouldBlock,
            io::ErrorKind::NotConnected => Self::NotConnected,
            io::ErrorKind::TimedOut => Self::TimedOut,
            io::ErrorKind::Unsupported => Self::Unsupported,
            _ => Self::Other,
        }
    }
}

impl From<ErrorCode> for io::ErrorKind {
    fn from(code: ErrorCode) -> Self {
        match code {
            ErrorCode::NotFound => Self::NotFound,
            ErrorCode::AlreadyExists => Self::AlreadyExists,
            ErrorCode::PermissionDenied => Self::PermissionDenied,
            ErrorCode::InvalidInput => Self::InvalidInput,
            ErrorCode::InvalidData => Self::InvalidData,
            ErrorCode::WouldBlock => Self::WouldBlock,
            ErrorCode::NotConnected => Self::NotConnected,
            ErrorCode::TimedOut => Self::TimedOut,
            ErrorCode::Unsupported => Self::Unsupported,
            ErrorCode::Other => Self::Other,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub enum Response<T = Box<serde_json::value::RawValue>> {
    #[serde(rename = "Value")]
    Success(T),
    #[serde(rename = "ValueWithReceiptWarning")]
    SuccessWithReceiptWarning(T),
    Error {
        code: ErrorCode,
        message: String,
        #[serde(default)]
        receipt_id: Option<Uuid>,
    },
}
impl Response {
    pub fn from_result<T: Serialize>(result: crate::HostResult<T>) -> Self {
        match result
            .and_then(|v| serde_json::value::to_raw_value(&v).map_err(crate::HostError::failure))
        {
            Ok(v) => Self::Success(v),
            Err(e) => Self::Error {
                code: ErrorCode::from(&e),
                receipt_id: None,
                message: e.to_string(),
            },
        }
    }
    pub fn into_result<T: DeserializeOwned>(self) -> crate::HostResult<T> {
        self.decode()?.result()
    }

    pub fn decode<T: DeserializeOwned>(self) -> crate::HostResult<Response<T>> {
        let parse = |v: &serde_json::value::RawValue| {
            serde_json::from_str(v.get()).map_err(io::Error::other)
        };
        Ok(match self {
            Self::Success(v) => Response::Success(parse(&v)?),
            Self::SuccessWithReceiptWarning(v) => Response::SuccessWithReceiptWarning(parse(&v)?),
            Self::Error {
                code,
                message,
                receipt_id,
            } => Response::Error {
                code,
                message,
                receipt_id,
            },
        })
    }

    pub fn with_receipt_warning(payload: &impl Serialize) -> Self {
        match Self::from_result(Ok(payload)) {
            Self::Success(payload) => Self::SuccessWithReceiptWarning(payload),
            error => error,
        }
    }
}

impl<T> Response<T> {
    pub fn result(self) -> crate::HostResult<T> {
        match self {
            Self::Success(v) | Self::SuccessWithReceiptWarning(v) => Ok(v),
            Self::Error {
                code,
                message,
                receipt_id,
            } => {
                let kind = code.into();
                if let Some(receipt_id) = receipt_id {
                    Err(crate::HostError::with_kind(
                        kind,
                        ReceiptError {
                            receipt_id,
                            message,
                        },
                    ))
                } else {
                    Err(crate::HostError::with_kind(kind, message))
                }
            }
        }
    }
}
pub fn write_request(to: impl Write, request: &Request) -> crate::HostResult<()> {
    write(to, request, MAX_REQUEST)
}

pub fn read_request<'a>(
    from: &UnixStream,
    budget: &'a RequestBudget,
    deadline: Instant,
) -> crate::HostResult<(Request, RequestReservation<'a>)> {
    let mut reader = FrameReader {
        stream: from,
        deadline: Some(deadline),
    };
    let length = read_header(&mut reader, MAX_REQUEST)?;
    let reservation = budget.reserve(length)?;
    Ok((read_body(&mut reader, length)?, reservation))
}

pub fn write_response(to: impl Write, response: &Response) -> crate::HostResult<()> {
    write(to, response, MAX_RESPONSE)
}

pub fn read_response(from: &UnixStream) -> crate::HostResult<Response> {
    let deadline = from
        .read_timeout()?
        .and_then(|timeout| Instant::now().checked_add(timeout));
    let mut reader = FrameReader {
        stream: from,
        deadline,
    };
    let length = read_header(&mut reader, MAX_RESPONSE)?;
    read_body(&mut reader, length)
}

pub struct RequestBudget(AtomicUsize);

impl Default for RequestBudget {
    fn default() -> Self {
        Self(AtomicUsize::new(REQUEST_BUDGET))
    }
}

impl RequestBudget {
    pub(super) fn window() -> Self {
        Self(AtomicUsize::new(MAX_REQUEST))
    }

    fn reserve(&self, length: usize) -> crate::HostResult<RequestReservation<'_>> {
        self.0
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |available| {
                available.checked_sub(length)
            })
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "AmpleFile is busy receiving requests. Try again.",
                )
            })?;
        Ok(RequestReservation {
            budget: self,
            length,
        })
    }
}

pub struct RequestReservation<'a> {
    budget: &'a RequestBudget,
    length: usize,
}

impl Drop for RequestReservation<'_> {
    fn drop(&mut self) {
        self.budget.0.fetch_add(self.length, Ordering::Relaxed);
    }
}

struct FrameReader<'a> {
    stream: &'a UnixStream,
    deadline: Option<Instant>,
}

impl Read for FrameReader<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if let Some(deadline) = self.deadline {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|remaining| !remaining.is_zero())
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::TimedOut, "Engine frame read timed out")
                })?;
            amplefile_platform::unix_socket::set_read_timeout(self.stream, remaining)?;
        }
        self.stream.read(bytes).map_err(|error| {
            if self.deadline.is_some() && error.kind() == io::ErrorKind::WouldBlock {
                io::Error::new(io::ErrorKind::TimedOut, "Engine frame read timed out")
            } else {
                error
            }
        })
    }
}

fn write<T: Serialize>(mut to: impl Write, value: &T, limit: usize) -> crate::HostResult<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > limit {
        return Err(crate::HostError::with_kind(
            io::ErrorKind::InvalidData,
            "Engine message is too large",
        ));
    }
    to.write_all(&(bytes.len() as u32).to_be_bytes())?;
    to.write_all(&bytes).map_err(Into::into)
}

fn read_header(mut from: impl Read, limit: usize) -> crate::HostResult<usize> {
    let mut header = [0; 4];
    from.read_exact(&mut header)?;
    let length = u32::from_be_bytes(header) as usize;
    if length > limit {
        return Err(crate::HostError::with_kind(
            io::ErrorKind::InvalidData,
            "Engine message is too large",
        ));
    }
    Ok(length)
}

fn read_body<T: DeserializeOwned>(mut from: impl Read, length: usize) -> crate::HostResult<T> {
    let mut body = vec![0; length];
    from.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Surface {
    System,
    Cli,
    MainWindow,
    Popover,
}
impl Surface {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Cli => "cli",
            Self::Popover => "popover",
            Self::MainWindow => "main-window",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_restart_check_and_shutdown_are_private_to_the_desktop() {
        for command in [
            Command::RestartRuns,
            Command::ShutdownForUpdate {
                turns: Default::default(),
                runs: Default::default(),
            },
        ] {
            let bytes = serde_json::to_vec(&command).unwrap();
            let decoded: Command = serde_json::from_slice(&bytes).unwrap();
            assert!(!decoded.available_to_cli());
            assert!(decoded.cli_receipt_id().is_none());
        }
    }

    #[test]
    fn a_legacy_error_frame_keeps_its_code_text_and_receipt() -> io::Result<()> {
        let receipt = Uuid::new_v4();
        let frame = format!(
            "{{\"Error\":{{\"code\":\"WouldBlock\",\"message\":\"This Chat is busy.\",\"receipt_id\":\"{receipt}\"}}}}"
        );
        let response: Response = serde_json::from_str(&frame)?;
        let error = response.into_result::<()>().expect_err("refused act");
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(error.to_string(), "This Chat is busy.");
        assert_eq!(
            error
                .get_ref()
                .and_then(|cause| cause.downcast_ref::<ReceiptError>())
                .map(|error| error.receipt_id),
            Some(receipt),
        );
        Ok(())
    }

    #[test]
    fn rejects_an_oversized_frame_before_reading_any_body() -> io::Result<()> {
        let (mut sender, receiver) = UnixStream::pair()?;
        sender.write_all(&((MAX_REQUEST + 1) as u32).to_be_bytes())?;
        let budget = RequestBudget::default();
        let request = read_request(&receiver, &budget, Instant::now() + Duration::from_secs(2))
            .err()
            .expect("Oversized request accepted");
        sender.write_all(&((MAX_RESPONSE + 1) as u32).to_be_bytes())?;
        let response = read_response(&receiver)
            .err()
            .expect("Oversized response accepted");
        for error in [request, response] {
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(error.to_string(), "Engine message is too large");
        }
        Ok(())
    }

    #[test]
    fn concurrent_requests_share_the_budget_until_dispatch_releases_it() -> io::Result<()> {
        let request = Request {
            version: VERSION,
            token: "test".to_owned(),
            report_build: false,
            request_id: None,
            created_at_ms: None,
            command: Command::Ping,
        };
        let mut frame = Vec::new();
        write_request(&mut frame, &request)?;
        let budget = RequestBudget(AtomicUsize::new(frame.len() - 4));

        let (mut first_sender, first_receiver) = UnixStream::pair()?;
        first_sender.write_all(&frame)?;
        let (_, in_flight) = read_request(
            &first_receiver,
            &budget,
            Instant::now() + Duration::from_secs(2),
        )?;

        let (mut second_sender, second_receiver) = UnixStream::pair()?;
        second_receiver.set_read_timeout(Some(Duration::from_secs(1)))?;
        second_sender.write_all(&frame[..4])?;
        let error = read_request(
            &second_receiver,
            &budget,
            Instant::now() + Duration::from_secs(2),
        )
        .err()
        .expect("Concurrent budget exceeded");
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            error.to_string(),
            "AmpleFile is busy receiving requests. Try again."
        );

        drop(in_flight);
        second_sender.write_all(&frame)?;
        let (recovered, _) = read_request(
            &second_receiver,
            &budget,
            Instant::now() + Duration::from_secs(2),
        )?;
        assert!(matches!(recovered.command, Command::Ping));
        Ok(())
    }

    #[test]
    fn progress_does_not_extend_the_frame_deadline() -> io::Result<()> {
        let (mut sender, receiver) = UnixStream::pair()?;
        receiver.set_read_timeout(Some(Duration::from_millis(350)))?;
        let data = Response::from_result(Ok("dripped response"));
        let mut frame = Vec::new();
        write_response(&mut frame, &data)?;
        std::thread::scope(|scope| -> io::Result<()> {
            let writer = scope.spawn(move || {
                // Deliver the full header promptly and each body chunk
                // within the original per-read timeout.
                sender.write_all(&frame[..4])?;
                for chunk in frame[4..].chunks(4) {
                    std::thread::sleep(Duration::from_millis(70));
                    sender.write_all(chunk)?;
                }
                Ok::<_, io::Error>(())
            });
            let error = read_response(&receiver)
                .err()
                .expect("Slow frame extended the deadline");
            assert!(matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ));
            writer.join().expect("Frame sender panicked")?;
            Ok(())
        })
    }

    #[test]
    fn one_request_deadline_covers_a_slow_header_and_body() -> io::Result<()> {
        let (mut sender, receiver) = UnixStream::pair()?;
        let request = Request {
            version: VERSION,
            token: "fixture".into(),
            report_build: false,
            request_id: None,
            created_at_ms: None,
            command: Command::Ping,
        };
        let mut frame = Vec::new();
        write_request(&mut frame, &request)?;
        // Each gap fits a 350 ms per-read timeout. The header and body
        // would also fit separate deadlines, but their combined time doesn't.
        receiver.set_read_timeout(Some(Duration::from_millis(350)))?;
        std::thread::scope(|scope| -> io::Result<()> {
            let writer = scope.spawn(move || {
                sender.write_all(&frame[..2])?;
                std::thread::sleep(Duration::from_millis(200));
                sender.write_all(&frame[2..8])?;
                std::thread::sleep(Duration::from_millis(200));
                sender.write_all(&frame[8..])
            });
            let budget = RequestBudget::default();
            let error = read_request(
                &receiver,
                &budget,
                Instant::now() + Duration::from_millis(350),
            )
            .err()
            .expect("Receiving a partial frame must not restart its deadline");
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
            writer.join().expect("Frame sender panicked")?;
            Ok(())
        })
    }
}
