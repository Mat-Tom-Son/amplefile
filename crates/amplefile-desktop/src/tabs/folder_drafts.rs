//! Folder composers have no transcript. Their private session follows a
//! single tab, even if two tabs are looking at the same Connected Folder.
use super::*;
use crate::{attachments::Draft, chat_drafts::Drafts};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::Component,
};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct FolderDraft {
    folder: String,
    path: Vec<u8>,
    conversation: String,
    draft: Draft,
}

impl FolderDraft {
    pub(super) fn belongs_to(&self, folder: &str) -> bool {
        self.folder == folder
    }

    fn nonempty(&self) -> bool {
        !self.draft.text.is_empty() || !self.draft.items.is_empty()
    }
}

impl Drafts {
    pub(super) fn restore_folders(&mut self, records: Vec<FolderDraft>) {
        for record in records {
            let path = PathBuf::from(OsString::from_vec(record.path));
            if !path.is_absolute()
                || record.folder.is_empty()
                || !amplefile_core::valid_chat_id(&record.conversation)
                || !record.conversation.starts_with("conversation-")
                || !record.draft.items.iter().all(|item| {
                    !item.is_empty()
                        && Path::new(item)
                            .components()
                            .all(|p| matches!(p, Component::Normal(_)))
                })
                || (record.draft.text.is_empty() && record.draft.items.is_empty())
            {
                continue;
            }
            let key = (record.folder.clone(), record.conversation.clone());
            if self.by_chat.contains_key(&key) {
                continue;
            }
            self.folder_ids
                .insert((record.folder, path), record.conversation);
            self.by_chat.insert(key, record.draft);
        }
    }

    pub(crate) fn folder_composer(
        &mut self,
        folder: &ConnectedFolder,
        path: &Path,
    ) -> Option<String> {
        let place = (folder.id.clone(), path.to_owned());
        let id = self.folder_ids.get(&place)?.clone();
        // Closing the window can race the first send. The Engine may have
        // accepted it after the last tab save. Never resurrect sent text.
        if folder
            .root
            .join(".amplefile/conversations")
            .join(format!("{id}.jsonl"))
            .try_exists()
            .unwrap_or(true)
        {
            self.folder_ids.remove(&place);
            self.by_chat.remove(&(folder.id.clone(), id));
            return None;
        }
        Some(id)
    }

    pub(crate) fn forget_folder_composer(&mut self, (scope, id): &(String, String)) -> bool {
        let before = self.folder_ids.len();
        self.folder_ids
            .retain(|(folder, _), value| folder != scope || value != id);
        self.folder_ids.len() != before
    }

    fn snapshot_folders(&self, active: Option<FolderDraft>) -> Vec<FolderDraft> {
        let mut records = Vec::new();
        for ((folder, path), id) in &self.folder_ids {
            if active
                .as_ref()
                .is_some_and(|a| a.folder == *folder && a.path == path.as_os_str().as_bytes())
            {
                continue;
            }
            if let Some(draft) = self.by_chat.get(&(folder.clone(), id.clone())) {
                records.push(FolderDraft {
                    folder: folder.clone(),
                    path: path.as_os_str().as_bytes().to_vec(),
                    conversation: id.clone(),
                    draft: draft.clone(),
                });
            }
        }
        records.extend(active.filter(FolderDraft::nonempty));
        records.sort_unstable_by(|a, b| (&a.folder, &a.path).cmp(&(&b.folder, &b.path)));
        records
    }
}

