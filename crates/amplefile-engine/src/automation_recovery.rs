//! Save the exact inert declaration before removing it. Restore is a separate
//! act; it creates a disabled declaration and never recreates a standing grant.
use super::{Automations, record, stamp};
use crate::{
    Uuid,
    automation_declaration::{digest, field, normalize},
    invalid, lock, now, store,
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

fn save(path: &Path, value: &Value) -> io::Result<()> {
    store::atomic(path, &serde_json::to_vec(value)?)
}
fn read(path: &Path) -> io::Result<Option<Value>> {
    match File::open(path) {
        Ok(f) => Ok(Some(serde_json::from_reader(f)?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
impl Automations {
    fn recovery_path(&self, id: Uuid) -> io::Result<PathBuf> {
        let dir = self.inner.root.join("native-engine-v1/deleted-automations");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        Ok(dir.join(format!("{id}.json")))
    }
    pub fn delete(&self, receipt: Uuid, surface: &str, id: &str) -> io::Result<Value> {
        self.ensure_operational()?;
        let mut state = lock(&self.inner.state);
        let path = self.recovery_path(receipt)?;
        let mut claim = if let Some(v) = read(&path)? {
            if v["record"]["declaration"]["id"] != id {
                return Err(invalid("This receipt belongs to another Automation."));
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
                ));
            }
            if digest(&normalize(row["declaration"].clone())?)? != row["digest"] {
                return Err(invalid("The recorded Automation digest changed."));
            }
            let result = json!({"automationId":id,"deleted":true,"digest":row["digest"],"finalHealth":row["health"]});
            let v =
                json!({"schemaVersion":1,"record":row,"deletedAt":stamp(now()),"result":result});
            save(&path, &v)?;
            v
        };
        if let Ok(current) = record(&state.file, id) {
            if current != &claim["record"] || state.active.values().any(|a| a.automation == id) {
                return Err(invalid(
                    "The Automation changed after deletion was prepared.",
                ));
            }
            self.append(json!({"scope":"automation","outcome":"deleted","automationId":id,"digest":current["digest"],"requestId":receipt,"surface":surface,"detail":format!("Deleted from {}. Receipts are retained; audit records survive the object.",current["health"].as_str().unwrap_or("disabled"))}))?;
            let mut next = state.file.clone();
            next["automations"]
                .as_array_mut()
                .unwrap()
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
    ) -> io::Result<Value> {
        self.ensure_operational()?;
        let mut state = lock(&self.inner.state);
        let path = self.recovery_path(source_receipt)?;
        let mut claim = read(&path)?.ok_or_else(super::not_found)?;
        if claim["deleted"] != true {
            return Err(invalid("This deletion has not finished."));
        }
        if let Some(v) = claim.get("restored") {
            if v["requestId"] == receipt.to_string() {
                return Ok(v.clone());
            }
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "This Automation was already restored.",
            ));
        }
        let original = &claim["record"];
        let d = normalize(original["declaration"].clone())?;
        let id = field(&d, "id")?;
        let sum = digest(&d)?;
        if original["digest"] != sum {
            return Err(invalid("The saved Automation digest changed."));
        }
        let restored = json!({"declaration":d,"digest":sum,"health":"disabled","grants":[],"disabledAt":claim["deletedAt"]});
        let result = json!({"automationId":id,"restored":true,"health":"disabled","digest":sum,"sourceReceiptId":source_receipt,"requestId":receipt});
        let reserved = claim["restoring"].as_str();
        if reserved.is_some_and(|id| id != receipt.to_string()) {
            return Err(invalid("Another restore already owns this declaration."));
        }
        if let Ok(existing) = record(&state.file, id) {
            if reserved.is_none() || existing != &restored {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Another declaration already uses this Automation id.",
                ));
            }
        } else {
            claim["restoring"] = json!(receipt);
            save(&path, &claim)?;
            // 'disabled' is the release journal's existing inert outcome.
            self.append(json!({"scope":"automation","outcome":"disabled","automationId":id,"digest":sum,"requestId":receipt,"surface":surface,"detail":"Restored the deleted declaration. Enable it to run."}))?;
            let mut next = state.file.clone();
            next["automations"].as_array_mut().unwrap().push(restored);
            self.save(&next)?;
            state.file = next;
        }
        claim["restored"] = result.clone();
        save(&path, &claim)?;
        Ok(result)
    }
}
