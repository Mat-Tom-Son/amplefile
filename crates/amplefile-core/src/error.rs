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

#[derive(Debug)]
pub(crate) enum TransferProblem {
    UnknownStagingDirectory,
    UnexpectedStagedMaterial,
    UnknownRecoveryRecord,
    RecoveryOwnerChanged,
    RecoveryMaterialChanged,
    ReservedSourceMissing,
    StagedCopyChanged,
    RecoveryMaterialRetained,
    InvalidSourceParent,
    InvalidDestinationParent,
    ArchiveAcrossMount,
    RollbackItemChanged,
    SourcePartlyRemoved,
    StagedItemChanged,
    StagedCopyNeeded,
    StagedPlacementChanged,
    ReplacementChanged,
    ReplacementPartlyDeleted,
    UnknownTrashOutcome,
    DestinationChanging,
    DestinationCopyChanged,
    SourceOwnerChanged,
    InvalidPublishedParent,
    UndoDestinationOccupied,
    UndoDestinationChanged,
    WalkLimit,
    MissingTarget,
    InvalidDestinationName,
    MissingSource,
    InvalidSourceName,
    SelectionChanged,
    FolderEntryLimit,
    MountedSubtree,
    ParentChanged,
    MissingSelection,
    DestinationInsideSource,
    DuplicateSource,
    OverlappingSources,
    ReviewChanged,
    ArchiveMountedFolder,
}

impl fmt::Display for TransferProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnknownStagingDirectory => "Unrecognized transfer staging directory.",
            Self::UnexpectedStagedMaterial => "A staging directory has additional material.",
            Self::UnknownRecoveryRecord => "Unrecognized transfer recovery record.",
            Self::RecoveryOwnerChanged => {
                "A Connected Folder changed ownership during transfer recovery."
            }
            Self::RecoveryMaterialChanged => "The staged material changed and was preserved.",
            Self::ReservedSourceMissing => "The reserved source folder is missing.",
            Self::StagedCopyChanged => "The staged copy changed.",
            Self::RecoveryMaterialRetained => {
                "The complete staged material was retained for recovery."
            }
            Self::InvalidSourceParent => "Invalid transfer source parent.",
            Self::InvalidDestinationParent => "Invalid transfer destination parent.",
            Self::ArchiveAcrossMount => "The archive cannot be placed across a mount.",
            Self::RollbackItemChanged => "A staged item changed during rollback.",
            Self::SourcePartlyRemoved => "The staged copy preserves a partly removed source.",
            Self::StagedItemChanged => "The staged item changed.",
            Self::StagedCopyNeeded => "The staged copy is still needed.",
            Self::StagedPlacementChanged => "A staged item changed before it could be placed.",
            Self::ReplacementChanged => "The item being replaced changed during staging.",
            Self::ReplacementPartlyDeleted => {
                "The prior item was only partly moved to Recently Deleted."
            }
            Self::UnknownTrashOutcome => "The system Trash returned an unknown disposal outcome.",
            Self::DestinationChanging => "The destination kept changing.",
            Self::DestinationCopyChanged => {
                "The destination copy changed. The original stays where it was."
            }
            Self::SourceOwnerChanged => "The source Connected Folder changed.",
            Self::InvalidPublishedParent => "Invalid published item parent.",
            Self::UndoDestinationOccupied => "The original location is occupied.",
            Self::UndoDestinationChanged => "The moved item or its destination changed.",
            Self::WalkLimit => "The transfer exceeds the folder walk limit.",
            Self::MissingTarget => "Choose a target folder.",
            Self::InvalidDestinationName => "Invalid destination name.",
            Self::MissingSource => "Choose a source.",
            Self::InvalidSourceName => "Invalid transfer source filename.",
            Self::SelectionChanged => "A selected item changed. Review the transfer again.",
            Self::FolderEntryLimit => "Too many entries to count in this folder.",
            Self::MountedSubtree => "A mounted subtree cannot be merged or replaced.",
            Self::ParentChanged => "The transfer's parent folder changed.",
            Self::MissingSelection => "Choose items to copy or move.",
            Self::DestinationInsideSource => "Choose a destination outside the source.",
            Self::DuplicateSource => "Select each source only once.",
            Self::OverlappingSources => "Select a folder or its contents, not both.",
            Self::ReviewChanged => {
                "The selected files or destination changed. Review the transfer again."
            }
            Self::ArchiveMountedFolder => "A mounted folder prevents safe archive placement.",
        })
    }
}

impl std::error::Error for TransferProblem {}

impl TransferProblem {
    fn kind(&self) -> io::ErrorKind {
        io::ErrorKind::InvalidData
    }
}

impl From<TransferProblem> for io::Error {
    fn from(error: TransferProblem) -> Self {
        Self::new(error.kind(), error)
    }
}

impl From<TransferProblem> for CoreError {
    fn from(error: TransferProblem) -> Self {
        Self::with_kind(error.kind(), error)
    }
}

