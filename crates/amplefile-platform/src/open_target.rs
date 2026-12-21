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

/// One Finder or file-manager handoff opens at most eight windows. A second
/// file in the same folder keeps the first file's selection.
#[derive(Default)]
pub struct OpenFolders {
    seen: HashSet<PathBuf>,
}

impl OpenFolders {
    pub fn is_full(&self) -> bool {
        self.seen.len() == MAX_OPEN_WINDOWS
    }

    pub fn accept(&mut self, target: &OpenTarget) -> bool {
        !self.is_full() && self.seen.insert(target.folder.clone())
    }
}

impl OpenTarget {
    pub fn grouped(paths: impl IntoIterator<Item = impl AsRef<Path>>, reveal: bool) -> Vec<Self> {
        let mut folders = OpenFolders::default();
        paths
            .into_iter()
            .filter_map(|path| Self::resolve(path.as_ref(), reveal))
            .filter(|target| folders.accept(target))
            .take(MAX_OPEN_WINDOWS)
            .collect()
    }

    pub fn resolve(path: &Path, reveal: bool) -> Option<Self> {
        let real = amplefile_core::resolve_content_path(path).ok()?;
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

#[cfg(all(test, target_os = "macos"))]
#[test]
fn finder_groups_both_data_volume_names_and_selects_the_usual_file() -> std::io::Result<()> {
    let folder = tempfile::tempdir_in("/private/tmp")?;
    let file = folder.path().join("Select me.txt");
    fs::write(&file, [])?;
    let alias = Path::new("/System/Volumes/Data").join(file.strip_prefix("/").unwrap());
    let target = OpenTarget::resolve(&alias, false).expect("Data path is a valid Finder target");
    assert_eq!(target.selected.as_ref(), Some(&file));
    let targets = OpenTarget::grouped([alias, file.clone()], false);
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].folder, folder.path());
    assert_eq!(targets[0].selected.as_ref(), Some(&file));
    Ok(())
}
