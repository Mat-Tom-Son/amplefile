//! Interactive file-manager actions. Sources and destinations retain their own
//! Connected Folder ownership independently of which tab happens to be frontmost.
use crate::{Server, Surface};
use amplefile_core::{ConnectedFolder, EntryKind, Registry};
use amplefile_platform::{Entry, system_trash};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io,
    path::{Path, PathBuf},
};

#[path = "drive_eject.rs"]
mod drive_eject;

#[derive(Clone, Serialize, Deserialize)]
pub enum WindowAction {
    ReverseFileChange {
        token: uuid::Uuid,
    },
    RestoreHistory {
        folder: String,
        version: String,
        path: Option<PathBuf>,
    },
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
    EjectDrive {
        id: String,
    },
    EmptyTrash {
        token: String,
    },
    DeleteTrashItems {
        ids: Vec<String>,
    },
    Create {
        parent: PathBuf,
        name: String,
        directory: bool,
    },
    NewFolderWithSelection {
        paths: Vec<PathBuf>,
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
    fn changes_files(&self) -> bool {
        matches!(
            self,
            Self::ReverseFileChange { .. }
                | Self::RestoreHistory { .. }
                | Self::UndoWorkerChanges { .. }
                | Self::Compress { .. }
                | Self::Extract { .. }
                | Self::EmptyTrash { .. }
                | Self::DeleteTrashItems { .. }
                | Self::PutBack { .. }
                | Self::Create { .. }
                | Self::NewFolderWithSelection { .. }
                | Self::Rename { .. }
                | Self::ResolveTransfer { .. }
                | Self::Paste { .. }
                | Self::Trash { .. }
        )
    }
}

#[derive(Default)]
pub(super) struct WindowRequests {
    seen: std::collections::HashSet<uuid::Uuid>,
    recent: std::collections::VecDeque<uuid::Uuid>,
}

impl WindowRequests {
    fn begin(&mut self, id: uuid::Uuid) -> crate::HostResult<()> {
        if !self.seen.insert(id) {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::AlreadyExists,
                "This window request was already handled.",
            ));
        }
        Ok(())
    }

    fn finish(&mut self, id: uuid::Uuid) {
        self.recent.push_back(id);
        if self.recent.len() > 4096
            && let Some(oldest) = self.recent.pop_front()
        {
            self.seen.remove(&oldest);
        }
    }
}
fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}
fn denied(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, msg)
}
fn relative<'a>(folder: &ConnectedFolder, path: &'a Path) -> crate::HostResult<&'a Path> {
    folder.relative_path(path).map_err(Into::into)
}
fn selection(paths: &[PathBuf]) -> crate::HostResult<Vec<Entry>> {
    if paths.is_empty() {
        return Err(invalid("Select at least one item.").into());
    }
    let entries = paths
        .iter()
        .map(|p| Entry::open(p))
        .collect::<amplefile_platform::PlatformResult<Vec<_>>>()?;
    // Path ordering groups descendants immediately after their ancestor.
    // Keep the entries in caller order for file effects and receipts.
    let mut paths: Vec<_> = entries.iter().map(|e| e.path.as_path()).collect();
    paths.sort_unstable();
    if paths.windows(2).any(|pair| pair[1].starts_with(pair[0])) {
        return Err(invalid("Select each item once, or select its containing folder.").into());
    }
    Ok(entries)
}

#[test]
fn selection_preserves_order_and_rejects_duplicates_and_nested_items() -> io::Result<()> {
    use std::fs;
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let parent = root.join("notes");
    let sibling = root.join("notes-archive");
    let child = parent.join("draft");
    fs::create_dir(&parent)?;
    fs::write(&sibling, "")?;
    fs::write(&child, "")?;
    let chosen = [sibling.clone(), parent.clone()];
    let entries = selection(&chosen)?;
    assert!(entries.iter().map(|e| &e.path).eq(&chosen));
    for invalid in [
        vec![parent.clone(), sibling.clone(), child.clone()],
        vec![child.clone(), sibling.clone(), parent],
        vec![child.clone(), sibling, child],
    ] {
        assert!(selection(&invalid).is_err());
    }
    Ok(())
}

struct TransferReceipts<'a> {
    host: &'a Server,
    active: std::collections::HashMap<uuid::Uuid, TransferReceipt>,
}

struct TransferReceipt {
    command: &'static str,
    source: PathBuf,
    owner: String,
}

