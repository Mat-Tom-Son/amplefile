//! Interactive file-manager actions. Sources and destinations retain their own
//! Connected Folder ownership independently of which tab happens to be frontmost.
use crate::Server;
use amplefile_core::{ConnectedFolder, EntryKind, Registry};
use amplefile_platform::{Entry, system_trash};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub enum WindowAction {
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
            Self::Create {
                directory: true, ..
            } => "files.mkdir",
            Self::Create {
                directory: false, ..
            } => "files.create",
            Self::Rename { .. } => "files.rename",
            Self::Paste { cut: true, .. } => "files.move",
            Self::Paste { cut: false, .. } => "files.copy",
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
    pub(crate) fn window_action(
        &self,
        receipt: uuid::Uuid,
        action: WindowAction,
    ) -> io::Result<Value> {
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
            WindowAction::ListTrash => unreachable!(),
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
            WindowAction::Paste {
                sources,
                destination,
                cut,
            } => {
                let to = destination.canonicalize()?;
                self.check_written_path(&reg, &destination, &to, false)?;
                let owner = self.window_scope(&reg, &to, false)?;
                let entries = selection(&sources)?;
                for (written, entry) in sources.iter().zip(&entries) {
                    self.check_written_path(&reg, written, &entry.path, cut)?;
                }
                let mut source_folders = HashSet::new();
                for e in &entries {
                    let scope = self.window_scope(&reg, &e.path, cut)?;
                    if to.starts_with(&e.path) {
                        return Err(invalid("An item cannot be placed inside itself."));
                    }
                    if cut && let Some(f) = scope {
                        self.assert_settled(f)?;
                        source_folders.insert(&f.id);
                    }
                }
                if !cut {
                    if let Some(f) = owner {
                        return Ok(json!(amplefile_core::add_files(
                            &self.root,
                            f,
                            &sources,
                            relative(f, &to)?
                        )?));
                    }
                    return Ok(json!({"copied":amplefile_core::copy_to_plain(&to,&sources)?}));
                }
                if let Some(f) = owner {
                    source_folders.insert(&f.id);
                }
                let source_folders: Vec<String> = source_folders.into_iter().cloned().collect();
                self.automations.while_folders_idle(&source_folders,||{
                for id in &source_folders {
                    amplefile_core::save_checkpoint(&self.root, reg.select(id)?, None)?;
                }
                let mut moved = Vec::new();
                for (e,source) in entries.into_iter().zip(&sources) {
                    let target = to.join(e.name());
                    self.window_scope(&reg, &target, false)?;
                    let (dev,ino)=e.identity();
                    match amplefile_core::move_path(&self.root,source,&target,dev,ino) {
                        Ok(effect) if effect.original_removed => moved.push(effect.path),
                        Ok(effect) => {
                            let note=effect.note.as_deref().unwrap_or("The copy was saved and the original could not be fully removed.");
                            return Ok(json!({"moved":moved,"partial":true,"failedPath":source,"error":note,"transfer":effect}));
                        }
                        Err(error) if !moved.is_empty() => {
                            return Ok(json!({"moved":moved,"partial":true,"failedPath":source,"error":error.to_string()}));
                        }
                        Err(error) => return Err(error),
                    }
                }
                Ok(json!({"moved":moved,"partial":false}))
                })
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
