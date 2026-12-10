//! History refusals and recoverable placement failures.
use crate::CoreError;
use std::{fmt, io, path::PathBuf};

#[derive(Debug)]
pub(crate) enum HistoryProblem {
    MissingHandoffCheckpoint(String),
    IncompleteHandoff {
        phase: &'static str,
        count: usize,
        first: String,
    },
    CrossFolderRestore(PathBuf),
    RestoreFileOverFolder(String),
    UndoSourceMissing(String),
    RestoreCoverage(Vec<String>),
    SourceRemovalUnverified(Option<String>),
    UndoSourceChanged(String),
    WorkerChangesOverwritten(String),
    WorkerChangesOnlineOnly(String),
    RestoreRollback {
        source: io::Error,
        rollback: CoreError,
        staging: PathBuf,
    },
    PurgeUnverified(PathBuf),
}

impl fmt::Display for HistoryProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingHandoffCheckpoint(id) => write!(
                f,
                "Checkpoint {id} is missing from the source Connected Folder's History, so the created files cannot be resolved."
            ),
            Self::IncompleteHandoff {
                phase,
                count,
                first,
            } => write!(
                f,
                "The {phase} checkpoint skipped {count} file(s) matching this handoff (first: {first}), so the created files cannot be proven complete. Check that path in History or select the source paths explicitly."
            ),
            Self::CrossFolderRestore(path) => write!(
                f,
                "Restore refused: {} belongs to or contains another registered Connected Folder. No files were changed.",
                path.display()
            ),
            Self::RestoreFileOverFolder(path) => {
                write!(f, "Cannot restore file over folder: {path}")
            }
            Self::UndoSourceMissing(path) => {
                write!(f, "Cannot undo move because {path} no longer exists.")
            }
            Self::RestoreCoverage(paths) => write!(
                f,
                "Restore refused: current content cannot be recovered: {}. No files were changed.",
                paths.join(", ")
            ),
            Self::SourceRemovalUnverified(note) => write!(
                f,
                "The copy is in place. A complete source removal could not be verified. {}",
                note.as_deref().unwrap_or_default()
            ),
            Self::UndoSourceChanged(path) => write!(f, "{path} changed again before undo."),
            Self::WorkerChangesOverwritten(paths) => write!(
                f,
                "Everything the Worker changed has changed again since, so nothing was undone: {paths}."
            ),
            Self::WorkerChangesOnlineOnly(paths) => write!(
                f,
                "History holds no earlier version of what the Worker changed, because it was online-only when the turn began, so nothing was undone: {paths}."
            ),
            Self::RestoreRollback {
                source,
                rollback,
                staging,
            } => write!(
                f,
                "{source}. Rollback needs attention: {rollback}. Original files were retained in {}.",
                staging.display()
            ),
            Self::PurgeUnverified(path) => write!(
                f,
                "AmpleFile could not look through everything in this item, so it will not erase it. Open its folder to handle it yourself: {}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for HistoryProblem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::RestoreRollback { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<HistoryProblem> for CoreError {
    fn from(problem: HistoryProblem) -> Self {
        let kind = match problem {
            HistoryProblem::SourceRemovalUnverified(_)
            | HistoryProblem::UndoSourceChanged(_)
            | HistoryProblem::RestoreRollback { .. } => io::ErrorKind::Other,
            HistoryProblem::PurgeUnverified(_) => io::ErrorKind::WouldBlock,
            _ => io::ErrorKind::InvalidData,
        };
        Self::with_kind(kind, problem)
    }
}

impl From<HistoryProblem> for io::Error {
    fn from(problem: HistoryProblem) -> Self {
        CoreError::from(problem).into()
    }
}
