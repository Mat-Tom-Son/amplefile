//! Resolve Go to Folder destinations and reveal an explicitly requested file.
use super::*;
use amplefile_host::{HostClient, ManagementAct, Surface};
use std::io;

const COMPLETION_LIMIT: usize = 12;

pub(super) struct Destination {
    pub(super) folder: PathBuf,
    pub(super) selected: Option<PathBuf>,
}
fn expanded(base: &Path, value: &str) -> io::Result<PathBuf> {
    if value == "~" || value.starts_with("~/") {
        let home = env::var_os("HOME")
            .ok_or_else(|| io::Error::other("The home folder is unavailable."))?;
        Ok(PathBuf::from(home).join(value.strip_prefix("~/").unwrap_or("")))
    } else {
        Ok(base.join(value))
    }
}
pub(super) fn locate(base: &Path, input: &str) -> io::Result<Destination> {
    let input = input.trim();
    if input.is_empty() {
        return Err(io::Error::other("Enter a folder or file path."));
    }
    let path = expanded(base, input)?;
    if amplefile_core::is_reserved_path(&path)
        || path
            .canonicalize()
            .is_ok_and(|p| amplefile_core::is_reserved_path(&p))
    {
        return Err(io::Error::other(
            "This path contains hidden AmpleFile or Pi data.",
        ));
    }
    if path.is_dir() {
        return Ok(Destination {
            folder: amplefile_core::resolve_content_path(&path)?,
            selected: None,
        });
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Choose a file or folder."))?;
    let parent = amplefile_core::resolve_content_path(parent)?;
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
    pub(super) fn arrive_at_path(
        &mut self,
        target: Destination,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(w);
        if target.folder == self.nav.path && self.nav.special.is_none() {
            if self.search.has_query {
                self.search.close(w, cx);
            }
            if self.nav.loading {
                self.nav.reveal_on_load = target.selected;
            } else if let Some(index) = target
                .selected
                .and_then(|path| self.browser.entries.index(&path))
            {
                self.select(index, false, false, w, cx);
            }
        } else {
            self.go(target.folder, w, cx);
            self.nav.reveal_on_load = target.selected;
        }
    }
    pub(super) fn create_named_folder(
        &mut self,
        form: gpui::EntityId,
        value: String,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.clone();
        let revision = self.nav.load_revision;
        self.browser.name_editor.busy = true;
        let work = cx.background_executor().spawn(async move {
            let response = HostClient::launch(&state)?.management(
                Uuid::new_v4(),
                ManagementAct::CreateFolder { name: value },
                Surface::MainWindow,
            )?;
            let path = response["connectedFolder"]["connectedFolderRoot"]
                .as_str()
                .ok_or_else(|| io::Error::other("The created Connected Folder has no path."))?;
            Ok::<_, io::Error>(Destination {
                folder: PathBuf::from(path),
                selected: None,
            })
        });
        cx.spawn_in(w, async move |view, w| {
            let result = work.await;
            let _ = view.update_in(w, |v, w, cx| {
                v.browser.name_editor.busy = false;
                if v.nav.load_revision != revision {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(target) => {
                        v.finish_name(form, w, cx);
                        v.arrive_at_path(target, w, cx);
                    }
                    Err(e) => {
                        v.name_error(form, e.to_string(), cx);
                        crate::dialog::refresh(w, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
}

pub(super) struct Completion {
    pub path: PathBuf,
    pub folder: bool,
}
pub(super) fn complete(base: &Path, value: &str, show_hidden: bool) -> Vec<Completion> {
    let text = value.trim_start();
    if text.is_empty() {
        return vec![];
    }
    let Ok(full) = expanded(base, text) else {
        return vec![];
    };
    let (parent, prefix) = if text.ends_with('/') || text == "~" {
        (full.as_path(), String::new())
    } else {
        (
            full.parent().unwrap_or(base),
            full.file_name()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
        )
    };
    let Ok(parent) = amplefile_core::resolve_content_path(parent) else {
        return vec![];
    };
    let Ok(entries) = std::fs::read_dir(&parent) else {
        return vec![];
    };
    // Keep a single page in the release order, folders first and then by name.
    let collation = places::collator();
    let mut page: Vec<(String, Completion)> = Vec::with_capacity(COMPLETION_LIMIT);
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let label = name.to_string_lossy();
        if !label.to_lowercase().starts_with(&prefix)
            || !amplefile_core::entry_visible(
                &parent,
                &name,
                show_hidden || prefix.starts_with('.'),
            )
        {
            continue;
        }
        let file_type = entry.file_type();
        if file_type.as_ref().is_ok_and(|t| t.is_symlink())
            && path
                .canonicalize()
                .is_ok_and(|p| amplefile_core::is_reserved_path(&p))
        {
            continue;
        }
        let folder = file_type.as_ref().map_or_else(
            |_| path.is_dir(),
            |kind| kind.is_dir() || (kind.is_symlink() && path.is_dir()),
        );
        let index = page.partition_point(|(name, item)| {
            folder
                .cmp(&item.folder)
                .then_with(|| collation.compare(name, &label))
                .is_le()
        });
        if index < COMPLETION_LIMIT {
            if page.len() == COMPLETION_LIMIT {
                page.pop();
            }
            page.insert(index, (label.into_owned(), Completion { path, folder }));
        }
    }
    page.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[cfg(target_os = "macos")]
    #[test]
    fn go_to_folder_uses_the_usual_parent_without_following_a_file_link() -> io::Result<()> {
        let folder = tempfile::tempdir_in("/private/tmp")?;
        fs::write(folder.path().join("Original"), [])?;
        let link = folder.path().join("Link");
        std::os::unix::fs::symlink("Original", &link)?;
        let alias =
            Path::new("/System/Volumes/Data").join(folder.path().strip_prefix("/").unwrap());
        let target = locate(&alias, "Link")?;
        assert_eq!(target.folder, folder.path());
        assert_eq!(target.selected.as_ref(), Some(&link));
        assert_eq!(complete(&alias, "Li", false)[0].path, link);
        Ok(())
    }

    #[test]
    fn relative_file_opens_its_parent_and_matches_stay_bounded() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("notes");
        fs::create_dir(&dir).unwrap();
        for i in 0..18 {
            fs::write(dir.join(format!("Report-{i:02}")), []).unwrap();
        }
        let rows = complete(root.path(), "notes/rep", false);
        assert_eq!(rows.len(), 12);
        assert_eq!(rows[0].path.file_name().unwrap(), "Report-00");
        assert_eq!(rows[11].path.file_name().unwrap(), "Report-11");
        let selected = locate(root.path(), "notes/Report-11").unwrap();
        assert_eq!(selected.folder, dir.canonicalize().unwrap());
        assert_eq!(selected.selected, Some(selected.folder.join("Report-11")));
        assert!(locate(root.path(), "notes/missing").is_err());
    }

    #[test]
    fn completions_and_opening_exclude_portable_state_and_its_aliases() {
        use std::os::unix::fs::symlink;
        let root = tempfile::tempdir().unwrap();
        let reserved = root.path().join(".amplefile");
        fs::create_dir(&reserved).unwrap();
        fs::write(reserved.join("private"), []).unwrap();
        symlink(&reserved, root.path().join("alias")).unwrap();
        fs::write(root.path().join(".visible-on-request"), []).unwrap();
        assert!(complete(root.path(), "./", false).is_empty());
        let explicit = complete(root.path(), "./.v", false);
        assert_eq!(explicit.len(), 1);
        assert_eq!(explicit[0].path.file_name().unwrap(), ".visible-on-request");
        assert!(complete(root.path(), "alias/", true).is_empty());
        for prefix in [".amplefile", "alias", "alias/private"] {
            assert!(locate(root.path(), prefix).is_err());
        }
    }

    #[test]
    fn completions_list_folders_first_and_sort_numbers_naturally() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("Draft 1.txt"), []).unwrap();
        fs::create_dir(root.path().join("Draft 10")).unwrap();
        fs::create_dir(root.path().join("Draft 2")).unwrap();

        let rows = complete(root.path(), "draft", false);
        let names: Vec<_> = rows
            .iter()
            .map(|item| item.path.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(names, ["Draft 2", "Draft 10", "Draft 1.txt"]);
    }
}
