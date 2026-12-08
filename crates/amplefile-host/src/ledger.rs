//! An act is admitted once. A crash between admission and completion leaves an
//! observable, unresolved receipt, never an excuse to repeat the effect.
use crate::receipt_journal::{Journal, background_read};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    io::{self, BufRead, BufReader},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn cli_surface() -> String {
    "cli".into()
}
fn receipt_version() -> u8 {
    3
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    #[serde(default = "receipt_version")]
    v: u8,
    pub(super) at: String,
    request_id: Uuid,
    command: String,
    outcome: String,
    #[serde(default = "cli_surface")]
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
    dir: PathBuf,
    imported: Option<PathBuf>,
    imported_since: Option<String>,
    journals: [Journal; 2],
    history: HashMap<Uuid, History>,
    writable: bool,
    active: HashSet<Uuid>,
}
impl Ledger {
    pub fn open(dir: &Path) -> io::Result<Self> {
        let mut history = HashMap::new();
        let mut visit = |e| Self::index(&mut history, e);
        let journals = [
            Journal::open(dir, "act", &mut visit)?,
            Journal::open(dir, "act-reads", &mut visit)?,
        ];
        fs::File::open(dir)?.sync_all()?;
        Ok(Self {
            dir: dir.to_owned(),
            imported: None,
            imported_since: None,
            journals,
            history,
            writable: true,
            active: HashSet::new(),
        })
    }
    fn index(history: &mut HashMap<Uuid, History>, e: Entry) {
        let h = history.entry(e.request_id).or_default();
        match e.outcome.as_str() {
            "accepted" if h.accepted.is_none() => h.accepted = Some(e),
            "ok" | "error" if h.settled.is_none() => h.settled = Some(e),
            "rejected" => h.rejected = Some(e),
            _ => {}
        }
    }
    /// Import an earlier native development profile without changing its old journals.
    /// Its rotated generation can begin with a terminal row whose admission aged out.
    pub fn import_prior(&mut self, directory: &Path) -> io::Result<()> {
        self.imported = Some(directory.to_owned());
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
            let mut first = true;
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
                if first && name.ends_with(".1.jsonl") {
                    if self
                        .imported_since
                        .as_ref()
                        .is_none_or(|previous| &e.at > previous)
                    {
                        self.imported_since = Some(e.at.clone());
                    }
                    first = false;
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
    pub fn reject_parent(&mut self, id: Uuid, name: &str, surface: &str, task: Uuid) -> io::Result<()> {
        self.append(id, name, surface, "rejected", Some("conflict"), Some(&json!({"parentTaskId":task})))
    }
    pub fn begin(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        parent: Option<Uuid>,
    ) -> io::Result<()> {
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
        let context = parent.map(|task| json!({"parentTaskId":task}));
        self.append(id, name, surface, "accepted", None, context.as_ref())?;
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
        let written = self.append(
            id,
            name,
            surface,
            if error.is_some() { "error" } else { "ok" },
            error,
            output,
        );
        self.active.remove(&id);
        written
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
        let mut fields = output
            .map(|data| receipt_fields(name, data))
            .unwrap_or_default();
        if let Some(parent) = self
            .history
            .get(&id)
            .and_then(|h| h.accepted.as_ref())
            .and_then(|e| e.fields.get("parentTaskId"))
        {
            fields.insert("parentTaskId".into(), parent.clone());
        }
        let e = Entry {
            v: 3,
            at: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            request_id: id,
            command: name.into(),
            outcome: outcome.into(),
            surface: surface.into(),
            error_code: error.map(String::from),
            fields,
        };
        let mut bytes = serde_json::to_vec(&e)?;
        bytes.push(b'\n');
        // If write or fsync fails, its outcome is ambiguous. Stop appending until reopened.
        self.writable = false;
        let lane = usize::from(background_read(name));
        // Never discard a generation while an admitted action is still running.
        if self.active.is_empty() && self.journals[lane].rotate_if_due()? {
            let mut retained = Self::open(&self.dir)?;
            if let Some(directory) = &self.imported {
                retained.import_prior(directory)?;
            }
            *self = retained;
            self.writable = false;
        }
        self.journals[lane].append(&bytes)?;
        Self::index(&mut self.history, e);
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
        let since = self
            .journals
            .iter()
            .filter_map(|j| j.since.as_ref())
            .chain(self.imported_since.as_ref())
            .max();
        let receipt = e.map(|entry| {
            let mut value = json!(entry);
            value.as_object_mut().unwrap().remove("v");
            value
        });
        json!({"requestId":id,"journalSince":since,"state":status,"command":e.map(|v|&v.command),
            "running":self.active.contains(&id),"acceptedAt":accepted.map(|e|&e.at),
            "settledAt":settled.map(|e|&e.at),"decideBy":null,"receipt":receipt,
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
    let safety = text(&["/safetyCheckpointId", "/restored/safetyCheckpointId"]);
    let checkpoint = text(&["/checkpointId"]).or_else(|| match name {
        "history.save" => text(&["/checkpoint/checkpointId"]),
        "history.restore-file"
        | "files.move"
        | "files.rename"
        | "files.delete"
        | "recently-deleted.restore" => safety,
        _ => None,
    });
    for (field, value) in [
        ("parentTaskId", text(&["/parentTaskId"])),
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
        "files.mkdir" | "files.create" => text(&["/path"]).map(|v| ("created-path", v.into())),
        "files.rename" => text(&["/priorName"]).map(|v| ("entry-name", v.into())),
        "chat.handoff" => text(&["/checkpointId"]).map(|v| ("checkpoint", v.into())),
        "automations.enable" => {
            text(&["/automationId", "/declaration/id"]).map(|v| ("automation-id", v.into()))
        }
        "connected-folders.appearance.apply" | "connected-folders.appearance.reset" => Some((
            "appearance-ref",
            text(&["/priorAppearanceRef"]).unwrap_or("none").into(),
        )),
        "connected-folders.appearance.undo" => Some((
            "appearance-ref",
            text(&["/displacedAppearanceRef"]).unwrap_or("none").into(),
        )),
        "recently-deleted.restore" if data["restored"]["kind"] == "connected-folder" => {
            text(&["/restored/connectedFolderRoot"]).map(|v| ("connected-folder-root", v.into()))
        }
        "chat.rename" => text(&["/priorTitle"]).map(|v| ("chat-title", v.to_owned())),
        "connected-folders.rename" => {
            text(&["/priorName"]).map(|v| ("connected-folder-name", v.to_owned()))
        }
        "connected-folders.unregister" => text(&["/connectedFolder/connectedFolderRoot"])
            .map(|v| ("connected-folder-root", v.to_owned())),
        "connected-folders.delete" => {
            text(&["/recentlyDeleted/entryId", "/recentlyDeleted/0/entryId"])
                .map(|v| ("recently-deleted-entry", v.to_owned()))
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
        ledger.begin(id, "chat.send", "cli", None)?;
        ledger.end(id, "chat.send", "cli", None, None)?;
        drop(ledger);
        let mut ledger = Ledger::open(tmp.path())?;
        assert_eq!(
            ledger
                .begin(id, "chat.send", "cli", None)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(ledger.lookup(id)["state"], "ok");
        Ok(())
    }
    #[test]
    fn reads_rotate_independently_and_report_the_retained_window() -> io::Result<()> {
        use std::io::Write;
        let tmp = tempfile::tempdir()?;
        let prior = Uuid::new_v4();
        let old = Uuid::new_v4();
        let act = Uuid::new_v4();
        let row = |id, command: &str, at: &str| {
            json!({"v":3,"at":at,"requestId":id,"command":command,"outcome":"accepted","surface":"cli"}).to_string()+"\n"
        };
        fs::write(
            tmp.path().join("act.jsonl"),
            row(act, "files.move", "2026-01-01T00:00:00.000Z"),
        )?;
        fs::write(
            tmp.path().join("act-reads.1.jsonl"),
            row(prior, "chat.status", "2026-01-02T00:00:00.000Z"),
        )?;
        let input = row(old, "chat.status", "2026-02-01T00:00:00.000Z");
        let mut combined = input.repeat(8 * 1024 * 1024 / input.len() + 1);
        combined.push_str("torn partial row");
        fs::write(tmp.path().join("act-reads.jsonl"), combined)?;
        let mut j = Ledger::open(tmp.path())?;
        let read = Uuid::new_v4();
        j.begin(read, "receipts.show", "cli", None)?;
        j.end(read, "receipts.show", "cli", None, None)?;
        assert_eq!(j.lookup(act)["state"], "accepted");
        assert_eq!(j.lookup(prior)["state"], "not_found");
        assert_eq!(j.lookup(old)["journalSince"], "2026-02-01T00:00:00.000Z");
        assert_eq!(j.lookup(read)["state"], "ok");
        assert_eq!(Ledger::open(tmp.path())?.lookup(read)["state"], "ok");
        // A writer never admits work on ambiguous complete records.
        let mut file = OpenOptions::new()
            .append(true)
            .open(tmp.path().join("act.jsonl"))?;
        file.write_all(b"broken\n")?;
        assert!(Ledger::open(tmp.path()).is_err());
        Ok(())
    }

    #[test]
    fn release_ids_keep_their_outcome_and_undo_through_upgrade() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let prior = json!({"v":3,"at":"2026-01-01T00:00:00.000Z","requestId":id,"command":"files.create","outcome":"ok","connectedFolderId":"space-0123456789abcdef","undoRef":{"kind":"created-path","value":"notes"}});
        fs::write(tmp.path().join("act.1.jsonl"), prior.to_string() + "\n")?;
        let mut ledger = Ledger::open(tmp.path())?;
        assert_eq!(
            ledger
                .begin(id, "files.create", "cli", None)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(ledger.lookup(id)["receipt"]["undoRef"], prior["undoRef"]);
        let created = Uuid::new_v4();
        ledger.begin(created, "files.create", "cli", None)?;
        ledger.end(
            created,
            "files.create",
            "cli",
            None,
            Some(&json!({"path":"daybook"})),
        )?;
        assert_eq!(
            ledger.lookup(created)["receipt"]["undoRef"],
            json!({"kind":"created-path","value":"daybook"})
        );
        Ok(())
    }
}
