//! Save the exact inert declaration before removing it. Restore is a separate
//! act; it creates a disabled declaration and never recreates a standing grant.
use super::{Automations, record, stamp};
use crate::{
    Uuid,
    automation_declaration::{digest, field, normalize_stored},
    invalid, lock, now, store,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

fn save(path: &Path, value: &Value) -> crate::EngineResult<()> {
    store::atomic(path, &serde_json::to_vec(value)?).map_err(Into::into)
}
fn read(path: &Path) -> crate::EngineResult<Option<Value>> {
    match File::open(path) {
        Ok(f) => Ok(Some(serde_json::from_reader(f)?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
impl Automations {
    fn recovery_path(&self, id: Uuid) -> crate::EngineResult<PathBuf> {
        let dir = self.inner.root.join("native-engine-v1/deleted-automations");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        Ok(dir.join(format!("{id}.json")))
    }
    pub fn delete(&self, receipt: Uuid, surface: &str, id: &str) -> crate::EngineResult<Value> {
        self.ensure_operational()?;
        let mut state = lock(&self.inner.state);
        let path = self.recovery_path(receipt)?;
        let mut claim = if let Some(v) = read(&path)? {
            if v["record"]["declaration"]["id"] != id {
                return Err(invalid("This receipt belongs to another Automation.").into());
            }
            if v["deleted"] == true {
                return Ok(v["result"].clone());
            }
            v
        } else {
            let row = record(&state.file, id)?;
            if !matches!(
                row["health"].as_str(),
                Some("disabled" | "completed" | "suspended")
            ) || state.active.values().any(|a| a.automation == id)
            {
                return Err(invalid(
                    "Disable this Automation and let its run finish before deleting it.",
                )
                .into());
            }
            if digest(&normalize_stored(row["declaration"].clone())?)? != row["digest"] {
                return Err(invalid("The recorded Automation digest changed.").into());
            }
            let result = json!({"automationId":id,"deleted":true,"digest":row["digest"],"finalHealth":row["health"]});
            let v =
                json!({"schemaVersion":1,"record":row,"deletedAt":stamp(now()),"result":result});
            save(&path, &v)?;
            v
        };
        if let Ok(current) = record(&state.file, id) {
            if current != &claim["record"] || state.active.values().any(|a| a.automation == id) {
                return Err(invalid("The Automation changed after deletion was prepared.").into());
            }
            self.append(json!({
                "scope": "automation",
                "outcome": "deleted",
                "automationId": id,
                "digest": current["digest"],
                "requestId": receipt,
                "surface": surface,
                "detail": format!("Deleted from {}. Receipts are retained; audit records survive the object.",current["health"].as_str().unwrap_or("disabled"))
            }))?;
            let mut next = state.file.clone();
            next["automations"]
                .as_array_mut()
                .ok_or_else(|| invalid("Invalid Automation registry."))?
                .retain(|r| r["declaration"]["id"] != id);
            self.save(&next)?;
            state.file = next;
            state.watch_epoch = state.watch_epoch.wrapping_add(1);
            state.watch.remove(id);
        }
        let trigger = &claim["record"]["declaration"]["trigger"];
        super::saved_snapshot::Saved::new(&self.inner.root, id, trigger)?.remove()?;
        claim["deleted"] = true.into();
        save(&path, &claim)?;
        Ok(claim["result"].clone())
    }
    pub fn restore_deleted(
        &self,
        receipt: Uuid,
        surface: &str,
        source_receipt: Uuid,
    ) -> crate::EngineResult<Value> {
        self.ensure_operational()?;
        let mut state = lock(&self.inner.state);
        let path = self.recovery_path(source_receipt)?;
        let mut claim = read(&path)?.ok_or_else(super::not_found)?;
        if claim["deleted"] != true {
            return Err(invalid("This deletion has not finished.").into());
        }
        if let Some(v) = claim.get("restored") {
            if v["requestId"] == receipt.to_string() {
                return Ok(v.clone());
            }
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::AlreadyExists,
                "This Automation was already restored.",
            ));
        }
        let original = &claim["record"];
        let d = normalize_stored(original["declaration"].clone())?;
        let id = field(&d, "id")?;
        let sum = digest(&d)?;
        if original["digest"] != sum {
            return Err(invalid("The saved Automation digest changed.").into());
        }
        let restored = json!({
            "declaration": d,
            "digest": sum,
            "health": "disabled",
            "grants": [],
            "disabledAt": claim["deletedAt"]
        });
        let result = json!({
            "automationId": id,
            "restored": true,
            "health": "disabled",
            "digest": sum,
            "sourceReceiptId": source_receipt,
            "requestId": receipt
        });
        let reserved = claim["restoring"].as_str();
        if reserved.is_some_and(|id| id != receipt.to_string()) {
            return Err(invalid("Another restore already owns this declaration.").into());
        }
        if let Ok(existing) = record(&state.file, id) {
            if reserved.is_none() || existing != &restored {
                return Err(crate::EngineError::with_kind(
                    io::ErrorKind::AlreadyExists,
                    "Another declaration already uses this Automation id.",
                ));
            }
        } else {
            claim["restoring"] = json!(receipt);
            save(&path, &claim)?;
            // 'disabled' is the release journal's existing inert outcome.
            self.append(json!({
                "scope": "automation",
                "outcome": "disabled",
                "automationId": id,
                "digest": sum,
                "requestId": receipt,
                "surface": surface,
                "detail": "Restored the deleted declaration. Enable it to run."
            }))?;
            let mut next = state.file.clone();
            next["automations"]
                .as_array_mut()
                .ok_or_else(|| invalid("Invalid Automation registry."))?
                .push(restored);
            self.save(&next)?;
            state.file = next;
        }
        claim["restored"] = result.clone();
        save(&path, &claim)?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, automation_declaration::normalize};

    #[test]
    fn an_older_declaration_keeps_its_paths_and_digest_through_delete_and_restore() {
        let fixture = tempfile::tempdir().unwrap();
        let profile = fixture.path().join("profile");
        let source = fixture.path().join("source");
        let destination = fixture.path().join("destination");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&destination).unwrap();
        let from = amplefile_core::Registry::connect(&profile, &source).unwrap();
        let to = amplefile_core::Registry::connect(&profile, &destination).unwrap();
        let id = "automation-legacy-copy";
        let declaration = json!({
            "kind": "amplefile.automation",
            "version": 1,
            "id": id,
            "createdAt": "2026-01-01T00:00:00.000Z",
            "createdBy": "human",
            "title": "Copy Notes",
            "trigger": {"kind": "manual"},
            "steps": [{
                "kind": "files",
                "id": "copy",
                "fromConnectedFolder": from.id,
                "from": {"kind": "paths", "paths": ["notes:old.md"]},
                "toConnectedFolder": to.id,
                "to": "incoming"
            }]
        });
        assert!(normalize(declaration.clone()).is_err());
        let sum = digest(&declaration).unwrap();
        let authority = profile.join("automations/automations.json");
        fs::create_dir_all(authority.parent().unwrap()).unwrap();
        save(
            &authority,
            &json!({
                "schemaVersion": 3,
                "automations": [{
                    "declaration": declaration,
                    "digest": sum,
                    "health": "disabled",
                    "grants": [{
                        "digest": sum,
                        "requestId": Uuid::new_v4(),
                        "enabledAt": "2026-01-01T00:00:00.000Z",
                        "surface": "cli"
                    }]
                }]
            }),
        )
        .unwrap();
        let engine = Engine::open_with_programs(&profile, Default::default()).unwrap();
        let automations = Automations::open(&profile, engine.clone()).unwrap();
        let deletion = Uuid::new_v4();
        assert_eq!(
            automations.delete(deletion, "cli", id).unwrap()["digest"],
            sum
        );
        assert!(automations.show(id).is_err());
        drop(automations);

        let automations = Automations::open(&profile, engine).unwrap();
        let restore = Uuid::new_v4();
        let result = automations
            .restore_deleted(restore, "cli", deletion)
            .unwrap();
        assert_eq!(result["digest"], sum);
        assert_eq!(
            automations
                .restore_deleted(restore, "cli", deletion)
                .unwrap(),
            result
        );
        let row = automations.show(id).unwrap();
        assert_eq!(row["declaration"], declaration);
        assert_eq!(row["health"], "disabled");
        assert_eq!(row["grants"], json!([]));
    }
}
