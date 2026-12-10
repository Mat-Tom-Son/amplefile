//! Receipted product operations shared by local clients. Resolve scope on the
//! host immediately before accessing the selected folder or its Worker.
use crate::Server;
use amplefile_core::{ConnectedFolder, Registry};
use amplefile_engine::Harness;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub enum FolderAct {
    Appearance(crate::AppearanceAct),
    RenameFolder(String),
    UnregisterFolder,
    DeleteFolder,
    Move {
        path: std::path::PathBuf,
        to: std::path::PathBuf,
    },
    SetIgnored {
        paths: Vec<String>,
        ignored: bool,
    },
    SmartSearchSet(bool),
    SmartSearchRefresh,
    RankedSearch {
        query: String,
        limit: usize,
    },
    ChatEdit(crate::ChatEdit),
    Chats,
    Delete {
        path: std::path::PathBuf,
    },
    Rename {
        path: std::path::PathBuf,
        name: String,
    },
    Search {
        scope: String,
        #[serde(default)]
        ranked: bool,
        query: String,
        path: Option<std::path::PathBuf>,
        cursor: Option<String>,
        limit: Option<usize>,
    },
    History(crate::HistoryAct),
    Create {
        path: std::path::PathBuf,
        directory: bool,
    },
    Add {
        sources: Vec<std::path::PathBuf>,
        to: std::path::PathBuf,
    },
    RoleShow,
    RoleSet(amplefile_core::RoleFields),
    RoleEdit {
        original: amplefile_core::RoleFields,
        fields: amplefile_core::RoleFields,
    },
    RoleClear,
    WorkerInstructions {
        text: String,
        append: bool,
    },
    WorkerShow,
    WorkerModel {
        provider: Harness,
        model: String,
    },
}
impl FolderAct {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Create { directory, .. } => {
                if *directory {
                    "files.mkdir"
                } else {
                    "files.create"
                }
            }
            Self::Add { .. } => "files.add",
            Self::History(act) => act.name(),
            Self::RenameFolder(_) => "connected-folders.rename",
            Self::Appearance(act) => act.name(),
            Self::DeleteFolder => "connected-folders.delete",
            Self::UnregisterFolder => "connected-folders.unregister",
            Self::Move { .. } => "files.move",
            Self::SetIgnored { .. } => "files.ignore",
            Self::SmartSearchSet(_) => "smart-search.set",
            Self::SmartSearchRefresh => "smart-search.refresh",
            Self::RankedSearch { .. } => "search",
            Self::ChatEdit(edit) => edit.name(),
            Self::RoleShow => "connected-folders.role.show",
            Self::RoleSet(_) | Self::RoleEdit { .. } => "connected-folders.role.set",
            Self::RoleClear => "connected-folders.role.clear",
            Self::WorkerInstructions { .. } => "connected-folders.worker.instructions",
            Self::WorkerShow => "connected-folders.worker.show",
            Self::WorkerModel { .. } => "connected-folders.worker.model",
            Self::Delete { .. } => "files.delete",
            Self::Rename { .. } => "files.rename",
            Self::Search { .. } => "search",
            Self::Chats => "chats.list",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderReference {
    pub id: String,
    pub name: String,
    pub connected_folder_root: PathBuf,
}

impl From<&ConnectedFolder> for FolderReference {
    fn from(folder: &ConnectedFolder) -> Self {
        Self {
            id: folder.id.clone(),
            name: folder.name.clone(),
            connected_folder_root: folder.root.clone(),
        }
    }
}

pub fn folder_ref(folder: &ConnectedFolder) -> Value {
    json!(FolderReference::from(folder))
}

impl Server {
    pub(crate) fn folder_act(
        &self,
        id: Uuid,
        selector: String,
        act: FolderAct,
        parent: Option<Uuid>,
        surface: crate::Surface,
    ) -> crate::HostResult<Value> {
        let registry = Registry::load(&self.root)?;
        let f = match surface {
            crate::Surface::Cli => crate::select_cli_folder(&registry, &selector)?,
            _ => registry.select(&selector)?,
        };
        if !(matches!(act, FolderAct::UnregisterFolder)
            && f.location.storage == amplefile_core::FolderStorage::Linked)
        {
            let _ = Registry::repair_identity(&self.root, f);
        }
        let root = &f.root;
        let name = act.name();
        let mut data = match act {
            FolderAct::Create { path, directory } => {
                let kind = if directory {
                    amplefile_core::EntryKind::Folder
                } else {
                    amplefile_core::EntryKind::File
                };
                json!(amplefile_core::create_entry(&self.root, f, &path, kind)?)
            }
            FolderAct::Add { sources, to } => {
                let mut data = json!(amplefile_core::add_files(&self.root, f, &sources, &to)?);
                if parent.is_some() {
                    data["sources"] = json!(sources);
                }
                data
            }
            FolderAct::History(act) => self.history(f, act, parent)?,
            FolderAct::Move { path, to } => {
                let mut row = json!(amplefile_core::move_entry(&self.root, f, &path, &to)?);
                if let Some(fields) = row.as_object_mut() {
                    fields.remove("priorName");
                }
                row
            }
            FolderAct::RenameFolder(name) => {
                let renamed = amplefile_core::rename_connected_folder(&self.root, f, &name)?;
                return Ok(json!({"connectedFolder":folder_ref(&renamed),"priorName":f.name}));
            }
            FolderAct::Appearance(act) => self.appearance(f, act)?,
            FolderAct::DeleteFolder => self.remove_connected_folder_when_settled(f, || {
                amplefile_core::delete_managed_folder(&self.root, f, &id.to_string())
                    .map_err(Into::into)
            })?,
            FolderAct::UnregisterFolder => self.remove_connected_folder_when_settled(f, || {
                let pending = amplefile_core::unregister_folder(&self.root, f)?;
                Ok(json!({"removed":true,"cleanupPending":pending,"storage":f.location.storage}))
            })?,
            FolderAct::SetIgnored { paths, ignored } => {
                let update = amplefile_core::set_ignored(&self.root, f, &paths, ignored)?;
                self.index.folder_changed(&f.id);
                json!(update)
            }
            FolderAct::SmartSearchSet(enabled) => json!(amplefile_core::set_smart_search_enabled(
                &self.root, f, enabled
            )?),
            FolderAct::SmartSearchRefresh => {
                let _read = self
                    .work_fence
                    .read()
                    .map_err(|_| io::Error::other("Connected Folder reservation unavailable"))?;
                json!(amplefile_core::refresh_smart_search(&self.root, f)?)
            }
            FolderAct::RankedSearch { query, limit } => {
                json!(amplefile_core::smart_search(&self.root, f, &query, limit)?)
            }
            FolderAct::ChatEdit(edit) => self.edit_chat(id, f, edit)?,
            FolderAct::RoleShow => json!({"role":amplefile_core::read_role(root)}),
            FolderAct::RoleSet(fields) => amplefile_core::change_role(f, Some(fields))?,
            FolderAct::RoleEdit { original, fields } => {
                amplefile_core::edit_role(f, original, fields)?
            }
            FolderAct::RoleClear => amplefile_core::change_role(f, None)?,
            FolderAct::WorkerInstructions { text, append } => {
                amplefile_core::set_worker_instructions(&self.root, &f.id, &text, append)?
            }
            FolderAct::WorkerShow => {
                let catalog = self.engine.model_catalog(false);
                let model = match self.engine.resolve_model(Some(&f.id), None) {
                    Ok(choice) => json!({"provider":choice.id,"id":choice.model}),
                    Err(_) => Value::Null,
                };
                let available_models = catalog
                    .iter()
                    .filter(|row| row.ready())
                    .flat_map(|row| {
                        row.models.iter().map(|model| {
                            json!({
                                "provider": row.status.harness,
                                "id": model.id,
                                "name": model.name
                            })
                        })
                    })
                    .collect::<Vec<_>>();
                let instructions = amplefile_core::worker_instructions(&self.root, &f.id)?;
                json!({"model":model,"availableModels":available_models,"instructions":instructions})
            }
            FolderAct::WorkerModel { provider, model } => {
                self.engine.choose_model(
                    Some(&f.id),
                    None,
                    Some(amplefile_engine::ModelChoice {
                        id: provider,
                        model: model.clone(),
                        thinking: None,
                    }),
                )?;
                json!({"model":{"provider":provider,"id":model}})
            }
            FolderAct::Search {
                scope,
                ranked,
                query,
                path,
                cursor,
                limit,
            } => {
                let options = amplefile_core::SearchOptions {
                    path,
                    cursor,
                    max_matches: limit.unwrap_or(200),
                    ..Default::default()
                };
                let (files, chats) = match scope.as_str() {
                    "all" => (true, true),
                    "files" => (true, false),
                    "chats" => (false, true),
                    _ => {
                        return Err(crate::HostError::with_kind(
                            io::ErrorKind::InvalidInput,
                            "Use all, files or chats for search scope.",
                        ));
                    }
                };
                let mut value = json!(amplefile_core::search_connected_folder(
                    &self.root, f, &query, &options, files, chats
                )?);
                if ranked && options.cursor.is_none() {
                    let recall = amplefile_core::RecallOptions {
                        limit: limit.unwrap_or(10).min(50),
                        path: options.path,
                        files,
                        chats,
                        ..Default::default()
                    };
                    value["ranked"] = json!(amplefile_core::smart_search_scoped(
                        &self.root, f, &query, &recall
                    )?);
                }
                value["scope"] = scope.into();
                value
            }
            FolderAct::Delete { path } => {
                let removed = self.automations.capture_removal(f, parent, &path);
                let entry = self.with_settled_deletion(f, || {
                    amplefile_core::delete_entry(&self.root, f, &path, &id.to_string())
                        .map_err(Into::into)
                })?;
                if entry.deleted
                    && let Some(removed) = removed
                {
                    self.automations.note_removed_files(removed);
                }
                json!(entry)
            }
            FolderAct::Rename { path, name } => {
                json!(amplefile_core::rename_entry(&self.root, f, &path, &name)?)
            }
            FolderAct::Chats => json!({"conversations":amplefile_core::list_chats(root)?}),
        };
        if matches!(
            name,
            "files.create" | "files.mkdir" | "files.rename" | "files.move" | "files.add"
        ) {
            let paths = data["path"]
                .as_str()
                .into_iter()
                .chain(
                    data["copied"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str),
                )
                .map(|p| f.root.join(p))
                .collect::<Vec<_>>();
            if matches!(name, "files.rename" | "files.move") && data["fromPath"] != data["path"] {
                self.automations.note_moved_files(&f.id, parent, &paths);
            } else {
                self.automations
                    .note_placed_files(Some(&f.id), parent, &paths);
            }
        }
        if matches!(
            name,
            "files.create" | "files.mkdir" | "files.rename" | "files.move" | "files.add"
        ) || (name == "files.delete" && data["deleted"] == true)
        {
            let _ = amplefile_core::touch_connected_folder(&self.root, f);
        }
        data["connectedFolder"] = folder_ref(f);
        Ok(data)
    }
}
