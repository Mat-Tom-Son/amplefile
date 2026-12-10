use std::{fmt, io};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FolderSelectionError {
    AmbiguousName,
    Missing,
}

impl fmt::Display for FolderSelectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::AmbiguousName => {
                "Several Connected Folders have that name. Use an id or an absolute path."
            }
            Self::Missing => "Connected Folder not found.",
        })
    }
}

impl std::error::Error for FolderSelectionError {}

impl From<FolderSelectionError> for io::Error {
    fn from(error: FolderSelectionError) -> Self {
        let kind = match error {
            FolderSelectionError::AmbiguousName => io::ErrorKind::InvalidData,
            FolderSelectionError::Missing => io::ErrorKind::NotFound,
        };
        Self::new(kind, error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SearchQueryError {
    Empty,
    TooLong,
    Budget { maximum: usize },
}

impl fmt::Display for SearchQueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("Enter something to search for."),
            Self::TooLong => f.write_str("Search text is too long."),
            Self::Budget { maximum } => {
                write!(f, "Search page budget must be between 1 and {maximum}.")
            }
        }
    }
}

impl std::error::Error for SearchQueryError {}

impl From<SearchQueryError> for io::Error {
    fn from(error: SearchQueryError) -> Self {
        Self::new(io::ErrorKind::InvalidData, error)
    }
}

crate::backend_error!(CoreError);

pub type CoreResult<T> = Result<T, CoreError>;

impl From<rustix::io::Errno> for CoreError {
    fn from(error: rustix::io::Errno) -> Self {
        Self::Io(error.into())
    }
}

impl From<std::ffi::NulError> for CoreError {
    fn from(error: std::ffi::NulError) -> Self {
        Self::Io(error.into())
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Io(error.into())
    }
}

impl From<zip::result::ZipError> for CoreError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Io(error.into())
    }
}

impl From<FolderSelectionError> for CoreError {
    fn from(error: FolderSelectionError) -> Self {
        match error {
            FolderSelectionError::AmbiguousName => Self::InvalidData(Box::new(error)),
            FolderSelectionError::Missing => Self::Missing(Box::new(error)),
        }
    }
}

impl From<SearchQueryError> for CoreError {
    fn from(error: SearchQueryError) -> Self {
        Self::InvalidData(Box::new(error))
    }
}

#[derive(Debug)]
pub(crate) struct StagedItemError {
    pub(crate) source: CoreError,
    pub(crate) path: std::path::PathBuf,
}

impl fmt::Display for StagedItemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}. Staged item: {}.", self.source, self.path.display())
    }
}

impl std::error::Error for StagedItemError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

impl From<StagedItemError> for CoreError {
    fn from(error: StagedItemError) -> Self {
        Self::Failure(Box::new(error))
    }
}
