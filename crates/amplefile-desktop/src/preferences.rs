use crate::{
    FileManager,
    places::{Sort, ViewMode},
};
use amplefile_core::ConnectedFolder;
use gpui::Context;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    os::unix::{ffi::OsStrExt, fs::DirBuilderExt},
    path::{Path, PathBuf},
};

pub fn read<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    let mut reader = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut data = Vec::new();
    reader.by_ref().take(1_048_577).read_to_end(&mut data)?;
    if data.len() > 1_048_576 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Window preferences are too large.",
        ));
    }
    Ok(Some(serde_json::from_slice(&data)?))
}
pub fn write<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing preferences directory."))?;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(parent)?;
    let file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(file.as_file(), value)?;
    file.persist(path)?;
    Ok(())
}

#[derive(Copy, Clone, Serialize, Deserialize, Default)]
pub struct FolderView {
    pub mode: ViewMode,
    pub sort: Sort,
    pub descending: bool,
}
pub fn view_file(root: &Path, path: &Path, folder: Option<&ConnectedFolder>) -> PathBuf {
    let mut key = Sha256::new();
    if let Some(folder) = folder
        && let Ok(relative) = path.strip_prefix(&folder.root)
    {
        key.update(folder.id.as_bytes());
        key.update([0]);
        key.update(relative.as_os_str().as_bytes());
    } else {
        key.update(path.as_os_str().as_bytes());
    }
    root.join("native-window/views")
        .join(format!("{:x}.json", key.finalize()))
}
const VIEW_LIMIT: usize = 400;
const LAST_VIEW: &str = "native-window/last-folder-view.json";

pub(super) fn folder_view(
    state: &Path,
    path: &Path,
    folder: Option<&ConnectedFolder>,
) -> io::Result<FolderView> {
    if let Some(view) = read(&view_file(state, path, folder))? {
        return Ok(view);
    }
    Ok(read(&state.join(LAST_VIEW))?.unwrap_or_default())
}

fn record_view(
    state: &Path,
    path: &Path,
    folder: Option<&ConnectedFolder>,
    view: FolderView,
) -> io::Result<()> {
    let file = view_file(state, path, folder);
    write(&file, &view)?;
    write(&state.join(LAST_VIEW), &view)?;
    if let Some(dir) = file.parent() {
        prune_views(dir, &file)?;
    }
    Ok(())
}

fn prune_views(dir: &Path, newest: &Path) -> io::Result<()> {
    let mut views = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(stem) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
            continue;
        };
        if stem.len() == 64
            && stem.bytes().all(|byte| byte.is_ascii_hexdigit())
            && entry.file_type()?.is_file()
        {
            let path = entry.path();
            views.push((path == newest, entry.metadata()?.modified()?, path));
        }
    }
    if views.len() > VIEW_LIMIT {
        views.sort_unstable();
        let excess = views.len() - VIEW_LIMIT;
        for (_, _, path) in views.into_iter().take(excess) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

impl FileManager {
    pub fn save_view(&mut self, cx: &mut Context<Self>) {
        if self.special.is_some() {
            return;
        }
        let view = FolderView {
            mode: self.mode,
            sort: self.sort,
            descending: self.descending,
        };
        if let Err(e) = record_view(&self.state, &self.path, self.folder.as_ref(), view) {
            self.error = Some(e.to_string())
        }
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_folders_inherit_the_last_view_but_remember_explicit_choices() -> io::Result<()> {
        let state = tempfile::tempdir()?;
        let lab = Path::new("/Lab");
        let work = Path::new("/Work");
        let other = Path::new("/Other");
        let icons = FolderView {
            mode: ViewMode::Icons,
            sort: Sort::Size,
            descending: true,
        };
        record_view(state.path(), lab, None, icons)?;
        let inherited = folder_view(state.path(), work, None)?;
        assert!(
            inherited.mode == ViewMode::Icons
                && inherited.sort == Sort::Size
                && inherited.descending
        );
        record_view(state.path(), work, None, FolderView::default())?;
        assert!(folder_view(state.path(), lab, None)?.mode == ViewMode::Icons);
        assert!(folder_view(state.path(), other, None)?.mode == ViewMode::List);
        Ok(())
    }

    #[test]
    fn saving_a_view_prunes_an_oversized_legacy_directory() -> io::Result<()> {
        let state = tempfile::tempdir()?;
        let oldest = view_file(state.path(), Path::new("/oldest"), None);
        write(&oldest, &FolderView::default())?;
        let past = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1);
        fs::OpenOptions::new()
            .write(true)
            .open(&oldest)?
            .set_times(fs::FileTimes::new().set_modified(past))?;
        for index in 0..VIEW_LIMIT {
            let path = PathBuf::from(format!("/older-{index}"));
            write(
                &view_file(state.path(), &path, None),
                &FolderView::default(),
            )?;
        }
        let newest = Path::new("/newest");
        record_view(state.path(), newest, None, FolderView::default())?;
        assert!(!oldest.exists());
        assert!(view_file(state.path(), newest, None).exists());
        assert_eq!(
            fs::read_dir(state.path().join("native-window/views"))?.count(),
            VIEW_LIMIT
        );
        Ok(())
    }
}
