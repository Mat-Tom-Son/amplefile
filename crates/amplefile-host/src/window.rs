//! Interactive file-manager actions. Sources and destinations retain their own
//! Connected Folder ownership independently of which tab happens to be frontmost.
use crate::Server;
use amplefile_core::{ConnectedFolder, EntryKind, Registry};
use amplefile_platform::{Entry, system_trash};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub enum WindowAction {
    SetSmartSearchMaster {
        enabled: bool,
    },
    ConfigureSmartSearch {
        folder: String,
        mode: Option<amplefile_core::SmartSearchMode>,
        pictures: Option<bool>,
    },
    WorkerChanges {
        folder: String,
    },
    UndoWorkerChanges {
        folder: String,
        before: String,
        after: String,
    },
    Compress {
        paths: Vec<PathBuf>,
    },
    ReviewExtract {
        path: PathBuf,
    },
    Extract {
        path: PathBuf,
        token: String,
        policy: Value,
    },
    StopOperation {
        operation: uuid::Uuid,
    },
    DeleteTrashItems {
        ids: Vec<String>,
    },
    Create {
        parent: PathBuf,
        name: String,
        directory: bool,
    },
    Rename {
        path: PathBuf,
        name: String,
    },
    ReviewTransfer {
        sources: Vec<PathBuf>,
        destination: PathBuf,
        cut: bool,
    },
    ResolveTransfer {
        sources: Vec<PathBuf>,
        destination: PathBuf,
        cut: bool,
        token: String,
        policy: Value,
    },
    Paste {
        sources: Vec<PathBuf>,
        destination: PathBuf,
        cut: bool,
    },
    Trash {
        paths: Vec<PathBuf>,
    },
    ListTrash,
    PutBack {
        id: String,
    },
}
impl WindowAction {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::SetSmartSearchMaster { .. } => "search.settings",
            Self::ConfigureSmartSearch { .. } => "search.configure",
            Self::WorkerChanges { .. } => "history.worker-changes",
            Self::UndoWorkerChanges { .. } => "history.undo-worker-changes",
            Self::Compress { .. } => "files.compress",
            Self::ReviewExtract { .. } => "files.review-extract",
            Self::Extract { .. } => "files.extract",
            Self::StopOperation { .. } => "files.stop-operation",
            Self::Create {
                directory: true, ..
            } => "files.mkdir",
            Self::Create {
                directory: false, ..
            } => "files.create",
            Self::Rename { .. } => "files.rename",
            Self::ReviewTransfer { .. } => "files.review-transfer",
            Self::ResolveTransfer { cut: true, .. } | Self::Paste { cut: true, .. } => "files.move",
            Self::ResolveTransfer { cut: false, .. } | Self::Paste { cut: false, .. } => {
                "files.copy"
            }
            Self::Trash { .. } => "files.trash",
            Self::ListTrash => "trash.list",
            Self::DeleteTrashItems { .. } => "trash.delete-immediately",
            Self::PutBack { .. } => "trash.put-back",
        }
    }
}
fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}
fn denied(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, msg)
}
fn relative<'a>(folder: &ConnectedFolder, path: &'a Path) -> io::Result<&'a Path> {
    path.strip_prefix(&folder.root)
        .map_err(|_| denied("The item is outside this Connected Folder."))
}
fn selection(paths: &[PathBuf]) -> io::Result<Vec<Entry>> {
    if paths.is_empty() {
        return Err(invalid("Select at least one item."));
    }
    let entries = paths
        .iter()
        .map(|p| Entry::open(p))
        .collect::<io::Result<Vec<_>>>()?;
    for (i, entry) in entries.iter().enumerate() {
        if entries
            .iter()
            .enumerate()
            .any(|(n, e)| i != n && entry.path.starts_with(&e.path))
        {
            return Err(invalid(
                "Select each item once, or select its containing folder.",
            ));
        }
    }
    Ok(entries)
}
impl Server {
    fn window_scope<'a>(
        &self,
        reg: &'a Registry,
        path: &Path,
        children: bool,
    ) -> io::Result<Option<&'a ConnectedFolder>> {
        if amplefile_core::is_reserved_path(path) {
            return Err(denied("This path contains AmpleFile metadata."));
        }
        match reg.context(path) {
            None => {
                amplefile_core::assert_plain_path(&self.root, path, children)?;
                Ok(None)
            }
            Some(folder) => {
                if children && reg.folders().iter().any(|f| f.root.starts_with(path)) {
                    return Err(denied(
                        "A Connected Folder occupies this path. Disconnect it before moving its folder.",
                    ));
                }
                if amplefile_core::read_identity(&folder.root)?.is_none_or(|v| v.id != folder.id) {
                    return Err(denied("This Connected Folder changed."));
                }
                Ok(Some(folder))
            }
        }
    }
    fn check_written_path(
        &self,
        reg: &Registry,
        written: &Path,
        resolved: &Path,
        children: bool,
    ) -> io::Result<()> {
        let written_owner = self.window_scope(reg, written, children)?.map(|f| &f.id);
        let resolved_owner = self.window_scope(reg, resolved, children)?.map(|f| &f.id);
        if written_owner != resolved_owner {
            return Err(denied(
                "The path crosses a Connected Folder boundary. Open its actual location to work with this item.",
            ));
        }
        Ok(())
    }
    fn apply_transfer(
        &self,
        receipt: uuid::Uuid,
        registry: &Registry,
        review: &amplefile_core::TransferReview,
        policy: amplefile_core::ConflictPolicy,
    ) -> io::Result<Value> {
        let settled = amplefile_core::transfer_settled_folders(&self.root, review, &policy)?;
        self.automations.while_folders_idle(&settled, || {
            for id in &settled {
                self.assert_settled(registry.select(id)?)?;
            }
            let answer = amplefile_core::execute_transfer(
                &self.root,
                review,
                &policy,
                &receipt.to_string(),
                system_trash::dispose_replaced,
            )?;
            let mut result = json!(answer);
            result[if answer.mode == "move" {
                "moved"
            } else {
                "copied"
            }] = json!(answer.written);
            if let Some(error) = answer.failed {
                result["error"] = error
                    .get("error")
                    .or(error.get("message"))
                    .cloned()
                    .unwrap_or_else(|| json!("Transfer did not finish."));
                result["failedPath"] = error.get("path").cloned().unwrap_or(Value::Null);
            }
            Ok(result)
        })
    }
    pub(crate) fn window_action(
        &self,
        receipt: uuid::Uuid,
        action: WindowAction,
    ) -> io::Result<Value> {
        match &action {
            WindowAction::SetSmartSearchMaster { enabled } => {
                return Ok(
                    json!({"enabled":amplefile_core::set_smart_search_master(&self.root,*enabled)?}),
                );
            }
            WindowAction::ConfigureSmartSearch {
                folder,
                mode,
                pictures,
            } => {
                let reg = Registry::load(&self.root)?;
                return Ok(json!(amplefile_core::configure_smart_search(
                    &self.root,
                    reg.select(folder)?,
                    *mode,
                    *pictures
                )?));
            }
            WindowAction::WorkerChanges { folder } => {
                let registry = Registry::load(&self.root)?;
                let folder = registry.select(folder)?;
                let Some((before, after, at)) =
                    self.engine.worker_history_pair(&folder.id, None)?
                else {
                    return Ok(Value::Null);
                };
                let mut changes =
                    amplefile_core::worker_changes(&self.root, folder, &before, &after)?;
                changes["beforeCheckpointId"] = before.into();
                changes["afterCheckpointId"] = after.into();
                changes["settledAt"] = at.into();
                return Ok(changes);
            }
            WindowAction::UndoWorkerChanges {
                folder,
                before,
                after,
            } => {
                let registry = Registry::load(&self.root)?;
                let folder = registry.select(folder)?;
                return self.with_settled(folder, || {
                    if self
                        .engine
                        .worker_history_pair(&folder.id, Some((before, after)))?
                        .is_none()
                    {
                        return Err(denied("This Worker turn is no longer recorded."));
                    }
                    amplefile_core::undo_worker_changes(&self.root, folder, before, after)
                });
            }

            WindowAction::ReviewExtract { path } => {
                return Ok(json!(amplefile_core::review_extract(&self.root, path)?));
            }
            WindowAction::StopOperation { operation } => {
                let ops = self
                    .file_operations
                    .lock()
                    .map_err(|_| io::Error::other("File operations unavailable"))?;
                return Ok(json!({"stopping":ops.get(operation).is_some_and(|op|op.stop())}));
            }
            WindowAction::Compress { .. } | WindowAction::Extract { .. } => {
                return self.archive_operation(receipt, action);
            }
            _ => {}
        }
        if matches!(action, WindowAction::ListTrash) {
            return Ok(
                json!({"items":system_trash::list()?,"putBackAvailable":cfg!(target_os="linux")}),
            );
        }
        let _fence = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other("Active work reservation unavailable"))?;
        let reg = Registry::load(&self.root)?;
        match action {
            WindowAction::WorkerChanges { .. } | WindowAction::UndoWorkerChanges { .. } => {
                unreachable!()
            }
            WindowAction::SetSmartSearchMaster { .. }
            | WindowAction::ConfigureSmartSearch { .. }
            | WindowAction::Compress { .. }
            | WindowAction::ReviewExtract { .. }
            | WindowAction::Extract { .. }
            | WindowAction::StopOperation { .. }
            | WindowAction::ListTrash => unreachable!(),
            WindowAction::Create {
                parent,
                name,
                directory,
            } => {
                amplefile_core::check_entry_name(&name)?;
                let resolved = parent.canonicalize()?;
                self.check_written_path(&reg, &parent.join(&name), &resolved.join(&name), false)?;
                let parent = resolved;
                let path = parent.join(&name);
                if let Some(f) = self.window_scope(&reg, &path, false)? {
                    let kind = if directory {
                        EntryKind::Folder
                    } else {
                        EntryKind::File
                    };
                    Ok(json!(amplefile_core::create_entry(
                        &self.root,
                        f,
                        relative(f, &path)?,
                        kind
                    )?))
                } else {
                    Ok(
                        json!({"created":true,"path":amplefile_platform::create(&parent,name.as_ref(),directory)?}),
                    )
                }
            }
            WindowAction::Rename { path, name } => {
                amplefile_core::check_entry_name(&name)?;
                let entry = Entry::open(&path)?;
                self.check_written_path(&reg, &path, &entry.path, true)?;
                let parent = entry
                    .path
                    .parent()
                    .ok_or_else(|| invalid("Choose a file or folder."))?;
                if let Some(f) = self.window_scope(&reg, &entry.path, true)? {
                    self.automations.while_folder_idle(&f.id, || {
                        self.assert_settled(f)?;
                        Ok(json!(amplefile_core::rename_entry(
                            &self.root,
                            f,
                            relative(f, &entry.path)?,
                            &name
                        )?))
                    })
                } else {
                    self.window_scope(&reg, &parent.join(&name), false)?;
                    let target = entry.move_into(parent, name.as_ref())?;
                    Ok(json!({"fromPath":entry.path,"path":target}))
                }
            }
            WindowAction::ReviewTransfer {
                sources,
                destination,
                cut,
            } => Ok(json!(amplefile_core::review_transfer(
                &self.root,
                &sources,
                &destination,
                cut
            )?)),
            WindowAction::ResolveTransfer {
                sources,
                destination,
                cut,
                token,
                policy,
            } => {
                let review =
                    amplefile_core::review_transfer(&self.root, &sources, &destination, cut)?;
                if token != review.token {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "The selected files or destination changed. Review the transfer again.",
                    ));
                }
                self.apply_transfer(receipt, &reg, &review, serde_json::from_value(policy)?)
            }
            WindowAction::Paste {
                sources,
                destination,
                cut,
            } => {
                let review =
                    amplefile_core::review_transfer(&self.root, &sources, &destination, cut)?;
                self.apply_transfer(receipt, &reg, &review, Default::default())
            }
            WindowAction::Trash { paths } => {
                let entries = selection(&paths)?;
                for (written, entry) in paths.iter().zip(&entries) {
                    self.check_written_path(&reg, written, &entry.path, true)?;
                }
                let mut scopes = Vec::new();
                for e in &entries {
                    if let Some(f) = self.window_scope(&reg, &e.path, true)? {
                        self.assert_settled(f)?;
                        scopes.push(f.id.clone());
                    }
                }
                self.automations.while_folders_idle(&scopes,||{
                    let mut trashed=Vec::new();let mut recovery=Vec::new();
                    for entry in entries{
                        let effect=if let Some(f)=self.window_scope(&reg,&entry.path,true)?{
                            amplefile_core::delete_entry(&self.root,f,relative(f,&entry.path)?,&receipt.to_string()).map(|r|Some(json!({"connectedFolderId":f.id,"recovery":r.recovery,"safetyCheckpointId":r.safety_checkpoint_id,"path":r.path})))
                        }else{system_trash::put(&entry).map(|_|None)};
                        match effect{
                            Ok(undo)=>{trashed.push(entry.path);if let Some(record)=undo{recovery.push(record);}},
                            Err(error) if !trashed.is_empty()=>return Ok(json!({"trashed":trashed,"recoveries":recovery,"partial":true,"failedPath":entry.path,"error":error.to_string()})),
                            Err(error)=>return Err(error),
                        }
                    }
                    Ok(json!({"trashed":trashed,"recoveries":recovery,"partial":false}))
                })
            }
            WindowAction::DeleteTrashItems { ids } => {
                Ok(json!(system_trash::delete_selected(&ids)?))
            }
            WindowAction::PutBack { id } => {
                let path = system_trash::put_back(&id, |path| {
                    amplefile_core::assert_plain_path(&self.root, path, false)
                })?;
                Ok(json!({"path":path,"restored":true}))
            }
        }
    }
}

