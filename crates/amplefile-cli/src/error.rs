use std::{fmt, io};
use uuid::Uuid;

pub(crate) type CliResult<T> = Result<T, CliError>;

#[derive(Debug)]
pub(crate) enum CliError {
    Usage(String),
    UsageWithHint(String),
    Argument(ArgumentProblem),
    InvalidTransportTimeout,
    AppClosed,
    UnrecognizedTaskStatus,
    WaitTimeout { group: &'static str, seconds: u64 },
    Source(io::Error),
    Core(amplefile_core::CoreError),
    Engine(amplefile_engine::EngineError),
    Host(amplefile_host::HostError),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => f.write_str(message),
            Self::UsageWithHint(message) => {
                write!(f, "{message}{}", amplefile_core::identity::USAGE_HINT)
            }
            Self::Argument(problem) => problem.fmt(f),
            Self::InvalidTransportTimeout => {
                f.write_str("AMPLEFILE_CLI_TIMEOUT_MS must be an integer of at least 100.")
            }
            Self::AppClosed => f.write_str(
                "Open AmpleFile to run this command. Act commands need the AmpleFile app running.",
            ),
            Self::UnrecognizedTaskStatus => f.write_str("Unrecognized task status."),
            Self::WaitTimeout { group, seconds } => write!(
                f,
                "{group} wait timed out after {seconds}s. Run the same wait again to keep following the work."
            ),
            Self::Source(error) => error.fmt(f),
            Self::Core(error) => error.fmt(f),
            Self::Engine(error) => error.fmt(f),
            Self::Host(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for CliError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Source(error) => Some(error),
            Self::Core(error) => Some(error),
            Self::Engine(error) => Some(error),
            Self::Host(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for CliError {
    fn from(error: io::Error) -> Self {
        Self::Source(error)
    }
}

impl From<serde_json::Error> for CliError {
    fn from(error: serde_json::Error) -> Self {
        Self::Source(error.into())
    }
}

impl From<amplefile_core::CoreError> for CliError {
    fn from(error: amplefile_core::CoreError) -> Self {
        Self::Core(error)
    }
}

impl From<amplefile_engine::EngineError> for CliError {
    fn from(error: amplefile_engine::EngineError) -> Self {
        Self::Engine(error)
    }
}

impl From<amplefile_host::HostError> for CliError {
    fn from(error: amplefile_host::HostError) -> Self {
        Self::Host(error)
    }
}

impl CliError {
    pub(crate) fn failure(&self) -> CommandFailure {
        match self {
            Self::Usage(_)
            | Self::UsageWithHint(_)
            | Self::Argument(_)
            | Self::InvalidTransportTimeout => CommandFailure::Usage,
            Self::AppClosed => CommandFailure::Unavailable,
            Self::UnrecognizedTaskStatus => CommandFailure::Protocol,
            Self::WaitTimeout { .. } => CommandFailure::Timeout,
            Self::Source(error) => CommandFailure::from_kind(error.kind(), error.get_ref()),
            Self::Core(error) => CommandFailure::from_kind(error.kind(), error.get_ref()),
            Self::Engine(error) => CommandFailure::from_kind(error.kind(), error.get_ref()),
            Self::Host(error) => CommandFailure::from_kind(error.kind(), error.get_ref()),
        }
    }

    pub(crate) fn receipt(&self) -> Option<Uuid> {
        let cause = match self {
            Self::Source(error) => error.get_ref(),
            Self::Host(error) => error.get_ref(),
            _ => None,
        };
        cause
            .and_then(|cause| cause.downcast_ref::<amplefile_host::ReceiptError>())
            .map(|error| error.receipt_id)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CommandFailure {
    Usage,
    Missing,
    Denied,
    Conflict,
    Unavailable,
    Timeout,
    TransportTimeout,
    Protocol,
    Failure,
}

impl CommandFailure {
    fn from_kind(
        kind: io::ErrorKind,
        cause: Option<&(dyn std::error::Error + Send + Sync + 'static)>,
    ) -> Self {
        if cause.is_some_and(|error| error.is::<amplefile_host::CliTransportTimeout>()) {
            return Self::TransportTimeout;
        }
        match kind {
            io::ErrorKind::InvalidInput => Self::Usage,
            io::ErrorKind::NotFound => Self::Missing,
            io::ErrorKind::PermissionDenied => Self::Denied,
            io::ErrorKind::AlreadyExists | io::ErrorKind::WouldBlock => Self::Conflict,
            io::ErrorKind::NotConnected | io::ErrorKind::ConnectionRefused => Self::Unavailable,
            io::ErrorKind::TimedOut => Self::Timeout,
            io::ErrorKind::InvalidData => Self::Protocol,
            _ => Self::Failure,
        }
    }
}

impl CommandFailure {
    pub(crate) fn output(self) -> (&'static str, u8) {
        match self {
            Self::Usage => ("usage", 2),
            Self::Missing => ("notFound", 3),
            Self::Denied => ("permissionDenied", 4),
            Self::Conflict => ("conflict", 5),
            Self::Unavailable => ("unavailable", 6),
            Self::Timeout => ("timeout", 7),
            Self::TransportTimeout => ("timeout", 124),
            Self::Protocol => ("protocolError", 8),
            Self::Failure => ("failure", 1),
        }
    }
}

#[derive(Debug)]
pub(crate) enum ArgumentProblem {
    ParentTaskUnavailable(&'static str),
    RolePurpose,
    RoleEntryCount(&'static str),
    RoleEntryText(&'static str),
    RoleMissing,
    AbsoluteFolder,
    MissingConnectedFolder,
    ConflictingRequestIds,
    OptionWithoutValue(String),
    UnknownOption(String),
    UnknownCommand(String),
    DuplicateOption(String),
    InvalidValue(String),
    InvalidArguments(String),
    RequiredOptions(String),
    Required(String),
    OptionUnavailable { option: String, command: String },
    ConflictingOptions { first: String, second: String },
}

impl fmt::Display for ArgumentProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use ArgumentProblem::*;
        match self {
            ParentTaskUnavailable(command) => return write!(f, "--parent-task cannot be used with '{}'.", command.replace('.', " ")),
            RolePurpose => return f.write_str("--purpose must be at most 280 characters and one line."),
            RoleEntryCount(flag) => return write!(f, "{flag} can be given at most 8 times."),
            RoleEntryText(flag) => return write!(f, "{flag} entries must each be at most 140 characters and one line."),
            RoleMissing => return f.write_str("Provide at least one of --purpose <text>, --ask-for <text>, --produces <text>, --accepts <text>. Use 'connected-folders role clear' to remove the Role."),
            AbsoluteFolder => return f.write_str("Provide an absolute folder path."),
            MissingConnectedFolder => return f.write_str("Provide --connected-folder."),
            ConflictingRequestIds => f.write_str("--id must differ from --request-id.")?,
            OptionWithoutValue(flag) => write!(f, "{flag} requires a value.")?,
            UnknownOption(flag) => write!(f, "Unknown option: {flag}")?,
            UnknownCommand(command) => write!(f, "Unknown command: {command}")?,
            DuplicateOption(flag) => write!(f, "{flag} may be provided only once.")?,
            InvalidValue(flag) => write!(f, "{flag} has an invalid value.")?,
            InvalidArguments(command) => write!(f, "Invalid arguments for '{command}'.")?,
            RequiredOptions(command) => write!(f, "Provide the required options for '{command}'.")?,
            Required(label) => write!(f, "Provide {label}.")?,
            OptionUnavailable { option, command } => write!(f, "{option} cannot be used with '{command}'.")?,
            ConflictingOptions { first, second } => write!(f, "Use either {first} or {second}, not both.")?,
        }
        f.write_str(amplefile_core::identity::USAGE_HINT)
    }
}

impl From<ArgumentProblem> for CliError {
    fn from(problem: ArgumentProblem) -> Self {
        Self::Argument(problem)
    }
}
