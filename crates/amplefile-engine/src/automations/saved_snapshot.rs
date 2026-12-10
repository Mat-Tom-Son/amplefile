//! The released observer stores metadata and a separate dirty marker. A dirty or
//! malformed snapshot starts a new baseline without treating the old run's own
//! output as incoming work.
use super::{Watch, millis, stamp};
use crate::{
    automation_declaration::relative,
    automation_watch::{Metadata, Snapshot},
    invalid, store,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

const KIND: &str = "amplefile.automation-folder-snapshot";
pub(super) struct Saved<'a> {
    id: &'a str,
    key: String,
    record: PathBuf,
    marker: PathBuf,
}
impl<'a> Saved<'a> {
    pub fn new(root: &Path, id: &'a str, trigger: &Value) -> crate::EngineResult<Self> {
        if !crate::automation_declaration::valid_id(id) {
            return Err(invalid("Invalid Automation id.").into());
        }
        let watch = &trigger["watch"];
        let mut ext = watch["extensions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        ext.sort_unstable();
        let shape = json!([
            trigger["connectedFolder"],
            watch["path"],
            watch["recursive"],
            ext
        ]);
        let key = format!("{:x}", Sha256::digest(serde_json::to_vec(&shape)?));
        let dir = root.join("automations/folder-snapshots");
        Ok(Self {
            id,
            key,
            record: dir.join(format!("{id}.json")),
            marker: dir.join(format!("{id}.running")),
        })
    }
    pub fn dirty(&self) -> bool {
        self.marker.try_exists().unwrap_or(true)
    }
    pub fn remove(&self) -> crate::EngineResult<()> {
        let mut removed = false;
        let mut failure = None;
        for path in [&self.record, &self.marker] {
            match fs::remove_file(path) {
                Ok(()) => removed = true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        if removed && let Some(parent) = self.record.parent() {
            File::open(parent)?.sync_all()?;
        }
        failure.map_or(Ok(()), |error| Err(error.into()))
    }
    pub fn load(&self, w: &mut Watch) -> bool {
        !self.dirty() && self.read(w).is_ok()
    }
    fn read(&self, w: &mut Watch) -> crate::EngineResult<()> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.record)?;
        let info = file.metadata()?;
        const MAX: u64 = 256 * 1024 * 1024;
        if !info.is_file() || info.len() > MAX {
            return Err(invalid("Invalid folder snapshot size.").into());
        }
        let mut bytes = Vec::new();
        (&mut file).take(MAX + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX {
            return Err(invalid("Invalid folder snapshot size.").into());
        }
        let r: Value = serde_json::from_slice(&bytes)?;
        if r["v"] != 1
            || r["kind"] != KIND
            || r["watchKey"] != self.key
            || r["automationId"] != self.id
            || millis(&r["savedAt"]).is_none()
        {
            return Err(invalid("Incompatible folder snapshot.").into());
        }
        let raw = r["snapshot"]["entries"]
            .as_object()
            .filter(|e| e.len() <= 50000)
            .ok_or_else(|| invalid("Invalid folder snapshot entries."))?;
        let mut files = Snapshot::new();
        for (p, s) in raw {
            relative(p, false)?;
            let meta = Metadata::parse(s.as_str().unwrap_or(""))
                .ok_or_else(|| invalid("Invalid folder snapshot metadata."))?;
            files.insert(p.clone(), meta);
        }
        let mut pending = BTreeSet::new();
        for values in [&r["arrived"], &r["owed"]["paths"]] {
            if values.is_null() {
                continue;
            }
            for p in values
                .as_array()
                .filter(|v| v.len() <= 50000)
                .ok_or_else(|| invalid("Invalid pending folder changes."))?
            {
                let p = p.as_str().ok_or_else(|| invalid("Invalid pending path."))?;
                relative(p, false)?;
                pending.insert(p.to_owned());
            }
        }
        let owed = r["owed"]["reason"]
            .as_str()
            .filter(|s| matches!(*s, "closed" | "off" | "asleep" | "unavailable"))
            .map(str::to_owned);
        w.baseline = Some(files);
        w.last_run = millis(&r["lastTriggeredAt"]).unwrap_or(0);
        w.pending = pending;
        w.owed_catchup = owed;
        w.owed_followup = r["arrived"].as_array().is_some_and(|a| !a.is_empty());
        Ok(())
    }
    pub fn save(&self, w: &Watch, ms: u64) -> crate::EngineResult<()> {
        let entries = w
            .baseline
            .iter()
            .flatten()
            .map(|(p, v)| (p, v.encoded()))
            .collect::<BTreeMap<_, _>>();
        let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&entries)?));
        let mut r = json!({
            "kind": KIND,
            "v": 1,
            "automationId": self.id,
            "watchKey": self.key,
            "savedAt": stamp(ms),
            "snapshot": {
                "digest": digest,
                "entries": entries
            }
        });
        if w.last_run > 0 {
            r["lastTriggeredAt"] = stamp(w.last_run).into();
        }
        if !w.pending.is_empty() {
            if w.owed_followup {
                r["arrived"] = json!(w.pending);
            } else {
                r["owed"] = json!({
                    "reason": w.owed_catchup.as_deref().unwrap_or("closed"),
                    "paths": w.pending,
                    "foundAt": stamp(ms)
                });
            }
        }
        store::atomic(&self.record, &serde_json::to_vec(&r)?)?;
        match fs::remove_file(&self.marker) {
            Ok(()) => File::open(
                self.marker
                    .parent()
                    .ok_or_else(|| invalid("Missing Automation snapshot folder."))?,
            )?
            .sync_all()
            .map_err(Into::into),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}