impl Server {
    fn archive_operation(&self, id: uuid::Uuid, action: WindowAction) -> io::Result<Value> {
        let control = amplefile_core::FileOperation::default();
        self.file_operations
            .lock()
            .map_err(|_| io::Error::other("File operations unavailable"))?
            .insert(id, control.clone());
        let result = (|| {
            let prepared = match action {
                WindowAction::Compress { paths } => {
                    amplefile_core::prepare_compress(&self.root, &paths, control)?
                }
                WindowAction::Extract {
                    path,
                    token,
                    policy,
                } => {
                    let policy: amplefile_core::ConflictPolicy = serde_json::from_value(policy)?;
                    if (policy.apply == Some(amplefile_core::ConflictChoice::Skip)
                        || policy
                            .items
                            .values()
                            .any(|c| *c == amplefile_core::ConflictChoice::Skip))
                        && let Some(result) = amplefile_core::review_extract(&self.root, &path)?
                            .skipped(&path, &token, &policy)?
                    {
                        return Ok(result);
                    }
                    amplefile_core::prepare_extract(&self.root, &path, &token, policy, control)?
                }
                _ => unreachable!(),
            };
            let _fence = self
                .work_fence
                .write()
                .map_err(|_| io::Error::other("Active work reservation unavailable"))?;
            let reg = Registry::load(&self.root)?;
            let settled = prepared.settled_folders(&self.root)?;
            self.automations.while_folders_idle(&settled, || {
                for id in &settled {
                    self.assert_settled(reg.select(id)?)?;
                }
                prepared.publish(&self.root, &id.to_string(), system_trash::dispose_replaced)
            })
        })();
        self.file_operations
            .lock()
            .map_err(|_| io::Error::other("File operations unavailable"))?
            .remove(&id);
        match result {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                Ok(json!({"cancelled":true,"path":null,"written":[]}))
            }
            other => other,
        }
    }
}
