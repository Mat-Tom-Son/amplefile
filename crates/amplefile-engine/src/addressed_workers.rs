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
    let assignment = if scope == "amplefile-agent" {
        "Send each its part with chat send --connected-folder <connectedFolderId> --new --parent-task <this request's task id>, then follow with chat wait --parent-task <this request's task id>. Write each assignment self-contained."
    } else {
        "Give each its part with chat handoff --to-connected-folder <connectedFolderId> and a self-contained message, follow with chat wait --parent-task <this request's task id>, and include what they report in your reply. Do the parts nobody was addressed for yourself."
    };
    Ok(Some(format!(
        "The person addressed these Workers with @ in this message (host-resolved):\n{}\n{assignment}",
        serde_json::to_string_pretty(&resolved)?,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addressed_context_uses_at_most_eight_known_other_workers() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path();
        let state = root.join("state");
        let folders = (0..12)
            .map(|index| {
                let path = root.join(format!("Worker {index:02}"));
                std::fs::create_dir(&path)?;
                Registry::connect(&state, &path)
            })
            .collect::<io::Result<Vec<_>>>()?;
        let source = &folders[0].id;
        let unknown = "space-0000000000000000".to_owned();
        assert!(resolve(&state, source, &[source.clone(), unknown.clone()])?.is_empty());

        let other = &folders[1];
        let resolved = resolve(
            &state,
            source,
            &[
                other.id.clone(),
                unknown.clone(),
                source.clone(),
                format!(" {} ", other.id),
            ],
        )?;
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].connected_folder_id, other.id);
        assert_eq!(resolved[0].name, other.name);

        let ids: Vec<_> = folders
            .iter()
            .rev()
            .map(|folder| folder.id.clone())
            .chain([unknown, other.id.clone()])
            .collect();
        let mut expected = folders[1..]
            .iter()
            .map(|folder| folder.id.as_str())
            .collect::<Vec<_>>();
        expected.sort_unstable();
        let resolved = resolve(&state, source, &ids)?;
        assert_eq!(
            resolved
                .iter()
                .map(|worker| worker.connected_folder_id.as_str())
                .collect::<Vec<_>>(),
            expected[..8],
        );
        Ok(())
    }
}
