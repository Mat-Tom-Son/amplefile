//! Group sibling entries as one interactive file change.
use super::*;

impl Server {
    pub(super) fn group_selection(
        &self,
        receipt: uuid::Uuid,
        reg: &Registry,
        paths: &[PathBuf],
    ) -> crate::HostResult<Value> {
        let entries = selection(paths)?;
        let parent = entries[0]
            .path
            .parent()
            .ok_or_else(|| invalid("Select items inside a folder."))?;
        let name = "New Folder With Items";
        let path = parent.join(name);
        let owner = self.window_scope(reg, &path, false)?;
        for (written, entry) in paths.iter().zip(&entries) {
            if entry.path.parent() != Some(parent) {
                return Err(invalid("Select items from the same folder.").into());
            }
            self.check_written_path(reg, written, &entry.path, true)?;
            if reg.context(&entry.path).map(|f| &f.id) != owner.map(|f| &f.id) {
                return Err(denied(
                    "Select siblings in the same Connected Folder or ordinary folder.",
                )
                .into());
            }
        }

        // window_action holds the work fence. Keep the Automation reservation
        // through both creation and placement, so a refusal leaves no effect.
        if let Some(folder) = owner {
            return self
                .automations
                .while_folder_idle(&folder.id, || {
                    self.assert_settled(folder)?;
                    self.place_group(receipt, paths, &entries, &path, Some(folder))
                        .map_err(Into::into)
                })
                .map_err(crate::HostError::from);
        }
        self.place_group(receipt, paths, &entries, &path, None)
    }

    fn place_group(
        &self,
        receipt: uuid::Uuid,
        paths: &[PathBuf],
        entries: &[Entry],
        path: &Path,
        owner: Option<&ConnectedFolder>,
    ) -> crate::HostResult<Value> {
        // The release creates this name exclusively before moving any row.
        let checkpoint = if let Some(folder) = owner {
            let result = amplefile_core::create_entry(
                &self.root,
                folder,
                relative(folder, path)?,
                EntryKind::Folder,
            )?;
            Some(result.safety_checkpoint_id)
        } else {
            let parent = path.parent().ok_or_else(|| invalid("Choose a folder."))?;
            let name = path
                .file_name()
                .ok_or_else(|| invalid("Choose a folder name."))?;
            amplefile_platform::create(parent, name, true)?;
            None
        };

        let destination = Entry::open(path)?;
        let placed = (|| {
            for entry in entries {
                entry.check()?;
            }
            let review = amplefile_core::review_transfer(&self.root, paths, path, true)?;
            if !review.conflicts.is_empty() {
                return Err(denied("The new folder is no longer empty."));
            }
            destination.check()?;
            for entry in entries {
                entry.check()?;
            }
            self.execute_reviewed_transfer(receipt, &review, &Default::default(), None)
                .map_err(Into::into)
        })();
        // A failed transfer still leaves a created folder and can leave moved
        // items. Keep those effects together in the receipt and the inverse.
        let mut result = placed.unwrap_or_else(|error: io::Error| {
            json!({"partial":true,"failed":{"path":path,"error":error.to_string()}})
        });
        if result["copiedInstead"] == true {
            result["partial"] = json!(true);
            result["failed"] =
                json!({"path":path,"error":"Items were copied and the originals remain in place."});
        }
        result["path"] = json!(path);
        result["folderIdentity"] = json!(destination.identity());
        result["creationCheckpointId"] = json!(checkpoint);
        Ok(result)
    }
}