impl amplefile_core::DepartureJournal for TransferReceipts<'_> {
    fn begin(&mut self, source: &Path, from: Option<&str>, to: Option<&str>) -> io::Result<String> {
        let id = uuid::Uuid::new_v4();
        let name = if from.is_some() {
            "files.delete"
        } else {
            "files.move"
        };
        let owner = from
            .or(to)
            .ok_or_else(|| invalid("A Connected Folder is required for a departure receipt."))?;
        self.host
            .ledger
            .lock()
            .map_err(|_| io::Error::other("Receipt journal unavailable"))?
            .admit(id, name, Surface::MainWindow.label(), None, |_| true, None)?;
        self.active.insert(
            id,
            TransferReceipt {
                command: name,
                source: source.into(),
                owner: owner.into(),
            },
        );
        Ok(id.to_string())
    }

    fn finish(&mut self, receipt: &str, result: io::Result<Value>) -> io::Result<()> {
        let id: uuid::Uuid = receipt.parse().map_err(io::Error::other)?;
        let receipt = self
            .active
            .remove(&id)
            .ok_or_else(|| io::Error::other("Missing departure receipt"))?;
        let (error, data) = match result {
            Ok(data) => (None, data),
            Err(error) => (
                Some("unavailable"),
                json!({
                    "connectedFolderId": receipt.owner,
                    "detail": format!("{}: {error}", receipt.source.display()),
                }),
            ),
        };
        self.host
            .ledger
            .lock()
            .map_err(|_| io::Error::other("Receipt journal unavailable"))?
            .end(
                id,
                receipt.command,
                Surface::MainWindow.label(),
                error,
                Some(&data),
            )
            .map_err(Into::into)
    }
}

impl Server {
    fn delete_connected_folder_row(
        &self,
        folder: &ConnectedFolder,
        entry: &Entry,
        delete: &mut dyn FnMut(&str) -> io::Result<amplefile_core::DeletedEntry>,
    ) -> crate::HostResult<Value> {
        let receipt = uuid::Uuid::new_v4();
        self.perform(receipt, "files.delete", Surface::MainWindow, || {
            entry.check()?;
            let result = delete(&receipt.to_string())?;
            Ok(json!({
                "connectedFolderId": folder.id,
                "deleted": result.deleted,
                "recovery": result.recovery,
                "safetyCheckpointId": result.safety_checkpoint_id,
                "path": result.path,
                "receiptId": receipt,
            }))
        })
        .into_result()
    }

    fn trash_selection(&self, registry: &Registry, paths: &[PathBuf]) -> crate::HostResult<Value> {
        let entries = selection(paths)?;
        let mut groups: Vec<(Option<&ConnectedFolder>, Vec<Entry>)> = Vec::new();
        let mut scopes = Vec::new();
        for (written, entry) in paths.iter().zip(entries) {
            self.check_written_path(registry, written, &entry.path, true)?;
            entry.check()?;
            let owner = self.window_scope(registry, &entry.path, true)?;
            if let Some(folder) = owner {
                if let Some((_, group)) = groups
                    .iter_mut()
                    .find(|(f, _)| f.is_some_and(|f| f.id == folder.id))
                {
                    group.push(entry);
                    continue;
                }
                self.assert_settled_to_delete(folder)?;
                scopes.push(folder.id.clone());
            }
            groups.push((owner, vec![entry]));
        }
        self.automations
            .while_folders_idle(&scopes, || {
                let mut trashed = Vec::new();
                let mut recoveries = Vec::new();
                for (owner, entries) in groups {
                    let paths = entries.iter().map(|entry| entry.path.as_path());
                    let effect = if let Some(folder) = owner {
                        let relatives = paths
                            .map(|path| folder.relative_path(path).map(Path::to_owned))
                            .collect::<amplefile_core::CoreResult<Vec<_>>>()?;
                        let mut next = entries.iter();
                        let result = amplefile_core::delete_selection(
                            &self.root,
                            folder,
                            &relatives,
                            |_, delete| {
                                let entry = next
                                    .next()
                                    .ok_or_else(|| invalid("Missing selected item."))?;
                                self.delete_connected_folder_row(folder, entry, delete)
                                    .map_err(Into::into)
                            },
                        );
                        match result {
                            Ok(result) => {
                                for (entry, row) in entries.iter().zip(result.rows) {
                                    if row["deleted"] == true {
                                        trashed.push(entry.path.clone());
                                    }
                                    recoveries.push(row);
                                }
                                result
                                    .failure
                                    .map(|(path, error)| (folder.root.join(path), error))
                            }
                            Err(error) => Some((entries[0].path.clone(), error.into())),
                        }
                    } else {
                        let entry = &entries[0];
                        #[cfg(target_os = "linux")]
                        let result = system_trash::put_with_id(&self.root, entry)
                            .map(|id| Some(json!({"trashId":id,"path":entry.path})));
                        #[cfg(target_os = "macos")]
                        let result = system_trash::put(&self.root, entry).map(|_| None);
                        match result {
                            Ok(record) => {
                                trashed.push(entry.path.clone());
                                recoveries.extend(record);
                                None
                            }
                            Err(error) => Some((entry.path.clone(), error.into())),
                        }
                    };
                    if let Some((path, error)) = effect {
                        if trashed.is_empty() && recoveries.is_empty() {
                            return Err(error);
                        }
                        return Ok(json!({
                            "trashed": trashed, "recoveries": recoveries, "partial": true,
                            "failedPath": path, "error": error.to_string(),
                        }));
                    }
                }
                Ok(json!({"trashed":trashed,"recoveries":recoveries,"partial":false}))
            })
            .map_err(Into::into)
    }

