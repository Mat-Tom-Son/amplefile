// The same bounded protocol is used by the desktop window and CLI.
use amplefile_engine::TurnRequest;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use uuid::Uuid;

const MAX_REQUEST: usize = 128 * 1024 * 1024;
const MAX_RESPONSE: usize = 256 * 1024 * 1024;
pub const VERSION: u8 = 1;

#[derive(Serialize, Deserialize)]
pub struct Request {
    pub version: u8,
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Uuid>,
    pub command: Command,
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
    Probe {
        harness: amplefile_engine::Harness,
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
                | Self::Probe { .. }
                | Self::ActiveTasks { .. }
                | Self::Receipt { .. }
                | Self::Requests { .. }
                | Self::Register {
                    surface: Surface::Cli,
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
#[derive(Serialize, Deserialize)]
pub enum Response {
    Value(serde_json::Value),
    ValueWithReceiptWarning(serde_json::Value),
    Error {
        code: String,
        message: String,
        #[serde(default)]
        receipt_id: Option<Uuid>,
    },
}
impl Response {
    pub fn from_result<T: Serialize>(result: io::Result<T>) -> Self {
        match result.and_then(|v| serde_json::to_value(v).map_err(io::Error::other)) {
            Ok(v) => Self::Value(v),
            Err(e) => Self::Error {
                code: format!("{:?}", e.kind()),
                receipt_id: None,
                message: e.to_string(),
            },
        }
    }
    pub fn into_result<T: DeserializeOwned>(self) -> io::Result<T> {
        match self {
            Self::Value(v) | Self::ValueWithReceiptWarning(v) => {
                serde_json::from_value(v).map_err(io::Error::other)
            }
            Self::Error {
                code,
                message,
                receipt_id,
            } => {
                let kind = match code.as_str() {
                    "NotFound" => io::ErrorKind::NotFound,
                    "AlreadyExists" => io::ErrorKind::AlreadyExists,
                    "PermissionDenied" => io::ErrorKind::PermissionDenied,
                    "InvalidInput" => io::ErrorKind::InvalidInput,
                    "InvalidData" => io::ErrorKind::InvalidData,
                    "WouldBlock" => io::ErrorKind::WouldBlock,
                    "NotConnected" => io::ErrorKind::NotConnected,
                    "TimedOut" => io::ErrorKind::TimedOut,
                    "Unsupported" => io::ErrorKind::Unsupported,
                    _ => io::ErrorKind::Other,
                };
                if let Some(receipt_id) = receipt_id {
                    Err(io::Error::new(
                        kind,
                        ReceiptError {
                            receipt_id,
                            message,
                        },
                    ))
                } else {
                    Err(io::Error::new(kind, message))
                }
            }
        }
    }
}
pub fn write_request(to: impl Write, request: &Request) -> io::Result<()> {
    write(to, request, MAX_REQUEST)
}

pub fn read_request(from: impl Read) -> io::Result<Request> {
    read(from, MAX_REQUEST)
}

pub fn write_response(to: impl Write, response: &Response) -> io::Result<()> {
    write(to, response, MAX_RESPONSE)
}

pub fn read_response(from: impl Read) -> io::Result<Response> {
    read(from, MAX_RESPONSE)
}

fn write<T: Serialize>(mut to: impl Write, value: &T, limit: usize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Engine message is too large",
        ));
    }
    to.write_all(&(bytes.len() as u32).to_be_bytes())?;
    to.write_all(&bytes)
}

fn read<T: DeserializeOwned>(mut from: impl Read, limit: usize) -> io::Result<T> {
    let mut header = [0; 4];
    from.read_exact(&mut header)?;
    let len = u32::from_be_bytes(header) as usize;
    if len > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Engine message is too large",
        ));
    }
    // Allocate as bytes arrive. Unfinished requests may advertise the full limit
    // without making every peer reserve it before sending any data.
    let mut bytes = Vec::new();
    from.take(len as u64).read_to_end(&mut bytes)?;
    if bytes.len() != len {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Engine closed an incomplete message",
        ));
    }
    Ok(serde_json::from_slice(&bytes)?)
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

    #[test]
    fn rejects_an_oversized_frame_before_reading_any_body() {
        // Supplying only the header distinguishes the frame limit from an EOF
        // encountered while trying to allocate and read the advertised body.
        let request = ((MAX_REQUEST + 1) as u32).to_be_bytes();
        let response = ((MAX_RESPONSE + 1) as u32).to_be_bytes();
        for error in [
            read_request(request.as_slice()).err(),
            read_response(response.as_slice()).err(),
        ] {
            let error = error.expect("Oversized frame accepted");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(error.to_string(), "Engine message is too large");
        }
    }
}
