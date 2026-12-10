use std::{fmt, io};

#[derive(Debug)]
pub(crate) enum RequestError {
    Missing,
    RecordedResultId,
    NativeOwner,
    ResultIdentity,
    MissingJournal,
    RetainedIdentity,
    MissingRetention,
    TransactionNeedsRecovery,
    ContinuationUnavailable,
    RecordedJobId,
    MissingProfile,
    WorkerTask,
    TaskNoLongerRunning,
    JobInAnotherChat,
    AnswerLimit,
    QuestionClosed,
    NoNativeContinuation,
    HandoffPrompt,
    HandoffDestination,
    HandoffReceiptConflict,
    HandoffPending,
    HandoffDestinationBusy,
    HandoffFileScope,
    ResultFileOrdinary,
    ResultFilePath,
    ResultFileRegular,
    ResultFilePinChanged,
    RequestStopped,
    HandoffRequired,
    TaskAlreadyFinished,
    DuplicateTask,
    CompactionTask,
    UnknownSurface,
    ParentTaskStopped,
    WorkerToAgent,
    AlreadyDelivered,
    ChildResultsChanged,
    QuestionAlreadyClosed,
    RequestClosed,
    QuestionAlreadyAnswered,
    UnknownRespondent,
    EmptyQuestion,
    EmptyChoice,
    MultilineChoice,
    DuplicateChoice,
    CyclicAncestry,

    ResultObject,
    ResultEnvelope,
    ResultSummary,
    ResultSummaryLimit,
    ResultDataLimit,
    ChecklistText,
    ChecklistItem,
    ChecklistSize,
    JobState,
    ResultFiles,
    ResultFileOwner,
    ResultFolderChanged,
    ResultFileRelative,
    ResultFileOutside,
    Draining,
    RecordedOutcome,

    DamagedField(&'static str),
    ProviderBudget(Option<f64>),
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NativeOwner => f.write_str("Invalid native request owner."),
            Self::ResultIdentity => f.write_str("Invalid result identity."),
            Self::MissingJournal => f.write_str("Missing request journal folder."),
            Self::RetainedIdentity => f.write_str("Invalid retained request identity."),
            Self::MissingRetention => f.write_str("Missing request retention folder."),
            Self::TransactionNeedsRecovery => f.write_str("A request transaction needs recovery."),
            Self::ContinuationUnavailable => f.write_str("This work cannot continue here. Open the Chat for its current state."),
            Self::RecordedResultId => f.write_str("Invalid recorded result id."),
            Self::RecordedJobId => f.write_str("Invalid job id in request record."),
            Self::MissingProfile => f.write_str("Missing request profile folder."),
            Self::WorkerTask => f.write_str("This task belongs to a Worker."),
            Self::TaskNoLongerRunning => f.write_str("The task is no longer running."),
            Self::JobInAnotherChat => f.write_str("The job belongs to another Chat."),
            Self::AnswerLimit => f.write_str("An answer must fit within the 4 MiB limit in Settings → Automations → Limits."),
            Self::QuestionClosed => f.write_str("This question already closed."),
            Self::NoNativeContinuation => f.write_str("This older task does not have a native continuation."),
            Self::HandoffPrompt => f.write_str("Provide a handoff message of up to 1 MiB."),
            Self::HandoffDestination => f.write_str("Invalid destination Chat."),
            Self::HandoffReceiptConflict => f.write_str("This request id belongs to another handoff."),
            Self::HandoffPending => f.write_str("This handoff was accepted. Check its receipt before starting another."),
            Self::HandoffDestinationBusy => f.write_str("The destination Chat is already working."),
            Self::HandoffFileScope => f.write_str("Select files from the sending Connected Folder for another Connected Folder."),
            Self::ResultFileOrdinary => f.write_str("Choose an ordinary file inside this Connected Folder."),
            Self::ResultFilePath => f.write_str("A result file needs a relative path."),
            Self::ResultFileRegular => f.write_str("A result file must be a regular file."),
            Self::ResultFilePinChanged => f.write_str("The result file changed."),
            Self::RequestStopped => f.write_str("The calling request has stopped."),
            Self::HandoffRequired => f.write_str("This Chat has not handed work to the selected Chat."),
            Self::TaskAlreadyFinished => f.write_str("This task has already finished."),
            Self::DuplicateTask => f.write_str("An existing request already owns this task."),
            Self::CompactionTask => f.write_str("Compaction has a separate kernel task."),
            Self::UnknownSurface => f.write_str("Unknown request surface."),
            Self::ParentTaskStopped => f.write_str("The parent task is no longer running."),
            Self::WorkerToAgent => f.write_str("A Worker cannot transfer its private Chat to the AmpleFile Agent."),
            Self::AlreadyDelivered => f.write_str("This child result was already delivered."),
            Self::ChildResultsChanged => f.write_str("The child results changed."),
            Self::QuestionAlreadyClosed => f.write_str("This question has already closed."),
            Self::RequestClosed => f.write_str("This request has closed."),
            Self::QuestionAlreadyAnswered => f.write_str("This question already has an answer."),
            Self::UnknownRespondent => f.write_str("This task has no such respondent."),
            Self::EmptyQuestion => f.write_str("A question cannot be empty."),
            Self::EmptyChoice => f.write_str("A question choice cannot be empty."),
            Self::MultilineChoice => f.write_str("A question choice must be one line."),
            Self::DuplicateChoice => f.write_str("A question offers the same choice twice."),
            Self::CyclicAncestry => f.write_str("Cyclic request ancestry."),
            Self::ResultObject => f.write_str("A result envelope must be an object."),
            Self::ResultEnvelope => f.write_str("Invalid result envelope."),
            Self::ResultSummary => f.write_str("A result needs a summary."),
            Self::ChecklistText => f.write_str("A checklist item must fit in 2 KiB."),
            Self::ChecklistItem => f.write_str("Invalid checklist item."),
            Self::ChecklistSize => f.write_str("A checklist has at most 200 items."),
            Self::JobState => f.write_str("Invalid job state."),
            Self::ResultFiles => f.write_str("Result files must be a list."),
            Self::ResultFileOwner => f.write_str("A file result needs its owning Connected Folder."),
            Self::ResultFolderChanged => f.write_str("The Connected Folder registration has changed."),
            Self::ResultFileRelative => f.write_str("Choose a relative result file."),
            Self::ResultFileOutside => f.write_str("The result belongs to another Connected Folder."),
            Self::Draining => f.write_str("This task is already draining."),
            Self::RecordedOutcome => f.write_str("Unknown recorded turn outcome."),
            Self::ResultSummaryLimit => write!(f, "A result summary may be at most {} KB of text. Settings → Automations → Limits shows this number.", crate::limits::SUMMARY_BYTES / 1024),
            Self::ResultDataLimit => write!(f, "Result details may be at most {} KB of JSON. Settings → Automations → Limits shows this number.", crate::limits::RESULT_DATA_BYTES / 1024),
            Self::Missing => f.write_str("The requested work was not found."),
            Self::DamagedField(key) => write!(f, "Damaged request field {key}."),
            Self::ProviderBudget(Some(cap)) => write!(
                f,
                "This request exceeded its ${cap} provider budget in Settings → Automations → Limits."
            ),
            Self::ProviderBudget(None) => f.write_str(
                "This request exceeded its recorded provider budget in Settings → Automations → Limits."
            ),
        }
    }
}

