use std::{fmt, io};

#[derive(Debug)]
pub(crate) enum RequestError {
    Missing,
    DamagedField(&'static str),
    ProviderBudget(Option<f64>),
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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

impl From<RequestError> for io::Error {
    fn from(error: RequestError) -> Self {
        let kind = match error {
            RequestError::Missing => io::ErrorKind::NotFound,
            RequestError::DamagedField(_) => io::ErrorKind::InvalidData,
            RequestError::ProviderBudget(_) => io::ErrorKind::InvalidInput,
        };
        Self::new(kind, error)
    }
}

amplefile_core::backend_error!(EngineError, Core(amplefile_core::CoreError));

pub type EngineResult<T> = Result<T, EngineError>;

impl From<RequestError> for EngineError {
    fn from(error: RequestError) -> Self {
        match error {
            RequestError::Missing => Self::Missing(Box::new(error)),
            RequestError::DamagedField(_) => Self::InvalidData(Box::new(error)),
            RequestError::ProviderBudget(_) => Self::Refused(Box::new(error)),
        }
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
