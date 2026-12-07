//! An act is admitted once. A crash between admission and completion leaves an
//! observable, unresolved receipt, never an excuse to repeat the effect.
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use uuid::Uuid;

fn receipt_version() -> u8 {
    3
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(default = "receipt_version")]
    v: u8,
    at: String,
    request_id: Uuid,
    command: String,
    outcome: String,
    surface: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
}
#[derive(Default)]
struct History {
    accepted: Option<Entry>,
    settled: Option<Entry>,
    rejected: Option<Entry>,
}
pub struct Ledger {
    file: File,
    history: HashMap<Uuid, History>,
    writable: bool,
    active: HashSet<Uuid>,
}
impl Ledger {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join("act.jsonl");
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?;
        let mut history = HashMap::new();
        let mut good_len = 0;
        {
            let mut reader = BufReader::new(&file);
            let mut line = Vec::new();
            loop {
                line.clear();
                let bytes = reader.read_until(b'\n', &mut line)?;
                if bytes == 0 {
                    break;
                }
                if line.last() != Some(&b'\n') {
                    file.set_len(good_len)?;
                    file.sync_all()?;
                    break;
                }
                let entry: Entry = serde_json::from_slice(&line)?;
                Self::index(&mut history, entry)?;
                good_len += bytes as u64;
            }
        }
        file.seek(SeekFrom::End(0))?;
        fs::File::open(dir)?.sync_all()?;
        Ok(Self {
            file,
            history,
            writable: true,
            active: HashSet::new(),
        })
    }
    fn index(history: &mut HashMap<Uuid, History>, e: Entry) -> io::Result<()> {
        let h = history.entry(e.request_id).or_default();
        match e.outcome.as_str() {
            "accepted" if h.accepted.is_none() => h.accepted = Some(e),
            "ok" | "error" if h.accepted.is_some() && h.settled.is_none() => h.settled = Some(e),
            "rejected" => h.rejected = Some(e),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid Engine receipt sequence",
                ));
            }
        }
        Ok(())
    }
    pub fn begin(&mut self, id: Uuid, name: &str, surface: &str) -> io::Result<()> {
        if self.history.get(&id).is_some_and(|h| h.accepted.is_some()) {
            self.append(id, name, surface, "rejected", Some("conflict"))?;
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "This request id has already been accepted; look up its receipt",
            ));
        }
        self.append(id, name, surface, "accepted", None)?;
        self.active.insert(id);
        Ok(())
    }
    pub fn end(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        error: Option<&str>,
    ) -> io::Result<()> {
        self.active.remove(&id);
        self.append(
            id,
            name,
            surface,
            if error.is_some() { "error" } else { "ok" },
            error,
        )
    }
    fn append(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        outcome: &str,
        error: Option<&str>,
    ) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::other("The receipt journal needs recovery"));
        }
        let e = Entry {
            v: 3,
            at: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            request_id: id,
            command: name.into(),
            outcome: outcome.into(),
            surface: surface.into(),
            error_code: error.map(String::from),
        };
        let mut bytes = serde_json::to_vec(&e)?;
        bytes.push(b'\n');
        // If write or fsync fails, its outcome is ambiguous. Stop appending until reopened.
        self.writable = false;
        self.file.write_all(&bytes)?;
        self.file.sync_data()?;
        Self::index(&mut self.history, e)?;
        self.writable = true;
        Ok(())
    }
    pub fn contains(&self, id: Uuid) -> bool {
        self.history.contains_key(&id)
    }
    pub fn lookup(&self, id: Uuid) -> Value {
        let h = self.history.get(&id);
        let accepted = h.and_then(|v| v.accepted.as_ref());
        let settled = h.and_then(|v| v.settled.as_ref());
        let rejected = h.and_then(|v| v.rejected.as_ref());
        let e = settled.or(accepted).or(rejected);
        let status = e.map_or("not_found", |v| v.outcome.as_str());
        json!({"requestId":id,"journalSince":null,"state":status,"command":e.map(|v|&v.command),
            "running":self.active.contains(&id),"acceptedAt":accepted.map(|e|&e.at),
            "settledAt":settled.map(|e|&e.at),"decideBy":null,"receipt":settled.or(accepted).or(rejected),
            "summary":match status{"ok"=>"The action succeeded.","error"=>"The action failed.","accepted"=>"Accepted; the final outcome is unconfirmed.","rejected"=>"The action was rejected.",_=>"No receipt was found."}})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_lookup_survives_a_replayed_id_and_restart() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let mut ledger = Ledger::open(tmp.path())?;
        ledger.begin(id, "chat.send", "cli")?;
        ledger.end(id, "chat.send", "cli", None)?;
        drop(ledger);
        let mut ledger = Ledger::open(tmp.path())?;
        assert_eq!(
            ledger.begin(id, "chat.send", "cli").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(ledger.lookup(id)["state"], "ok");
        Ok(())
    }
}
