//! Go to Folder and New Connected Folder share the window's entry field.
use super::*;
use amplefile_host::{HostClient, ManagementAct, Surface};
use std::io;

struct Destination {
    folder: PathBuf,
    selected: Option<PathBuf>,
}
fn locate(base: &Path, input: &str) -> io::Result<Destination> {
    let value = input.trim();
    if value.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Enter a folder or file path.",
        ));
    }
    let path = if value == "~" || value.starts_with("~/") {
        let home = env::var_os("HOME")
            .ok_or_else(|| io::Error::other("The home folder is unavailable."))?;
        PathBuf::from(home).join(value.trim_start_matches('~').trim_start_matches('/'))
    } else {
        base.join(value)
    };
    if path.is_dir() {
        return Ok(Destination {
            folder: path.canonicalize()?,
            selected: None,
        });
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Choose a file or folder."))?
        .canonicalize()?;
    std::fs::symlink_metadata(&path)?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("Invalid filename."))?;
    Ok(Destination {
        selected: Some(parent.join(name)),
        folder: parent,
    })
}
impl FileManager {
    pub(super) fn resolve_entry(
        &mut self,
        value: String,
        create: bool,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.clone();
        let base = self.path.clone();
        let revision = self.revision;
        self.edits.busy = true;
        let work = cx.background_executor().spawn(async move {
            if create {
                let response = HostClient::launch(&state)?.management(
                    Uuid::new_v4(),
                    ManagementAct::CreateFolder { name: value },
                    Surface::MainWindow,
                )?;
                let path = response["connectedFolder"]["connectedFolderRoot"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("The created Connected Folder has no path."))?;
                Ok(Destination {
                    folder: PathBuf::from(path),
                    selected: None,
                })
            } else {
                locate(&base, &value)
            }
        });
        cx.spawn_in(w, async move |view, w| {
            let result = work.await;
            let _ = view.update_in(w, |v, w, cx| {
                v.edits.busy = false;
                if v.revision != revision {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(target) => {
                        v.edits.action = None;
                        v.focus.focus(w);
                        if target.folder == v.path && !v.recents {
                            if let Some(index) = target
                                .selected
                                .and_then(|p| v.entries.iter().position(|e| e.path == p))
                            {
                                v.select(index, false, false, w, cx);
                            }
                        } else {
                            v.go(target.folder, w, cx);
                            v.reveal_on_load = target.selected;
                        }
                    }
                    Err(e) => v.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
}