impl std::error::Error for RequestError {}

impl RequestError {
    fn kind(&self) -> io::ErrorKind {
        match self {
            RequestError::Missing => io::ErrorKind::NotFound,
            RequestError::DamagedField(_) | RequestError::RecordedOutcome => {
                io::ErrorKind::InvalidData
            }
            RequestError::ProviderBudget(_)
            | RequestError::ResultSummaryLimit
            | RequestError::ResultDataLimit => io::ErrorKind::InvalidInput,
            _ => io::ErrorKind::InvalidInput,
        }
    }
}

impl From<RequestError> for io::Error {
    fn from(error: RequestError) -> Self {
        Self::new(error.kind(), error)
    }
}

amplefile_core::backend_error!(EngineError, Core(amplefile_core::CoreError));

pub type EngineResult<T> = Result<T, EngineError>;

impl From<RequestError> for EngineError {
    fn from(error: RequestError) -> Self {
        let kind = error.kind();
        Self::with_kind(kind, error)
    }
}

impl From<rustix::io::Errno> for EngineError {
    fn from(error: rustix::io::Errno) -> Self {
        Self::Io(error.into())
    }
}

impl From<std::ffi::NulError> for EngineError {
    fn from(error: std::ffi::NulError) -> Self {
        Self::Io(error.into())
    }
}

impl From<serde_json::Error> for EngineError {
    fn from(error: serde_json::Error) -> Self {
        Self::Io(error.into())
    }
}

impl From<tempfile::PersistError> for EngineError {
    fn from(error: tempfile::PersistError) -> Self {
        Self::Io(error.error)
    }
}

#[derive(Debug)]
pub(crate) enum EngineFailure {
    AcquireState(std::fs::TryLockError),
    DownloadCodex(Box<ureq::Error>),
}

impl fmt::Display for EngineFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AcquireState(error) => {
                write!(f, "Cannot acquire the Engine state directory: {error}")
            }
            Self::DownloadCodex(error) => write!(f, "Codex download failed: {error}"),
        }
    }
}

impl std::error::Error for EngineFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self {
            Self::AcquireState(error) => error,
            Self::DownloadCodex(error) => error.as_ref(),
        })
    }
}

impl From<EngineFailure> for EngineError {
    fn from(error: EngineFailure) -> Self {
        Self::Failure(Box::new(error))
    }
}
