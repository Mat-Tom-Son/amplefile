//! Ready-made Automations are ordinary versioned declarations once enabled.
use crate::Server;
use amplefile_engine::Automations;
use chrono::{SecondsFormat, Utc};
use serde_json::{Value, json};
use std::{io, sync::OnceLock};
use uuid::Uuid;
fn templates() -> &'static [Value] {
    static T: OnceLock<Vec<Value>> = OnceLock::new();
    T.get_or_init(|| {
        serde_json::from_str(include_str!("automation-templates.json"))
            .expect("valid bundled automation declarations")
    })
}
fn key(template: &str, folder: &str) -> String {
    format!("automation-ready-{template}-{folder}")
}
impl Server {
    pub(crate) fn folder_templates(&self, selector: &str) -> io::Result<Value> {
        let registry = amplefile_core::Registry::load(&self.root)?;
        let f = registry.select(selector)?;
        let rows = self.automations.list()?;
        let suggestions=templates().iter().map(|t|{
            let template=t["id"].as_str().unwrap();
            let id=key(template,&f.id);
            let saved=rows.iter().find(|a|a["declaration"]["id"]==id);
            json!({"templateId":template,"title":t["title"],"description":t["description"],"enabled":saved.is_some_and(|a|a["health"]=="enabled"),"automationId":id,"needsDestination":false})
        }).collect::<Vec<_>>();
        Ok(json!({"suggestions":suggestions}))
    }
    pub(crate) fn set_template(
        &self,
        receipt: Uuid,
        surface: &str,
        selector: &str,
        template: &str,
        enabled: bool,
    ) -> io::Result<Value> {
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
            return self.automations.disable(receipt, surface, &id);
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
        self.automations.enable(
            receipt,
            surface,
            document["declaration"].clone(),
            document["digest"]
                .as_str()
                .ok_or_else(|| io::Error::other("Missing declaration digest"))?,
        )
    }
}
