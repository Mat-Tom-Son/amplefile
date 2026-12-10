//! Publish a previous journal generation in the profile directory.

use std::{fs, path::Path};

pub enum JournalRotation {
    /// Move the closed journal aside and sync its directory before reopening.
    Move,
    /// Keep the live journal readable until the caller publishes its replacement.
    RetainLive,
}

/// Replace the previous generation. The owner serializes rotation with appends.
/// A caller retaining the live journal syncs the directory after publishing
/// the replacement, which also commits the previous generation's name.
pub fn rotate_journal(
    live: &Path,
    previous: &Path,
    mode: JournalRotation,
) -> crate::CoreResult<()> {
    match mode {
        JournalRotation::Move => {
            fs::rename(live, previous)?;
            if let Some(parent) = live.parent() {
                fs::File::open(parent)?.sync_all()?;
            }
        }
        JournalRotation::RetainLive => {
            let directory = previous.parent().unwrap_or_else(|| Path::new("."));
            let staging = tempfile::tempdir_in(directory)?;
            let staged = staging.path().join("previous");
            fs::hard_link(live, &staged)?;
            fs::rename(staged, previous)?;
        }
    }
    Ok(())
}
