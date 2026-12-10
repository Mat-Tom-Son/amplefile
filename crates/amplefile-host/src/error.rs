amplefile_core::backend_error!(
    HostError,
    Core(amplefile_core::CoreError),
    Engine(amplefile_engine::EngineError),
    Platform(amplefile_platform::PlatformError)
);

pub type HostResult<T> = Result<T, HostError>;

impl From<rustix::io::Errno> for HostError {
    fn from(error: rustix::io::Errno) -> Self {
        Self::Io(error.into())
    }
}

impl From<std::ffi::NulError> for HostError {
    fn from(error: std::ffi::NulError) -> Self {
        Self::Io(error.into())
    }
}

impl From<serde_json::Error> for HostError {
    fn from(error: serde_json::Error) -> Self {
        Self::Io(error.into())
    }
}

impl From<tempfile::PersistError> for HostError {
    fn from(error: tempfile::PersistError) -> Self {
        Self::Io(error.error)
    }
}

#[derive(Debug)]
pub(crate) enum HostProblem {
    AmbiguousFolder(String),
    MissingFolder {
        label: String,
        absolute: bool,
    },
    MissingFromChat(&'static str),
    MissingAgent,
    WaitingForAnswer,
    RequestOutstanding,
    TurnStopped,
    TurnRunning,
    TaskWithoutRequest,
    TaskInAnotherFolder,
    SupersededTask,
    TurnSettling,
    ChatMessageLimit,
    RequestReadFromConnectedFolder,
    CyclicRequest,
    WorkerChatRequired,
    WorkerAssignmentMessage,
    FolderAdmissionUnavailable,
    WorkReservationUnavailable,
    RecordedTurnFailed,
    TurnFailed,
    PrivateEngineState(std::path::PathBuf),
    SkillOccupied(std::path::PathBuf),
    DuplicateAct {
        id: uuid::Uuid,
        attempt: Option<PreviousAttempt>,
    },
}

#[derive(Debug)]
pub(crate) struct PreviousAttempt {
    pub(crate) command: String,
    pub(crate) timestamp: String,
    pub(crate) outcome: Option<String>,
}

impl std::fmt::Display for HostProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use HostProblem::*;
        match self {
            AmbiguousFolder(label) => write!(
                f,
                "Connected Folder name is ambiguous: {label}. Use an exact Connected Folder id."
            ),
            MissingFolder {
                label,
                absolute: true,
            } => write!(
                f,
                "No Connected Folder is connected at {label}. Name one by its id, its exact name, or its own folder's path."
            ),
            MissingFolder {
                label,
                absolute: false,
            } => write!(
                f,
                "Connected Folder not found: {label}. Use '{} connected-folders list' to find its name or id.",
                amplefile_core::identity::CLI_COMMAND
            ),
            MissingFromChat(what) => write!(f, "{what} not found in this Chat scope."),
            MissingAgent => {
                f.write_str("No AmpleFile Agent exists yet. Send a message to start one.")
            }
            WaitingForAnswer => f.write_str("The request is waiting on an answer."),
            RequestOutstanding => f.write_str("The request is outstanding. Use status or wait."),
            TurnStopped => f.write_str("The turn was stopped."),
            TurnRunning => f.write_str("The turn is still running."),
            TaskWithoutRequest => f.write_str("That task does not belong to a request on record."),
            TaskInAnotherFolder => {
                f.write_str("That task belongs to another Connected Folder's turn.")
            }
            SupersededTask => f.write_str(
                "That task is an older turn of its request; use the turn that is running now.",
            ),
            TurnSettling => f.write_str("That task's turn is stopping or has already finished."),
            ChatMessageLimit => f.write_str("Choose between 1 and 100000 messages."),
            RequestReadFromConnectedFolder => {
                f.write_str("Use chat status to follow work inside a Connected Folder.")
            }
            CyclicRequest => f.write_str("Cyclic request graph."),
            WorkerChatRequired => f.write_str("This action needs a Worker Chat."),
            WorkerAssignmentMessage => {
                f.write_str("A Worker assignment needs a message of up to 1 MiB.")
            }
            FolderAdmissionUnavailable => f.write_str("Connected Folder admission unavailable."),
            WorkReservationUnavailable => f.write_str("Active work reservation unavailable"),
            RecordedTurnFailed => f.write_str("The recorded turn did not succeed."),
            TurnFailed => f.write_str("The turn failed."),
            PrivateEngineState(path) => write!(
                f,
                "Engine state needs a private directory owned by this user: {}",
                path.display()
            ),
            SkillOccupied(path) => write!(f, "A different Skill occupies {}.", path.display()),
            DuplicateAct { id, attempt } => {
                f.write_str("This act request id was already executed")?;
                if let Some(attempt) = attempt {
                    write!(
                        f,
                        " ({}, {} at {})",
                        attempt.command.replace('.', " "),
                        attempt.outcome.as_deref().unwrap_or("started"),
                        attempt.timestamp
                    )?;
                }
                write!(
                    f,
                    ", so it was not run again. '{} receipts show --id {id}' shows its receipt; send the command with a new --request-id to run it again.",
                    amplefile_core::identity::CLI_COMMAND
                )
            }
        }
    }
}

impl std::error::Error for HostProblem {}

impl From<HostProblem> for HostError {
    fn from(problem: HostProblem) -> Self {
        use HostProblem::*;
        match problem {
            AmbiguousFolder(_) | SkillOccupied(_) | DuplicateAct { .. } => {
                Self::Conflict(Box::new(problem))
            }
            MissingFolder { .. } | MissingAgent | MissingFromChat(_) => {
                Self::Missing(Box::new(problem))
            }
            WaitingForAnswer | RequestOutstanding | TurnStopped | TurnRunning
            | TaskWithoutRequest | TaskInAnotherFolder | SupersededTask | TurnSettling => {
                Self::Busy(Box::new(problem))
            }
            ChatMessageLimit | WorkerChatRequired | WorkerAssignmentMessage => {
                Self::Refused(Box::new(problem))
            }
            FolderAdmissionUnavailable
            | WorkReservationUnavailable
            | RecordedTurnFailed
            | TurnFailed => Self::Failure(Box::new(problem)),
            RequestReadFromConnectedFolder | PrivateEngineState(_) => {
                Self::Denied(Box::new(problem))
            }
            CyclicRequest => Self::InvalidData(Box::new(problem)),
        }
    }
}
