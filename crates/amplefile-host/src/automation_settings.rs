//! Authenticated desktop projection. Observing progress does not create act receipts.
use crate::{HostClient, Server, wire::Command};
use amplefile_core::Registry;
use serde_json::{Value, json};
use std::{collections::BTreeSet, io};

impl HostClient {
    pub fn automation_settings(
        &self,
        selected: Option<String>,
        folder: Option<String>,
        proposals: bool,
    ) -> crate::HostResult<Value> {
        self.call(Command::AutomationSettings {
            selected,
            folder,
            proposals,
        })
    }
}
impl Server {
    pub(super) fn automation_settings(
        &self,
        selected: Option<&str>,
        folder: Option<&str>,
        proposals: bool,
    ) -> crate::HostResult<Value> {
        let continuations = self.engine.continuation_settings()?["continuationsEnabled"].clone();
        let mut rows = match self.automations.settings_summaries() {
            Ok(rows) => rows,
            Err(error) if error.kind() == io::ErrorKind::NotConnected => {
                return Ok(json!({
                    "authorityError":error.to_string(),
                    "continuationsEnabled":continuations
                }));
            }
            Err(error) => return Err(error.into()),
        };
        let registry = Registry::load(&self.root)?;
        let mut ids = BTreeSet::new();
        for row in &mut rows {
            let active = row["automationId"]
                .as_str()
                .and_then(|id| self.automations.active_run(id));
            row["activeRunId"] = json!(active);
            for id in row["referencedConnectedFolderIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                ids.insert(id.to_owned());
            }
        }
        let folders = ids
            .iter()
            .map(|id| {
                let name = registry
                    .folders()
                    .iter()
                    .find(|f| &f.id == id)
                    .map(|f| &f.name)
                    .unwrap_or(id);
                json!({"id":id,"name":name})
            })
            .collect::<Vec<_>>();
        let folder = folder.filter(|id| rows.len() > 1 && ids.len() > 1 && ids.contains(*id));
        let id = selected_id(&rows, selected, folder);
        let details = id
            .map(|id| {
                let mut detail = self.automations.details(id)?;
                detail["fileWatch"] = json!(self.automations.file_watch_status(id));
                if let Some(row) = rows.iter().find(|row| row["automationId"] == id) {
                    detail["nextScheduledAt"] = row["nextScheduledAt"].clone();
                    detail["modelProblem"] = row["modelProblem"].clone();
                }
                Ok::<_, io::Error>(detail)
            })
            .transpose()?;
        let history = id
            .map(|id| self.automations.settings_history(id))
            .transpose()?;
        let mut data = json!({
            "automations": rows,
            "connectedFolders": folders,
            "folderFilter": folder,
            "details": details,
            "history": history
        });
        if proposals {
            data["proposals"] = crate::automation_proposals::scan(&self.root, &rows)?;
        }
        data["continuationsEnabled"] = continuations;
        Ok(data)
    }
}
fn selected_id<'a>(
    rows: &'a [Value],
    selected: Option<&str>,
    folder: Option<&str>,
) -> Option<&'a str> {
    let mut visible = rows
        .iter()
        .filter(|row| {
            folder.is_none_or(|id| {
                row["referencedConnectedFolderIds"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|v| v == id))
            })
        })
        .filter_map(|row| row["automationId"].as_str());
    visible
        .clone()
        .find(|id| Some(*id) == selected)
        .or_else(|| visible.next())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_by_identity_and_retains_a_visible_selection() {
        let rows = [
            json!({"automationId":"a","referencedConnectedFolderIds":["x","y"]}),
            json!({"automationId":"b","referencedConnectedFolderIds":["y"]}),
        ];
        assert_eq!(selected_id(&rows, Some("b"), Some("x")), Some("a"));
        assert_eq!(selected_id(&rows, Some("b"), Some("y")), Some("b"));
        assert_eq!(selected_id(&rows, Some("a"), Some("z")), None);
        assert!(
            !Command::AutomationSettings {
                selected: None,
                folder: None,
                proposals: false
            }
            .available_to_cli()
        );
    }
}
