use crate::{FileManager, dialog::FileDialog};
use amplefile_core::{ConnectedFolder, EntryKind, FileEntry};
use amplefile_host::WindowAction;
use gpui::{Context, Window};
use gpui_component::button::ButtonVariant;
use std::path::{Path, PathBuf};

struct Confirmation {
    title: String,
    label: String,
    body: &'static str,
}

impl FileManager {
    pub(crate) fn request_trash(
        &mut self,
        mut paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.browser.name_editor.busy || crate::dialog::active(window, cx) {
            return;
        }
        paths.retain(|path| {
            !self
                .sidebar
                .folders
                .iter()
                .any(|folder| folder.root == *path)
        });
        if crate::file_actions::selection_parent(self.nav.special, &paths).is_none() {
            return;
        }
        let action = WindowAction::Trash {
            paths: paths.clone(),
        };
        let Some(question) = confirmation(&paths, &self.sidebar.folders, &self.browser.entries)
        else {
            self.window_action(action, window, cx);
            return;
        };
        let owner = cx.weak_entity();
        FileDialog::message(question.title, question.body)
            .confirm(question.label, ButtonVariant::Danger, move |window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    view.window_action(action.clone(), window, cx)
                });
                true
            })
            .show(window, cx);
    }
}

fn confirmation(
    paths: &[PathBuf],
    folders: &[ConnectedFolder],
    entries: &[FileEntry],
) -> Option<Confirmation> {
    let mut directories = 0;
    let mut needs_confirmation = false;
    for path in paths {
        if is_directory(path, entries) {
            directories += 1;
            needs_confirmation |= folders.iter().any(|folder| path.starts_with(&folder.root));
        }
    }
    if !needs_confirmation {
        return None;
    }
    if let [path] = paths {
        let name = path.file_name()?.to_string_lossy();
        return Some(Confirmation {
            title: format!("Delete {name}?"),
            label: "Delete Folder".into(),
            body: "Everything in it goes to History, or to Recently Deleted if History cannot keep a copy. You can bring it back for 30 days.",
        });
    }
    let kind = if directories == paths.len() {
        "Folders"
    } else {
        "Items"
    };
    let label = format!("Delete {} {kind}", paths.len());
    Some(Confirmation {
        title: format!("{label}?"),
        label,
        body: "Everything in them goes to History, or to Recently Deleted if History cannot keep a copy. You can bring them back for 30 days.",
    })
}

fn is_directory(path: &Path, entries: &[FileEntry]) -> bool {
    entries.iter().find(|entry| entry.path == path).map_or_else(
        || std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir()),
        |entry| entry.kind == EntryKind::Folder,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use amplefile_core::Registry;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn confirms_connected_directories_and_leaves_plain_folders_and_symlinks_alone() {
        let temp = tempfile::tempdir().unwrap();
        let connected = temp.path().join("Connected");
        let directory = connected.join("Projects");
        let spare = connected.join("Spare");
        let plain = temp.path().join("Plain");
        for path in [&directory, &spare, &plain] {
            fs::create_dir_all(path).unwrap();
        }
        let folder = Registry::connect(&temp.path().join("profile"), &connected).unwrap();
        let folders = [folder];
        let link = connected.join("Shortcut");
        symlink(&directory, &link).unwrap();
        assert!(confirmation(&[plain, link.clone()], &folders, &[]).is_none());
        let one = confirmation(std::slice::from_ref(&directory), &folders, &[]).unwrap();
        assert_eq!(one.title, "Delete Projects?");
        assert_eq!(one.label, "Delete Folder");
        assert_eq!(
            one.body,
            "Everything in it goes to History, or to Recently Deleted if History cannot keep a copy. You can bring it back for 30 days."
        );
        let mixed = confirmation(&[directory.clone(), link], &folders, &[]).unwrap();
        assert_eq!(mixed.title, "Delete 2 Items?");
        assert_eq!(mixed.label, "Delete 2 Items");
        assert_eq!(
            mixed.body,
            "Everything in them goes to History, or to Recently Deleted if History cannot keep a copy. You can bring them back for 30 days."
        );
        let all = confirmation(&[directory, spare], &folders, &[]).unwrap();
        assert_eq!(all.label, "Delete 2 Folders");
    }
}