#[derive(Debug)]
pub(crate) enum SearchRefreshProblem {
    EnableBeforeIndex,
    MissingState,
    Paused,
    PausedDuringRefresh,
    MissingIndex,
    ChatChanged,
    MissingPath,
    Stopped,
}

impl fmt::Display for SearchRefreshProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EnableBeforeIndex => "Enable Smart Search before indexing this Connected Folder.",
            Self::MissingState => "Missing Smart Search state.",
            Self::Paused | Self::PausedDuringRefresh => "Smart Search is paused.",
            Self::MissingIndex => "Missing Smart Search index.",
            Self::ChatChanged => "Chat changed during indexing. Retry the refresh.",
            Self::MissingPath => "Missing Smart Search path.",
            Self::Stopped => "Indexing stopped.",
        })
    }
}

impl std::error::Error for SearchRefreshProblem {}

impl SearchRefreshProblem {
    fn kind(&self) -> io::ErrorKind {
        match self {
            Self::Stopped | Self::PausedDuringRefresh => io::ErrorKind::Interrupted,
            _ => io::ErrorKind::InvalidData,
        }
    }
}

impl From<SearchRefreshProblem> for io::Error {
    fn from(error: SearchRefreshProblem) -> Self {
        Self::new(error.kind(), error)
    }
}

impl From<SearchRefreshProblem> for CoreError {
    fn from(error: SearchRefreshProblem) -> Self {
        Self::with_kind(error.kind(), error)
    }
}

mod history;
pub(crate) use history::HistoryProblem;

#[derive(Debug)]
pub(crate) enum EntryProblem {
    NameLength(usize),
    NameNotAllowed,
    NameReservedByWindows,
    ImageNameOccupied(std::path::PathBuf),
    CopyStorage(io::Error),
    UnrecordedCopy(CoreError),
    RolledBackCopyChanged(io::Error),
    RolledBackEditPreserved(io::Error),
    StagedMaterialPreserved {
        source: CoreError,
        path: std::path::PathBuf,
    },
    OriginalPreserved {
        partly_removed: bool,
        note: Option<String>,
    },
}

impl fmt::Display for EntryProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NameLength(length) => write!(
                f,
                "A name can be at most 240 characters long, and this one has {length}. Choose a shorter name."
            ),
            Self::NameNotAllowed => f.write_str("File name is not allowed."),
            Self::NameReservedByWindows => f.write_str("File name is reserved by Windows."),
            Self::ImageNameOccupied(path) => write!(
                f,
                "{} already exists. Choose a new image file name.",
                path.display()
            ),
            Self::CopyStorage(error) => f.write_str(match error.kind() {
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
                    "A file or folder couldn’t be reached during the copy. Check that the items are still in place and the source and destination drives are connected."
                }
                io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                    "There isn’t enough space to finish copying. Free up space on the destination drive or choose another folder."
                }
                io::ErrorKind::ReadOnlyFilesystem => {
                    "The destination is read-only. Choose a folder you can write to."
                }
                _ => "AmpleFile couldn’t finish copying. Check that the source and destination drives are connected and working.",
            }),
            Self::UnrecordedCopy(source) => write!(
                f,
                "{source} AmpleFile couldn’t save a cleanup record. A hidden partial copy may still take up space on the destination drive."
            ),
            Self::RolledBackCopyChanged(error) => write!(
                f,
                "{error}. A copied item changed before rollback and was preserved."
            ),
            Self::RolledBackEditPreserved(error) => write!(
                f,
                "{error}. A concurrent edit was preserved during rollback."
            ),
            Self::StagedMaterialPreserved { source, path } => write!(
                f,
                "{source}. The staged material was preserved at {}.",
                path.display()
            ),
            Self::OriginalPreserved {
                partly_removed,
                note,
            } => {
                let removal = if *partly_removed {
                    "was partly removed"
                } else {
                    "was retained"
                };
                write!(
                    f,
                    "The destination copy was preserved. The original {removal}. {}",
                    note.as_deref().unwrap_or_default()
                )
            }
        }
    }
}

impl std::error::Error for EntryProblem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CopyStorage(error)
            | Self::RolledBackCopyChanged(error)
            | Self::RolledBackEditPreserved(error) => Some(error),
            Self::UnrecordedCopy(source) | Self::StagedMaterialPreserved { source, .. } => {
                Some(source)
            }
            _ => None,
        }
    }
}

impl From<EntryProblem> for CoreError {
    fn from(problem: EntryProblem) -> Self {
        match problem {
            EntryProblem::CopyStorage(ref error) => Self::with_kind(error.kind(), problem),
            EntryProblem::UnrecordedCopy(ref source) => Self::with_kind(source.kind(), problem),
            EntryProblem::NameLength(_)
            | EntryProblem::NameNotAllowed
            | EntryProblem::NameReservedByWindows
            | EntryProblem::ImageNameOccupied(_) => Self::InvalidData(Box::new(problem)),
            _ => Self::Failure(Box::new(problem)),
        }
    }
}

impl From<EntryProblem> for io::Error {
    fn from(problem: EntryProblem) -> Self {
        CoreError::from(problem).into()
    }
}
