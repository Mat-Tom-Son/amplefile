//! The released retention window is 30 days. A family waits for its last
//! member and background job. Pending purges only resume their original IDs.
use crate::{Engine, invalid, lock, now, stamp, store};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufRead, BufReader, Write},
    path::Path,
};

const DAY: u64 = 86_400_000;
pub(super) fn time(at: &str) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(at)
        .ok()?
        .timestamp_millis()
        .try_into()
        .ok()
}
pub(super) fn discard(path: &Path, ids: &BTreeSet<String>, key: &str) -> io::Result<()> {
    let input = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing journal folder."))?;
    let mut output = tempfile::NamedTempFile::new_in(parent)?;
    for line in BufReader::new(input).split(b'\n') {
        let line = line?;
        let remove = serde_json::from_slice::<Value>(&line)
            .ok()
            .and_then(|v| v[key].as_str().map(|s| ids.contains(s)))
            .unwrap_or(false);
        if !remove {
            output.write_all(&line)?;
            output.write_all(b"\n")?;
        }
    }
    output.as_file().sync_all()?;
    output.persist(path)?;
    File::open(parent)?.sync_all()
}
pub(super) fn remove(path: &Path, dir: bool) -> io::Result<()> {
    let result = if dir {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        v => v,
    }
}
fn read_settings(path: &Path) -> io::Result<Value> {
    let settings: Value = match File::open(path) {
        Ok(f) => serde_json::from_reader(f)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            json!({"version":1,"lastPurgeAt":null,"continuationsEnabled":true})
        }
        Err(e) => return Err(e),
    };
    if settings["version"] != 1 || !settings["continuationsEnabled"].is_boolean() {
        return Err(invalid("Invalid request retention settings."));
    }
    Ok(settings)
}
impl Engine {
    pub fn continuation_settings(&self) -> io::Result<Value> {
        let settings = read_settings(&self.inner.store.base.join("requests/settings.json"))?;
        Ok(json!({"continuationsEnabled":settings["continuationsEnabled"]}))
    }
    pub fn set_continuations(&self, enabled: bool) -> io::Result<Value> {
        let _actor = lock(&self.inner.state);
        let path = self.inner.store.base.join("requests/settings.json");
        let mut settings = read_settings(&path)?;
        settings["continuationsEnabled"] = json!(enabled);
        store::atomic(&path, &serde_json::to_vec(&settings)?)?;
        Ok(json!({"continuationsEnabled":enabled}))
    }
    pub fn purge_if_due(&self) -> io::Result<Value> {
        let _actor = lock(&self.inner.state);
        let path = self.inner.store.base.join("requests/settings.json");
        let mut settings = read_settings(&path)?;
        let ms = now();
        if settings["lastPurgeAt"]
            .as_str()
            .and_then(time)
            .is_some_and(|t| ms.saturating_sub(t) < DAY)
        {
            return Ok(json!({"due":false}));
        }
        let cutoff = ms.saturating_sub(crate::limits::REQUEST_RETENTION_DAYS * DAY);
        let requests = lock(&self.inner.graph).purge(cutoff)?;
        let jobs = self.inner.jobs.purge(cutoff)?;
        settings["lastPurgeAt"] = json!(stamp(ms));
        store::atomic(&path, &serde_json::to_vec(&settings)?)?;
        Ok(
            json!({"due":true,"requestsPurged":requests,"jobsPurged":jobs,"lastPurgeAt":settings["lastPurgeAt"]}),
        )
    }
}
