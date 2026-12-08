use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

const MAX_OPEN_WINDOWS: usize = 8;

/// The folder and optional selection for an item the desktop has been asked to open.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenTarget {
    pub folder: PathBuf,
    pub selected: Option<PathBuf>,
}

impl OpenTarget {
    /// Each folder gets one window and keeps the first target's selection.
    pub fn grouped(paths: impl IntoIterator<Item = impl AsRef<Path>>, reveal: bool) -> Vec<Self> {
        let mut folders = HashSet::new();
        paths
            .into_iter()
            .filter_map(|path| Self::resolve(path.as_ref(), reveal))
            .filter(|target| folders.insert(target.folder.clone()))
            .take(MAX_OPEN_WINDOWS)
            .collect()
    }

    pub fn resolve(path: &Path, reveal: bool) -> Option<Self> {
        let real = path.canonicalize().ok()?;
        if real
            .components()
            .any(|part| matches!(part.as_os_str().to_str(), Some(".amplefile" | ".pi")))
        {
            return None;
        }
        let info = real.metadata().ok()?;
        let open_folder = info.is_dir() && (!reveal || real.parent().is_none());
        let target = if open_folder {
            Self {
                folder: real,
                selected: None,
            }
        } else if info.is_dir() || info.is_file() {
            Self {
                folder: real.parent()?.to_owned(),
                selected: Some(real),
            }
        } else {
            return None;
        };
        fs::read_dir(&target.folder).ok()?;
        Some(target)
    }
}
