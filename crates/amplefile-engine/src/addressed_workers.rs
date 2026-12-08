use amplefile_core::Registry;
use serde::Serialize;
use std::{collections::BTreeSet, io, path::Path};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Worker {
    pub connected_folder_id: String,
    name: String,
}

pub(crate) fn resolve(state: &Path, scope: &str, addressed: &[String]) -> io::Result<Vec<Worker>> {
    if addressed.is_empty() {
        return Ok(Vec::new());
    }
    let registry = Registry::load(state)?;
    let ids: BTreeSet<_> = addressed
        .iter()
        .map(|id| id.trim())
        .filter(|id| *id != scope)
        .collect();
    Ok(ids
        .into_iter()
        .filter_map(|id| {
            let folder = registry.folders().iter().find(|f| f.id == id)?;
            Some(Worker {
                connected_folder_id: id.into(),
                name: folder.name.clone(),
            })
        })
        .take(8)
        .collect())
}

pub(crate) fn context(
    state: &Path,
    scope: &str,
    addressed: &[String],
) -> io::Result<Option<String>> {
    let resolved = resolve(state, scope, addressed)?;
    if resolved.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!(
        "The person addressed these Workers with @ in this message (host-resolved):\n{}\nGive each its part with chat handoff --to-connected-folder <connectedFolderId> and a self-contained message, follow with chat wait --parent-task <this request's task id>, and include what they report in your reply. Do the parts nobody was addressed for yourself.",
        serde_json::to_string_pretty(&resolved)?,
    )))
}
