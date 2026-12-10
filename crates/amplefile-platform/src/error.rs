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

use std::{fmt, io};

#[derive(Debug)]
pub(crate) enum DriveProblem {
    Unavailable,
    TimedOut,
    OutputUnavailable,
    ListingTooLarge,
    MountDenied,
    EjectDenied(String),
    #[cfg(target_os = "linux")]
    Changed,
    #[cfg(target_os = "linux")]
    StillMounted,
    #[cfg(target_os = "linux")]
    InvalidListing,
    #[cfg(target_os = "linux")]
    NoEjectTool,
    #[cfg(target_os = "linux")]
    SharedFilesystem(String),
    #[cfg(target_os = "linux")]
    UDisksUnavailable(String),
    #[cfg(target_os = "linux")]
    Eject {
        name: String,
        source: io::Error,
    },
    #[cfg(target_os = "linux")]
    InUse {
        name: String,
        peers: Vec<String>,
        source: io::Error,
    },
}

impl DriveProblem {
    fn kind(&self) -> io::ErrorKind {
        match self {
            Self::Unavailable => io::ErrorKind::NotFound,
            Self::TimedOut => io::ErrorKind::TimedOut,
            Self::ListingTooLarge => io::ErrorKind::InvalidData,
            Self::MountDenied | Self::EjectDenied(_) => io::ErrorKind::PermissionDenied,
            #[cfg(target_os = "linux")]
            Self::NoEjectTool => io::ErrorKind::NotFound,
            #[cfg(target_os = "linux")]
            Self::Eject { source, .. } => source.kind(),
            #[cfg(target_os = "linux")]
            Self::InUse { .. } => io::ErrorKind::WouldBlock,
            _ => io::ErrorKind::Other,
        }
    }
}

impl fmt::Display for DriveProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("The selected drive is no longer available."),
            Self::TimedOut => f.write_str("Drive operation timed out."),
            Self::OutputUnavailable => f.write_str("Drive output unavailable."),
            Self::ListingTooLarge => f.write_str("Drive list is too large."),
            Self::MountDenied => f.write_str("This drive cannot be mounted."),
            Self::EjectDenied(name) => write!(f, "“{name}” can’t be ejected."),
            #[cfg(target_os = "linux")]
            Self::Changed => f.write_str("The drive changed. Try Eject again."),
            #[cfg(target_os = "linux")]
            Self::StillMounted => f.write_str("The disk still has mounted filesystems."),
            #[cfg(target_os = "linux")]
            Self::InvalidListing => f.write_str("Invalid drive listing."),
            #[cfg(target_os = "linux")]
            Self::NoEjectTool => f.write_str("AmpleFile can’t eject drives here: neither gio nor udisksctl is installed. Eject it from your file manager instead."),
            #[cfg(target_os = "linux")]
            Self::SharedFilesystem(name) => write!(f, "“{name}” couldn’t be ejected because it shares a filesystem with another disk."),
            #[cfg(target_os = "linux")]
            Self::UDisksUnavailable(name) => write!(f, "“{name}” couldn’t be ejected: UDisks is unavailable."),
            #[cfg(target_os = "linux")]
            Self::Eject { name, source } => write!(f, "“{name}” couldn’t be ejected: {source}"),
            #[cfg(target_os = "linux")]
            Self::InUse { name, peers, .. } => {
                let Some((last, preceding)) = peers.split_last() else {
                    return write!(f, "“{name}” is in use. Close the files and apps using it, then try again.");
                };
                write!(f, "“{name}” or another drive on its disk (")?;
                match preceding {
                    [] => f.write_str(last)?,
                    [first] => write!(f, "{first} and {last}")?,
                    _ => write!(f, "{}, and {last}", preceding.join(", "))?,
                }
                f.write_str(") is in use. Close the files and apps using them, then try again.")
            }
        }
    }
}

impl std::error::Error for DriveProblem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Eject { source, .. } | Self::InUse { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<DriveProblem> for io::Error {
    fn from(problem: DriveProblem) -> Self {
        Self::new(problem.kind(), problem)
    }
}

impl From<DriveProblem> for PlatformError {
    fn from(problem: DriveProblem) -> Self {
        Self::with_kind(problem.kind(), problem)
    }
}

#[derive(Debug)]
pub(crate) enum TerminalProblem {
    ChooseFolder,
    FolderChanged,
    Launch(io::Error),
}

impl fmt::Display for TerminalProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ChooseFolder => "Choose a folder to open in a terminal.",
            Self::FolderChanged => "That folder changed. Try opening it in a terminal again.",
            #[cfg(target_os = "macos")]
            Self::Launch(_) => "AmpleFile couldn’t open Terminal.",
            #[cfg(not(target_os = "macos"))]
            Self::Launch(_) => "AmpleFile couldn’t open a terminal.",
        })
    }
}

impl std::error::Error for TerminalProblem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Launch(source) => Some(source),
            _ => None,
        }
    }
}

impl From<TerminalProblem> for PlatformError {
    fn from(problem: TerminalProblem) -> Self {
        Self::Failure(Box::new(problem))
    }
}
