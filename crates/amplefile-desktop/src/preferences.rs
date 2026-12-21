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
    io::{self, Read, Write},
    os::unix::{ffi::OsStrExt, fs::DirBuilderExt},
    path::{Path, PathBuf},
    sync::Mutex,
};

pub fn read<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    let reader = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut data = Vec::new();
    reader.take(1_048_577).read_to_end(&mut data)?;
    if data.len() > 1_048_576 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Window preferences are too large.",
        ));
    }
    Ok(Some(serde_json::from_slice(&data)?))
}

/// User-authored drafts can be larger than a settings record. Stream the
/// private session from a regular file, preserving the small bound on
/// ordinary preferences and on all imported content.
pub fn read_session<T: DeserializeOwned>(path: &Path) -> io::Result<Option<T>> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = match rustix::fs::open(path, flags, Mode::empty()) {
        Ok(fd) => fs::File::from(fd),
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Expected a session file.",
        ));
    }
    Ok(Some(serde_json::from_reader(io::BufReader::new(file))?))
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
    {
        let mut writer = io::BufWriter::new(file.as_file());
        serde_json::to_writer(&mut writer, value)?;
        writer.flush()?;
    }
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
static VIEW_WRITES: Mutex<()> = Mutex::new(());
const LAST_VIEW: &str = "native-window/last-folder-view.json";

pub(super) fn folder_view(
    state: &Path,
    path: &Path,
    folder: Option<&ConnectedFolder>,
) -> io::Result<FolderView> {
    if let Some(view) = read(&view_file(state, path, folder))? {
        return Ok(view);
    }
    let last_view = read(&state.join(LAST_VIEW))?;
    if !amplefile_core::identity::RELEASED_LINUX {
        return Ok(last_view.unwrap_or_default());
    }
    let previous = |key| crate::appearance::legacy::value(state, key).ok().flatten();
    let key = match folder.and_then(|folder| {
        path.strip_prefix(&folder.root)
            .ok()
            .map(|rel| (folder, rel))
    }) {
        Some((folder, relative)) => {
            format!("connected-folder:{}\0{}", folder.id, relative.display())
        }
        None => format!("path:{}", path.display()),
    };
    let saved = crate::appearance::legacy::value_at(state, "folder-views", Some(&key))
        .ok()
        .flatten();
    if saved.is_none()
        && let Some(last_view) = last_view
    {
        return Ok(last_view);
    }
    let mode = saved
        .as_ref()
        .and_then(|value| value.get("view").cloned())
        .or_else(|| previous("folder-view"));
    let sort = saved
        .as_ref()
        .and_then(|value| value.get("sort").cloned())
        .or_else(|| previous("folder-sort"));
    Ok(FolderView {
        mode: if mode.as_ref().and_then(serde_json::Value::as_str) == Some("icons") {
            ViewMode::Icons
        } else {
            ViewMode::List
        },
        sort: match sort.as_ref().and_then(|value| value["key"].as_str()) {
            Some("modified") => Sort::Modified,
            Some("size") => Sort::Size,
            Some("kind") => Sort::Kind,
            _ => Sort::Name,
        },
        descending: sort.as_ref().and_then(|value| value["ascending"].as_bool()) == Some(false),
    })
}

fn record_view(
    state: &Path,
    path: &Path,
    folder: Option<&ConnectedFolder>,
    view: FolderView,
) -> io::Result<()> {
    let file = view_file(state, path, folder);
    let _write = VIEW_WRITES
        .lock()
        .map_err(|_| io::Error::other("Folder view lock failed"))?;
    write(&file, &view)?;
    write(&state.join(LAST_VIEW), &view)
}

struct ViewPruning(async_channel::Sender<PathBuf>);

impl gpui::Global for ViewPruning {}

impl ViewPruning {
    fn schedule(file: PathBuf, cx: &mut gpui::App) {
        if !cx.has_global::<Self>() {
            let (send, receive) = async_channel::bounded::<PathBuf>(1);
            cx.set_global(Self(send));
            cx.background_executor()
                .spawn(async move {
                    while let Ok(file) = receive.recv().await {
                        if let Some(dir) = file.parent()
                            && let Err(error) = prune_views(dir, &file)
                        {
                            eprintln!("Could not prune saved folder views: {error}");
                        }
                    }
                })
                .detach();
        }
        let _ = cx.global::<Self>().0.try_send(file);
    }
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
        for (_, modified, path) in views.into_iter().take(excess) {
            // A new save may have replaced a candidate since the directory scan.
            let _write = VIEW_WRITES
                .lock()
                .map_err(|_| io::Error::other("Folder view lock failed"))?;
            if fs::symlink_metadata(&path)
                .and_then(|entry| entry.modified())
                .ok()
                == Some(modified)
            {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

impl FileManager {
    pub fn save_view(&mut self, cx: &mut Context<Self>) {
        if self.nav.special.is_some() {
            return;
        }
        let view = FolderView {
            mode: self.browser.mode,
            sort: self.browser.sort,
            descending: self.browser.descending,
        };
        match record_view(&self.state, &self.nav.path, self.nav.folder.as_ref(), view) {
            Ok(()) => ViewPruning::schedule(
                view_file(&self.state, &self.nav.path, self.nav.folder.as_ref()),
                cx,
            ),
            Err(error) => self.chrome.error = Some(error.to_string()),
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
        let file = view_file(state.path(), newest, None);
        prune_views(&state.path().join("native-window/views"), &file)?;
        assert!(!oldest.exists());
        assert!(file.exists());
        assert_eq!(
            fs::read_dir(state.path().join("native-window/views"))?.count(),
            VIEW_LIMIT
        );
        Ok(())
    }
}
