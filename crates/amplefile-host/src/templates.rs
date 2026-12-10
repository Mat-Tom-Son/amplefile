//! Ready-made Automations are ordinary versioned declarations once enabled.
use crate::Server;
use amplefile_engine::Automations;
use chrono::{SecondsFormat, Utc};
use serde_json::{Value, json};
use std::{io, sync::OnceLock};
use uuid::Uuid;
pub(crate) fn templates() -> &'static [Value] {
    static T: OnceLock<Vec<Value>> = OnceLock::new();
    T.get_or_init(|| {
        serde_json::from_str(include_str!("automation-templates.json"))
            .expect("The bundled Automation declarations are valid JSON")
    })
}
fn key(template: &str, folder: &str) -> String {
    format!("automation-ready-{template}-{folder}")
}
impl Server {
    pub(crate) fn folder_templates(&self, selector: &str) -> crate::HostResult<Value> {
        let registry = amplefile_core::Registry::load(&self.root)?;
        let f = registry.select(selector)?;
        let rows = self.automations.summaries()?;
        let mut suggestions = Vec::new();
        for row in rows.iter().filter(|row| {
            row["referencedConnectedFolderIds"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|id| id == &f.id))
        }) {
            let template = templates().iter().find(|t| {
                t["id"]
                    .as_str()
                    .is_some_and(|id| row["automationId"] == key(id, &f.id))
            });
            suggestions.push(json!({
                "templateId": template.map(|t|&t["id"]),
                "title": row["title"],
                "description": template.map(|t|&t["description"]),
                "automationId": row["automationId"],
                "enabled": row["health"]=="enabled",
                "existing": true,
                "needsDestination": false
            }));
        }
        for t in templates() {
            let id = key(
                t["id"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("Missing bundled Automation template id."))?,
                &f.id,
            );
            if !suggestions.iter().any(|s| s["automationId"] == id) {
                suggestions.push(json!({
                    "templateId": t["id"],
                    "title": t["title"],
                    "description": t["description"],
                    "automationId": id,
                    "enabled": false,
                    "existing": false,
                    "needsDestination": false
                }));
            }
        }
        Ok(json!({"suggestions":suggestions}))
    }
    pub(crate) fn set_template(
        &self,
        receipt: Uuid,
        surface: &str,
        selector: &str,
        template: &str,
        enabled: bool,
    ) -> crate::HostResult<Value> {
        let registry = amplefile_core::Registry::load(&self.root)?;
        let f = registry.select(selector)?;
        let default = templates()
            .iter()
            .find(|t| t["id"] == template)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Unknown ready-made Automation.",
                )
            })?;
        let id = key(template, &f.id);
        if !enabled {
            return self
                .automations
                .disable(receipt, surface, &id)
                .map_err(Into::into);
        }
        let stored = self
            .automations
            .list()?
            .into_iter()
            .find(|a| a["declaration"]["id"] == id && a["health"] != "completed");
        let document = if let Some(saved) = stored {
            saved
        } else {
            let mut decl = default["declaration"].clone();
            decl["id"] = json!(id);
            decl["createdAt"] = json!(Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true));
            decl["steps"][0]["connectedFolder"] = json!(f.id);
            if decl["trigger"].get("connectedFolder").is_some() {
                decl["trigger"]["connectedFolder"] = json!(f.id);
            }
            Automations::declaration(decl)?
        };
        self.automations
            .enable(
                receipt,
                surface,
                document["declaration"].clone(),
                document["digest"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("Missing declaration digest"))?,
            )
            .map_err(Into::into)
    }
}
