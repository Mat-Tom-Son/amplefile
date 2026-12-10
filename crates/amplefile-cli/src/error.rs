use std::{fmt, io};
use uuid::Uuid;

pub(crate) type CliResult<T> = Result<T, CliError>;

#[derive(Debug)]
pub(crate) enum CliError {
    Usage(String),
    UsageWithHint(String),
    InvalidTransportTimeout,
    AppClosed,
    UnrecognizedTaskStatus,
    WaitTimeout { group: &'static str, seconds: u64 },
    Source(io::Error),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) => f.write_str(message),
            Self::UsageWithHint(message) => {
                write!(f, "{message}{}", amplefile_core::identity::USAGE_HINT)
            }
            Self::InvalidTransportTimeout => f.write_str(
                "AMPLEFILE_CLI_TIMEOUT_MS must be an integer of at least 100.",
            ),
            Self::AppClosed => f.write_str(
                "Open AmpleFile to run this command. Act commands need the AmpleFile app running.",
            ),
            Self::UnrecognizedTaskStatus => f.write_str("Unrecognized task status."),
            Self::WaitTimeout { group, seconds } => write!(
                f,
                "{group} wait timed out after {seconds}s. Run the same wait again to keep following the work."
            ),
            Self::Source(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for CliError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Source(error) => Some(error),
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

impl CliError {
    pub(crate) fn failure(&self) -> CommandFailure {
        match self {
            Self::Usage(_) | Self::UsageWithHint(_) | Self::InvalidTransportTimeout => {
                CommandFailure::Usage
            }
            Self::AppClosed => CommandFailure::Unavailable,
            Self::UnrecognizedTaskStatus => CommandFailure::Protocol,
            Self::WaitTimeout { .. } => CommandFailure::Timeout,
            Self::Source(error) => error.into(),
        }
    }

    pub(crate) fn receipt(&self) -> Option<Uuid> {
        let Self::Source(error) = self else { return None };
        error
            .get_ref()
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

impl From<&io::Error> for CommandFailure {
    fn from(error: &io::Error) -> Self {
        if error
            .get_ref()
            .is_some_and(|error| error.is::<amplefile_host::CliTransportTimeout>())
        {
            return Self::TransportTimeout;
        }
        match error.kind() {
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

