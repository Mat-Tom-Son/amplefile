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
    #[serde(default, flatten)]
    fields: serde_json::Map<String, Value>,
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
    /// Import the release's retained act IDs without changing the source profile.
    /// Its rotated generation can begin with a terminal row whose admission aged out.
    pub fn import_release(&mut self, state: &Path) -> io::Result<()> {
        let directory = state.join("cli/receipts");
        for name in [
            "act.1.jsonl",
            "act.jsonl",
            "act-reads.1.jsonl",
            "act-reads.jsonl",
        ] {
            let file = match OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(directory.join(name))
            {
                Ok(f) => f,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 || !line.ends_with('\n') {
                    break;
                }
                let v: Value = serde_json::from_str(&line)?;
                let Some(id) = v["requestId"].as_str().and_then(|v| v.parse::<Uuid>().ok()) else {
                    continue;
                };
                let mut e = Entry {
                    v: 3,
                    at: v["at"]
                        .as_str()
                        .ok_or_else(|| io::Error::other("Invalid receipt date."))?
                        .into(),
                    request_id: id,
                    command: v["command"]
                        .as_str()
                        .ok_or_else(|| io::Error::other("Invalid receipt command."))?
                        .into(),
                    outcome: v["outcome"].as_str().unwrap_or_default().into(),
                    surface: v["surface"].as_str().unwrap_or("cli").into(),
                    error_code: v["errorCode"].as_str().map(str::to_owned),
                    fields: Default::default(),
                };
                for key in [
                    "connectedFolderId",
                    "conversationId",
                    "taskId",
                    "checkpointId",
                    "parentTaskId",
                    "undoRef",
                ] {
                    if let Some(value) = v.get(key) {
                        e.fields.insert(key.into(), value.clone());
                    }
                }
                let h = self.history.entry(id).or_default();
                match e.outcome.as_str() {
                    "accepted" if h.accepted.is_none() => h.accepted = Some(e),
                    "ok" | "error" if h.settled.is_none() => h.settled = Some(e),
                    "rejected" if h.rejected.is_none() => h.rejected = Some(e),
                    _ => {}
                }
            }
        }
        Ok(())
    }
    pub fn begin(&mut self, id: Uuid, name: &str, surface: &str) -> io::Result<()> {
        if self
            .history
            .get(&id)
            .is_some_and(|h| h.accepted.is_some() || h.settled.is_some())
        {
            self.append(id, name, surface, "rejected", Some("conflict"), None)?;
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "This request id has already been accepted; look up its receipt",
            ));
        }
        self.append(id, name, surface, "accepted", None, None)?;
        self.active.insert(id);
        Ok(())
    }
    pub fn end(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        error: Option<&str>,
        output: Option<&Value>,
    ) -> io::Result<()> {
        self.active.remove(&id);
        self.append(
            id,
            name,
            surface,
            if error.is_some() { "error" } else { "ok" },
            error,
            output,
        )
    }
    fn append(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        outcome: &str,
        error: Option<&str>,
        output: Option<&Value>,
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
            fields: output
                .map(|data| receipt_fields(name, data))
                .unwrap_or_default(),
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
fn receipt_fields(name: &str, data: &Value) -> serde_json::Map<String, Value> {
    let mut fields = serde_json::Map::new();
    let text = |paths: &[&str]| {
        paths
            .iter()
            .find_map(|p| data.pointer(p)?.as_str())
            .filter(|v| !v.is_empty())
    };
    let checkpoint = text(&[
        "/safetyCheckpointId",
        "/restored/safetyCheckpointId",
        "/checkpointId",
        "/checkpoint/checkpointId",
    ]);
    for (field, value) in [
        (
            "connectedFolderId",
            text(&["/connectedFolder/id", "/connectedFolderId"]),
        ),
        (
            "conversationId",
            text(&[
                "/conversationId",
                "/conversation/id",
                "/request/chat_id",
                "/request/chatId",
            ]),
        ),
        ("checkpointId", checkpoint),
        ("taskId", text(&["/taskId", "/task/taskId", "/request/id"])),
    ] {
        if let Some(value) = value {
            fields.insert(field.into(), json!(value));
        }
    }
    let reference = match name {
        "chat.rename" => text(&["/priorTitle"]).map(|v| ("chat-title", v.to_owned())),
        "connected-folders.rename" => {
            text(&["/priorName"]).map(|v| ("connected-folder-name", v.to_owned()))
        }
        "connected-folders.unregister" => text(&["/connectedFolder/connectedFolderRoot"])
            .map(|v| ("connected-folder-root", v.to_owned())),
        "connected-folders.delete" => {
            text(&["/recentlyDeleted/entryId"]).map(|v| ("recently-deleted-entry", v.to_owned()))
        }
        "files.delete" if data["recovery"]["kind"] == "recently-deleted" => {
            text(&["/recovery/entryId"]).map(|v| ("recently-deleted-entry", v.to_owned()))
        }
        "connected-folders.role.set" | "connected-folders.role.clear" => {
            let mut previous = data["previousRole"].clone();
            let value = if let Some(obj) = previous.as_object_mut() {
                obj.remove("version");
                obj.remove("updatedAt");
                previous.to_string()
            } else {
                "none".into()
            };
            Some(("role", value))
        }
        "chat.snooze" | "chat.archive" | "chat.resume" => {
            let v = if data["priorLifecycle"]["archivedAt"].is_string() {
                "archived".into()
            } else if let Some(t) = text(&["/priorLifecycle/snoozedUntil"]) {
                format!("snoozed:{t}")
            } else {
                "active".into()
            };
            Some(("chat-lifecycle", v))
        }
        _ => text(&["/safetyCheckpointId", "/restored/safetyCheckpointId"])
            .map(|v| ("safety-checkpoint", v.to_owned())),
    };
    if let Some((kind, value)) = reference {
        fields.insert("undoRef".into(), json!({"kind":kind,"value":value}));
    }
    fields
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
        ledger.end(id, "chat.send", "cli", None, None)?;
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
