//! Window projection of same-folder delegation. Request edges establish ownership;
//! Chat filenames and provider thread ids alone never establish a relationship.
use crate::{Engine, Harness, TurnStatus, Uuid, lock};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChildChat {
    pub folder: String,
    pub parent: String,
    pub chat: String,
    pub title: String,
    pub harness: Harness,
    pub model: Option<String>,
    pub status: String,
    pub started: u64,
    pub ended: Option<u64>,
    #[serde(default)]
    pub native: Option<(Uuid, String)>,
    #[serde(default)]
    pub parent_task: Option<Uuid>,
}

pub(crate) struct Edge {
    pub folder: String,
    pub parent: String,
    pub parent_task: Option<Uuid>,
    pub chat: String,
    pub task: Uuid,
    pub state: String,
    pub question: bool,
}

impl Engine {
    pub fn child_chats(&self, folders: &[String]) -> io::Result<Vec<ChildChat>> {
        let (edges, native) = lock(&self.inner.graph).chat_edges(folders);
        let mut rows = BTreeMap::new();
        for edge in edges {
            let r = match self.get(edge.task) {
                Ok(turn) => turn,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            if r.connected_folder_id
                    .as_deref()
                    .unwrap_or("amplefile-agent")
                    != edge.folder
                || r.request.chat_id != edge.chat
            {
                continue;
            }
            let status = if edge.question || r.interaction.is_some() {
                "Question"
            } else {
                match edge.state.as_str() {
                    "waiting" => "Waiting",
                    "working" | "handed_off" => "Working",
                    _ => match r.status {
                        TurnStatus::Running => "Working",
                        TurnStatus::Succeeded => "Done",
                        TurnStatus::Failed => "Failed",
                        TurnStatus::Stopped => "Stopped",
                        TurnStatus::Interrupted => "Interrupted",
                    },
                }
            };
            let title = if r.picture_child {
                "Picture".to_owned()
            } else {
                r.request
                    .prompt
                    .lines()
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or("Subagent")
                    .chars()
                    .take(80)
                    .collect()
            };
            let row = ChildChat {
                folder: edge.folder,
                parent: edge.parent,
                parent_task: edge.parent_task,
                chat: edge.chat,
                title,
                harness: r.request.harness,
                model: r
                    .usage
                    .as_ref()
                    .map(|u| u.model_id.clone())
                    .or(r.request.model),
                status: status.into(),
                started: r.started_at_ms,
                ended: r.ended_at_ms,
                native: None,
            };
            let key = (row.folder.clone(), row.chat.clone());
            if rows
                .get(&key)
                .is_none_or(|old: &ChildChat| old.started <= row.started)
            {
                rows.insert(key, row);
            }
        }
        for task in native {
            let r = match self.get(task) {
                Ok(v) => v,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let folder = r
                .connected_folder_id
                .as_deref()
                .unwrap_or("amplefile-agent");
            if !folders.iter().any(|f| f == folder) {
                continue;
            }
            for child in &r.native_children {
                let row = child.summary(&r, folder);
                rows.insert((folder.to_owned(), row.chat.clone()), row);
            }
        }
        let mut rows: Vec<_> = rows.into_values().collect();
        rows.sort_by_key(|r| r.started);
        Ok(rows)
    }
}