    pub(super) fn window_scope<'a>(
        &self,
        reg: &'a Registry,
        path: &Path,
        children: bool,
    ) -> crate::HostResult<Option<&'a ConnectedFolder>> {
        if amplefile_core::is_reserved_path(path) {
            return Err(denied("This path contains AmpleFile metadata.").into());
        }
        match reg.context(path) {
            None => {
                amplefile_core::assert_plain_path(&self.root, path, children)?;
                Ok(None)
            }
            Some(folder) => {
                if children && reg.folders().iter().any(|f| f.occupies(path, true)) {
                    return Err(denied(
                        "A Connected Folder occupies this path. Disconnect it before moving its folder.",
                    ).into());
                }
                if Registry::repair_identity(&self.root, folder).is_err() {
                    return Err(denied("This Connected Folder changed.").into());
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
    ) -> crate::HostResult<()> {
        let written_owner = self.window_scope(reg, written, children)?.map(|f| &f.id);
        let resolved_owner = self.window_scope(reg, resolved, children)?.map(|f| &f.id);
        if written_owner != resolved_owner {
            return Err(denied(
                "The path crosses a Connected Folder boundary. Open its actual location to work with this item.",
            ).into());
        }
        Ok(())
    }
    fn apply_transfer(
        &self,
        receipt: uuid::Uuid,
        registry: &Registry,
        review: &amplefile_core::TransferReview,
        policy: amplefile_core::ConflictPolicy,
    ) -> crate::HostResult<Value> {
        let settled = amplefile_core::transfer_settled_folders(&self.root, review, &policy)?;
        self.automations
            .while_folders_idle(&settled, || {
                for id in &settled {
                    let folder = registry.select(id)?;
                    if review.cut
                        && registry
                            .context(&review.destination)
                            .is_none_or(|target| target.id != *id)
                        && review.sources.iter().any(|path| {
                            registry
                                .context(path)
                                .is_some_and(|source| source.id == *id)
                        })
                    {
                        self.assert_settled_to_move_out(folder)?;
                    } else {
                        self.assert_settled(folder)?;
                    }
                }
                self.with_file_operation(receipt, |control| {
                    self.execute_reviewed_transfer(receipt, review, &policy, Some(&control))
                        .map_err(Into::into)
                })
                .map_err(Into::into)
            })
            .map_err(crate::HostError::from)
    }

    fn execute_reviewed_transfer(
        &self,
        receipt: uuid::Uuid,
        review: &amplefile_core::TransferReview,
        policy: &amplefile_core::ConflictPolicy,
        progress: Option<&amplefile_core::FileOperation>,
    ) -> crate::HostResult<Value> {
        let id = receipt.to_string();
        let answer = if let Some(progress) = progress {
            let mut departures = TransferReceipts {
                host: self,
                active: Default::default(),
            };
            amplefile_core::execute_receipted_transfer(
                &self.root,
                review,
                policy,
                &id,
                progress,
                &mut departures,
                |path, dev, ino| {
                    system_trash::dispose_replaced(&self.root, path, dev, ino).map_err(Into::into)
                },
            )
        } else {
            amplefile_core::execute_transfer(&self.root, review, policy, &id, |path, dev, ino| {
                system_trash::dispose_replaced(&self.root, path, dev, ino).map_err(Into::into)
            })
        }?;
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
        if progress.is_some_and(|progress| progress.status().stopping) {
            result["stopped"] = json!(true);
        }
        Ok(result)
    }
    pub(super) fn dispatch_window_action(
        &self,
        id: uuid::Uuid,
        action: WindowAction,
    ) -> crate::HostResult<Value> {
        if !action.changes_files() {
            return self.window_action(id, action);
        }
        let lock = || {
            self.window_requests
                .lock()
                .map_err(|_| io::Error::other("File operations unavailable"))
        };
        lock()?.begin(id)?;
        let result = self.window_action(id, action);
        lock()?.finish(id);
        result
    }

    pub(crate) fn window_action(
        &self,
        receipt: uuid::Uuid,
        action: WindowAction,
    ) -> crate::HostResult<Value> {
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
                    let mut result =
                        amplefile_core::undo_worker_changes(&self.root, folder, before, after)?;
                    self.record_window_change(&registry, &action, &mut result);
                    Ok(result)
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
            return Ok(json!(system_trash::listing()?));
        }
        let _fence = self
            .work_fence
            .write()
            .map_err(|_| io::Error::other(crate::error::HostProblem::WorkReservationUnavailable))?;
        let reg = Registry::load(&self.root)?;
        if let WindowAction::ReverseFileChange { token } = action {
            return self.reverse_file_change(&reg, token, receipt);
        }
        let original = action.clone();
        let mut result = match action {
            WindowAction::ReverseFileChange { .. } => unreachable!(),
            WindowAction::EjectDrive { id } => self.eject_drive(&id, &reg),
            WindowAction::RestoreHistory {
                folder,
                version,
                path,
            } => {
                let f = reg.select(&folder)?;
                self.automations
                    .while_folder_idle(&folder, || {
                        self.assert_settled(f)?;
                        if let Some(path) = path {
                            Ok(json!(amplefile_core::restore_file_version(
                                &self.root, f, &path, &version
                            )?))
                        } else {
                            Ok(json!(amplefile_core::restore_checkpoint(
                                &self.root, f, &version
                            )?))
                        }
                    })
                    .map_err(crate::HostError::from)
            }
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
            WindowAction::NewFolderWithSelection { paths } => {
                self.group_selection(receipt, &reg, &paths)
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
                    Ok(json!(amplefile_core::rename_entry(
                        &self.root,
                        f,
                        relative(f, &entry.path)?,
                        &name
                    )?))
                } else {
                    self.window_scope(&reg, &parent.join(&name), false)?;
                    let target = entry.move_into(&self.root, parent, name.as_ref())?;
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
                    return Err(crate::HostError::with_kind(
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
            WindowAction::Trash { paths } => self.trash_selection(&reg, &paths),
            WindowAction::EmptyTrash { .. } => {
                self.purge_trash(receipt, system_trash::PurgeSelection::Empty)
            }
            WindowAction::DeleteTrashItems { ids } => {
                self.purge_trash(receipt, system_trash::PurgeSelection::Items(&ids))
            }
            WindowAction::PutBack { id } => self.put_back_from_trash(&reg, &id),
        }?;
        self.touch_window_changes(&reg, &original, &result);
        self.record_window_change(&reg, &original, &mut result);
        Ok(result)
    }

    fn touch_window_changes(&self, registry: &Registry, action: &WindowAction, result: &Value) {
        let mut changed = std::collections::BTreeSet::new();
        let mut add = |path: &Path| {
            if let Some(folder) = registry.context(path) {
                changed.insert(folder.id.as_str());
            }
        };
        let paths = |key: &str| {
            result[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(Path::new)
        };
        match action {
            WindowAction::Create { parent, .. } => add(parent),
            WindowAction::NewFolderWithSelection { .. } => {
                if let Some(path) = result["path"].as_str() {
                    add(Path::new(path));
                }
            }
            WindowAction::Rename { path, .. } => add(path),
            WindowAction::Trash { .. } => paths("trashed").for_each(add),
            WindowAction::Paste { .. } | WindowAction::ResolveTransfer { .. } => {
                paths("written").for_each(&mut add);
                paths("merged").for_each(&mut add);
                for moved in result["moves"].as_array().into_iter().flatten() {
                    if let Some(path) = moved["from"].as_str() {
                        add(Path::new(path));
                    }
                }
                for removed in result["replaced"].as_array().into_iter().flatten() {
                    if let Some(path) = removed["path"].as_str() {
                        add(Path::new(path));
                    }
                }
            }
            _ => {}
        }
        for id in changed {
            if let Ok(folder) = registry.select(id) {
                let _ = amplefile_core::touch_connected_folder(&self.root, folder);
            }
        }
    }
}

#[path = "window_group.rs"]
mod group;

impl Server {
    #[cfg(target_os = "linux")]
    pub(super) fn put_back_from_trash(&self, reg: &Registry, id: &str) -> crate::HostResult<Value> {
        let roots = reg
            .folders()
            .iter()
            .map(|f| f.root.clone())
            .collect::<Vec<_>>();
        let plan = system_trash::prepare_put_back(id, &roots)?;
        let first = plan.first_written.clone();
        let destination = plan.destination.clone();
        let original = plan.original.clone();
        if amplefile_core::is_reserved_path(&original)
            || original.starts_with(&self.root)
            || destination.starts_with(&self.root)
        {
            return Err(denied("The original path belongs to private AmpleFile data.").into());
        }
        let folder = self.window_scope(reg, &first, false)?;
        let scope_id = folder.map(|f| f.id.as_str());
        let place = || {
            plan.apply(
                |p| {
                    if self.window_scope(reg, p, false)?.map(|f| f.id.as_str()) != scope_id {
                        return Err(denied("The destination changed Connected Folders."));
                    }
                    Ok(())
                },
                |files| {
                    let moved = amplefile_core::move_recovery_payload(
                        &self.root,
                        files.source,
                        files.name,
                        files.target,
                        files.target_name,
                        files.verify,
                        files.locations,
                    )?;
                    let removed = moved.original_removed;
                    Ok((moved, removed))
                },
            )
            .map_err(io::Error::from)
        };
        let ((moved, created), restore_point) = if let Some(f) = folder {
            let (placed, checkpoint) = amplefile_core::with_put_back_checkpoint(
                &self.root,
                f,
                &first,
                &destination,
                place,
            )?;
            (
                placed,
                Some(json!({"connectedFolderId":f.id,"checkpointId":checkpoint})),
            )
        } else {
            (place()?, None)
        };
        Ok(json!({
            "restored": true,
            "path": destination,
            "name": destination.file_name().map(|n|n.to_string_lossy()),
            "renamed": destination.file_name()!=original.file_name(),
            "recreatedFolders": created,
            "restorePoint": restore_point,
            "sourceRetained": !moved.original_removed,
            "partlyRemoved": moved.partly_removed,
            "note": moved.note
        }))
    }
    #[cfg(target_os = "macos")]
    pub(super) fn put_back_from_trash(&self, _: &Registry, id: &str) -> crate::HostResult<Value> {
        let path = system_trash::put_back(id, |_| Ok(()))?;
        Ok(json!({"path":path,"restored":true}))
    }
    fn purge_trash(
        &self,
        id: uuid::Uuid,
        selection: system_trash::PurgeSelection<'_>,
    ) -> crate::HostResult<Value> {
        self.with_file_operation(id, |control| {
            let result = system_trash::purge(selection, |done, total, name| {
                control.begin_removing_item(done, total, name)
            })?;
            Ok(serde_json::to_value(result)?)
        })
    }
    fn with_file_operation(
        &self,
        id: uuid::Uuid,
        run: impl FnOnce(amplefile_core::FileOperation) -> io::Result<Value>,
    ) -> crate::HostResult<Value> {
        let control = amplefile_core::FileOperation::default();
        self.file_operations
            .lock()
            .map_err(|_| io::Error::other("File operations unavailable"))?
            .insert(id, control.clone());
        let result = run(control);
        self.file_operations
            .lock()
            .map_err(|_| io::Error::other("File operations unavailable"))?
            .remove(&id);
        result.map_err(Into::into)
    }
    fn archive_operation(&self, id: uuid::Uuid, action: WindowAction) -> crate::HostResult<Value> {
        let original = action.clone();
        let result = self.with_file_operation(id, |control| {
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
            let _fence = self.work_fence.write().map_err(|_| {
                io::Error::other(crate::error::HostProblem::WorkReservationUnavailable)
            })?;
            let reg = Registry::load(&self.root)?;
            let settled = prepared.settled_folders(&self.root)?;
            self.automations
                .while_folders_idle(&settled, || {
                    for id in &settled {
                        self.assert_settled(reg.select(id)?)?;
                    }
                    let mut result =
                        prepared.publish(&self.root, &id.to_string(), |path, dev, ino| {
                            system_trash::dispose_replaced(&self.root, path, dev, ino)
                                .map_err(Into::into)
                        })?;
                    self.record_window_change(&reg, &original, &mut result);
                    Ok(result)
                })
                .map_err(Into::into)
        });
        match result {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {
                Ok(json!({"cancelled":true,"path":null,"written":[]}))
            }
            other => other,
        }
    }
}