impl FileManager {
    pub(super) fn folder_drafts(&self, cx: &App) -> Vec<FolderDraft> {
        let active = self
            .nav
            .folder
            .as_ref()
            .filter(|_| {
                !self.agent
                    && self.chat.tab != chat::PanelTab::Chat
                    && self.chat.child.is_none()
                    && !self.chat.id.is_empty()
            })
            .map(|folder| FolderDraft {
                folder: folder.id.clone(),
                path: self.nav.path.as_os_str().as_bytes().to_vec(),
                conversation: self.chat.id.clone(),
                draft: Draft {
                    text: self.chat.input.read(cx).value().to_string(),
                    items: self.chat.refs.items.clone(),
                },
            });
        self.chat.drafts.snapshot_folders(active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use amplefile_core::Registry;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn saved(folder: &ConnectedFolder, text: &str) -> FolderDraft {
        FolderDraft {
            folder: folder.id.clone(),
            path: folder.root.as_os_str().as_bytes().to_vec(),
            conversation: format!("conversation-{}", uuid::Uuid::new_v4()),
            draft: Draft {
                text: text.into(),
                items: vec!["Roster.csv".into()],
            },
        }
    }

    #[test]
    fn a_folders_drafts_are_private_to_each_tab_and_keep_explicit_file_references()
    -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = temp.path().join("state");
        let root = temp.path().join("Field — 照片");
        fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        let mut window = SavedTabs {
            version: 1,
            ..Default::default()
        };
        let long = "🧭".repeat(270_000);
        for text in [long.as_str(), ""] {
            let mut tab = SavedTab::at(&root);
            tab.folder_drafts.push(saved(&folder, text));
            window.tabs.push(tab);
        }
        let path = state.join("native-window/tabs.json");
        preferences::write(&path, &window)?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o077, 0);
        assert!(preferences::read::<SavedTabs>(&path).is_err());
        let restored: SavedTabs = preferences::read_session(&path)?.unwrap();
        assert_eq!(restored.tabs.len(), 2);
        for (tab, expected) in restored.tabs.into_iter().zip([long.as_str(), ""]) {
            let mut drafts = Drafts::default();
            drafts.restore_folders(tab.folder_drafts);
            let mut other = folder.clone();
            other.id.push_str("-other");
            assert!(drafts.folder_composer(&other, &root).is_none());
            assert!(
                drafts
                    .folder_composer(&folder, &root.join("other"))
                    .is_none()
            );
            let id = drafts.folder_composer(&folder, &root).unwrap();
            let draft = &drafts.by_chat[&(folder.id.clone(), id)];
            assert_eq!(draft.text, expected);
            assert_eq!(draft.items, ["Roster.csv"]);
        }
        let link = temp.path().join("linked.json");
        symlink(&path, &link)?;
        assert!(preferences::read_session::<SavedTabs>(&link).is_err());
        Ok(())
    }

    #[test]
    fn cleared_sent_and_invalid_folder_drafts_do_not_reappear() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("Harbor");
        fs::create_dir(&root)?;
        let folder = Registry::connect(&temp.path().join("state"), &root)?;
        let message = saved(&folder, "first");
        let mut bad_path = saved(&folder, "other");
        bad_path.draft.items = vec!["../outside".into()];
        let mut bad_id = saved(&folder, "outside");
        bad_id.conversation = "conversation-../outside".into();
        let mut drafts = Drafts::default();
        drafts.restore_folders(vec![message.clone(), bad_path, bad_id]);
        assert_eq!(drafts.by_chat.len(), 1);
        assert_eq!(drafts.snapshot_folders(None).len(), 1);
        let mut edit = message.clone();
        edit.draft.text = "later".to_owned();
        let saved = drafts.snapshot_folders(Some(edit.clone()));
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].draft.text, "later");
        edit.draft = Draft::default();
        assert!(drafts.snapshot_folders(Some(edit)).is_empty());
        let transcripts = root.join(".amplefile/conversations");
        fs::create_dir_all(&transcripts)?;
        fs::write(
            transcripts.join(format!("{}.jsonl", message.conversation)),
            b"{}\n",
        )?;
        assert!(drafts.folder_composer(&folder, &root).is_none());
        assert!(drafts.snapshot_folders(None).is_empty());
        assert!(drafts.by_chat.is_empty());
        Ok(())
    }
}
