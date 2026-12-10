amplefile_core::backend_error!(PlatformError, Core(amplefile_core::CoreError));

pub type PlatformResult<T> = Result<T, PlatformError>;

impl From<rustix::io::Errno> for PlatformError {
    fn from(error: rustix::io::Errno) -> Self {
        Self::Io(error.into())
    }
}

impl From<std::ffi::NulError> for PlatformError {
    fn from(error: std::ffi::NulError) -> Self {
        Self::Io(error.into())
    }
}

#[cfg(target_os = "linux")]
impl From<serde_json::Error> for PlatformError {
    fn from(error: serde_json::Error) -> Self {
        Self::Io(error.into())
    }
}

#[cfg(target_os = "linux")]
impl From<tempfile::PersistError> for PlatformError {
    fn from(error: tempfile::PersistError) -> Self {
        Self::Io(error.error)
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
pub(crate) enum LauncherProblem {
    RequiresLauncher(String),
    MissingTerminal(String),
    UnavailableFile,
    Open {
        name: String,
        source: Option<Box<dyn std::error::Error + Send + Sync>>,
    },
}

#[cfg(target_os = "linux")]
impl std::fmt::Display for LauncherProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RequiresLauncher(name) => write!(
                f,
                "{name} can only be started by the desktop's launcher (gio)."
            ),
            Self::MissingTerminal(name) => write!(
                f,
                "{name} runs in a terminal, and no terminal launcher (gio or xdg-terminal-exec) is available."
            ),
            Self::UnavailableFile => f.write_str("Choose a file that is still available."),
            Self::Open { name, source } => {
                write!(f, "Couldn't open with {name}.")?;
                if let Some(source) = source {
                    write!(f, " {source}")?;
                }
                Ok(())
            }
        }
    }
}

#[cfg(target_os = "linux")]
impl std::error::Error for LauncherProblem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Open { source, .. } => source.as_deref().map(|source| source as _),
            _ => None,
        }
    }
}

#[cfg(target_os = "linux")]
impl From<LauncherProblem> for PlatformError {
    fn from(problem: LauncherProblem) -> Self {
        Self::Failure(Box::new(problem))
    }
}
