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
impl FileManager {
    pub fn save_view(&mut self, cx: &mut Context<Self>) {
        if self.special.is_some() {
            return;
        }
        let file = view_file(&self.state, &self.path, self.folder.as_ref());
        let view = FolderView {
            mode: self.mode,
            sort: self.sort,
            descending: self.descending,
        };
        if let Err(e) = write(&file, &view) {
            self.error = Some(e.to_string())
        }
        cx.notify()
    }
}
