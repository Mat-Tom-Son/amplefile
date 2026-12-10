//! An act is admitted once. A crash between admission and completion leaves an
//! observable, unresolved receipt, never an excuse to repeat the effect.
use crate::{
    Surface,
    receipt_journal::{Journal, background_read, scan_retired},
    wire::Response,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};
use uuid::Uuid;

fn receipt_version() -> u8 {
    3
}

#[derive(Clone, Copy)]
pub(super) struct Admission {
    pub(super) surface: Surface,
    pub(super) expires: Option<Instant>,
}

impl From<Surface> for Admission {
    fn from(surface: Surface) -> Self {
        Self {
            surface,
            expires: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    #[serde(default = "receipt_version")]
    v: u8,
    pub(super) at: String,
    request_id: String,
    command: String,
    outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    #[serde(default, flatten)]
    fields: serde_json::Map<String, Value>,
}
#[derive(Default)]
struct History {
    admitted: bool,
    accepted: Option<Entry>,
    settled: Option<Entry>,
    rejected: Option<Entry>,
}
pub struct Ledger {
    dir: PathBuf,
    imported: Option<PathBuf>,
    imported_since: Option<(DateTime<Utc>, String)>,
    imported_damage: Option<DateTime<Utc>>,
    journals: [Journal; 2],
    history: HashMap<String, History>,
    active: HashSet<Uuid>,
}
impl Ledger {
    pub fn open(dir: &Path) -> crate::HostResult<Self> {
        let mut history = HashMap::new();
        let mut visit = |record| Self::observe(&mut history, record);
        let journals = [
            Journal::open(dir, "act", &mut visit)?,
            Journal::open(dir, "act-reads", &mut visit)?,
        ];
        fs::File::open(dir)?.sync_all()?;
        Ok(Self {
            dir: dir.to_owned(),
            imported: None,
            imported_since: None,
            imported_damage: None,
            journals,
            history,
            active: HashSet::new(),
        })
    }
    fn observe(history: &mut HashMap<String, History>, record: Value) {
        if record["outcome"] == "accepted"
            && let Some(id) = record["requestId"].as_str()
        {
            let id = id
                .parse::<Uuid>()
                .map_or_else(|_| id.to_owned(), |uuid| uuid.to_string());
            history.entry(id).or_default().admitted = true;
        }
        if let Ok(entry) = serde_json::from_value(record) {
            Self::index(history, entry);
        }
    }

    fn index(history: &mut HashMap<String, History>, e: Entry) {
        let id = e
            .request_id
            .parse::<Uuid>()
            .map_or_else(|_| e.request_id.clone(), |uuid| uuid.to_string());
        let h = history.entry(id).or_default();
        h.admitted |= e.outcome == "accepted";
        match e.outcome.as_str() {
            "accepted" if h.accepted.is_none() => h.accepted = Some(e),
            "ok" | "error" if h.settled.is_none() => h.settled = Some(e),
            "rejected" => h.rejected = Some(e),
            _ => {}
        }
    }
    /// Import an earlier native development profile without changing its old journals.
    /// Its rotated generation can begin with a terminal row whose admission aged out.
    pub fn import_prior(&mut self, directory: &Path) -> crate::HostResult<()> {
        self.imported = Some(directory.to_owned());
        let mut history = HashMap::new();
        for name in [
            "act.1.jsonl",
            "act.jsonl",
            "act-reads.1.jsonl",
            "act-reads.jsonl",
        ] {
            let scanned = scan_retired(&directory.join(name), &mut |record| {
                Self::observe(&mut history, record);
            })?;
            self.imported_damage = self.imported_damage.max(scanned.damaged_until);
            if name.ends_with(".1.jsonl") {
                self.imported_since = self.imported_since.take().max(scanned.first);
            }
        }

        for (id, prior) in history {
            let current = self.history.entry(id).or_default();
            current.admitted |= prior.admitted;
            current.accepted = current.accepted.take().or(prior.accepted);
            current.settled = current.settled.take().or(prior.settled);
            current.rejected = current.rejected.take().or(prior.rejected);
        }
        Ok(())
    }
    #[cfg(test)]
    fn begin(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        parent: Option<Uuid>,
    ) -> crate::HostResult<()> {
        self.admit(
            id,
            name,
            surface,
            parent.map(|id| id.to_string()).as_deref(),
            |_| true,
            None,
        )?;
        Ok(())
    }

    pub(super) fn admit(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        parent: Option<&str>,
        accepting: impl FnOnce(Uuid) -> bool,
        expires: Option<Instant>,
    ) -> crate::HostResult<Option<Uuid>> {
        self.verify_admission(id, name, surface)?;
        let task = self.resolve_parent(id, name, surface, parent, accepting)?;
        if expires.is_some_and(|deadline| Instant::now() >= deadline) {
            let _ = self.append(
                id,
                name,
                surface,
                "rejected",
                Some("timeout"),
                Some(&json!({"detail": "waited too long behind other commands"})),
            );
            return Err(crate::HostError::with_kind(
                io::ErrorKind::TimedOut,
                "AmpleFile was busy with other commands for more than 5 minutes, so this command was not run. Run it again.",
            ));
        }
        let context = task.map(|task| json!({"parentTaskId":task}));
        self.append(id, name, surface, "accepted", None, context.as_ref())
            .map_err(|_| {
                io::Error::other(
                    "AmpleFile could not record the act receipt, so the command was not run.",
                )
            })?;
        self.active.insert(id);
        Ok(task)
    }
    fn verify_admission(&mut self, id: Uuid, name: &str, surface: &str) -> crate::HostResult<()> {
        if self
            .journals
            .iter()
            .filter_map(|journal| journal.damaged_until)
            .chain(self.imported_damage)
            .any(|until| Utc::now() < until)
        {
            return Err(crate::HostError::failure(
                "AmpleFile could not verify the act receipt journal.",
            ));
        }
        if let Some(h) = self.history.get(&id.to_string())
            && (h.admitted || h.settled.is_some())
        {
            let ran = h.accepted.as_ref().map_or(String::new(), |accepted| {
                let verb = accepted.command.replace('.', " ");
                let outcome = h.settled.as_ref().map_or_else(
                    || format!("started at {}", accepted.at),
                    |settled| format!("{} at {}", settled.outcome, settled.at),
                );
                format!(" ({verb}, {outcome})")
            });
            let _ = self.append(
                id,
                name,
                surface,
                "rejected",
                Some("conflict"),
                Some(&json!({"detail":"duplicate act request id"})),
            );
            return Err(crate::HostError::with_kind(
                io::ErrorKind::AlreadyExists,
                format!(
                    "This act request id was already executed{ran}, so it was not run again. '{} receipts show --id {id}' shows its receipt; send the command with a new --request-id to run it again.",
                    amplefile_core::identity::CLI_COMMAND
                ),
            ));
        }
        Ok(())
    }

    fn resolve_parent(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        parent: Option<&str>,
        accepting: impl FnOnce(Uuid) -> bool,
    ) -> crate::HostResult<Option<Uuid>> {
        let Some(raw) = parent else {
            return Ok(None);
        };
        if let Some(task) = raw.parse::<Uuid>().ok().filter(|id| accepting(*id)) {
            return Ok(Some(task));
        }

        let _ = self.append(
            id,
            name,
            surface,
            "rejected",
            Some("conflict"),
            Some(&json!({"parentTaskId":raw, "detail":"inactive AmpleFile Agent parent"})),
        );
        Err(crate::HostError::with_kind(
            io::ErrorKind::AlreadyExists,
            "The AmpleFile Agent request named by --parent-task is no longer active.",
        ))
    }

    pub fn end(
        &mut self,
        id: Uuid,
        name: &str,
        surface: &str,
        error: Option<&str>,
        output: Option<&Value>,
    ) -> crate::HostResult<()> {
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
    ) -> crate::HostResult<()> {
        let mut fields = output
            .map(|data| receipt_fields(name, data))
            .unwrap_or_default();
        if matches!(outcome, "ok" | "error")
            && let Some(parent) = self
                .history
                .get(&id.to_string())
                .and_then(|h| h.accepted.as_ref())
                .and_then(|e| e.fields.get("parentTaskId"))
        {
            fields.insert("parentTaskId".into(), parent.clone());
        }
        if matches!(outcome, "error" | "rejected")
            && let Some(detail) = output.and_then(|value| value["detail"].as_str())
        {
            let detail: String = detail.chars().take(2048).map(|c| {
                if matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                    '\u{fffd}'
                } else {
                    c
                }
            }).collect();
            fields.insert("detail".into(), detail.into());
        }
        if outcome == "ok"
            && surface == "main-window"
            && name == "files.delete"
            && let Some(folder) = fields.get("connectedFolderId").and_then(Value::as_str)
        {
            let recovery = fields
                .get("undoRef")
                .and_then(|reference| reference["value"].as_str());
            if let Some(id) = recovery {
                let kind = if fields["undoRef"]["kind"] == "recently-deleted-entry" {
                    "trash"
                } else {
                    "checkpoint"
                };
                fields.insert(
                    "detail".into(),
                    format!("Connected Folder {folder}; {kind} {id}").into(),
                );
            }
        }
        let e = Entry {
            v: 3,
            at: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
            request_id: id.to_string(),
            command: name.into(),
            outcome: outcome.into(),
            surface: Some(surface.into()),
            error_code: error.map(String::from),
            fields,
        };
        let mut bytes = serde_json::to_vec(&e)?;
        bytes.push(b'\n');
        let lane = usize::from(background_read(name));
        // Never discard a generation while an admitted action is still running.
        if self.active.is_empty() && self.journals[lane].rotate_if_due()? {
            let mut retained = Self::open(&self.dir)?;
            if let Some(directory) = &self.imported {
                retained.import_prior(directory)?;
            }
            *self = retained;
        }
        self.journals[lane].append(&bytes)?;
        Self::index(&mut self.history, e);
        Ok(())
    }
    pub fn contains(&self, id: Uuid) -> bool {
        self.history.contains_key(&id.to_string())
    }
    pub fn lookup(&self, id: &str) -> Value {
        let h = self.history.get(id);
        let accepted = h.and_then(|v| v.accepted.as_ref());
        let settled = h.and_then(|v| v.settled.as_ref());
        let rejected = h.and_then(|v| v.rejected.as_ref());
        let entry = settled.or(accepted).or(rejected);
        let unknown_admission =
            accepted.is_none() && settled.is_none() && h.is_some_and(|h| h.admitted);
        let state = if unknown_admission {
            "accepted"
        } else {
            entry.map_or("not_found", |v| v.outcome.as_str())
        };
        let entry = entry.filter(|_| !unknown_admission);
        let since = self
            .journals
            .iter()
            .filter_map(|journal| journal.since.as_ref())
            .chain(self.imported_since.as_ref())
            .max()
            .map(|(_, raw)| raw);
        let active = id.parse().is_ok_and(|uuid| self.active.contains(&uuid));
        let running = if state == "accepted"
            && accepted
                .is_some_and(|e| matches!(e.surface.as_deref(), Some("main-window" | "popover")))
        {
            None
        } else {
            Some(active)
        };
        let summary = receipt_summary(entry, running, since.map(String::as_str), unknown_admission);
        let receipt = entry.map(|entry| {
            let mut value = json!(entry);
            if let Some(fields) = value.as_object_mut() {
                fields.remove("v");
            }
            value
        });
        json!({"requestId":id,"journalSince":since,"state":state,"command":entry.map(|v|&v.command),
            "running":running,"acceptedAt":accepted.map(|e|&e.at),
            "settledAt":settled.or(rejected.filter(|_| state == "rejected")).map(|e|&e.at),"decideBy":null,
            "receipt":receipt,"summary":summary})
    }
}
fn receipt_summary(
    entry: Option<&Entry>,
    running: Option<bool>,
    since: Option<&str>,
    unknown_admission: bool,
) -> String {
    if unknown_admission {
        "AmpleFile accepted this request id. Its command or outcome could not be read. Check what it changed before running it again.".into()
    } else if let Some(e) = entry {
        let verb = e.command.replace('.', " ");
        match e.outcome.as_str() {
            "ok" => format!("{verb} ran and succeeded at {}.", e.at),
            "error" => {
                let error = e
                    .error_code
                    .as_ref()
                    .map_or(String::new(), |code| format!(" ({code})"));
                format!(
                    "{verb} ran and failed at {}{error}. It is not retried on its own.",
                    e.at
                )
            }
            "accepted" => match running {
                Some(true) => format!(
                    "{verb} is running: AmpleFile started it at {} and has not recorded how it ended yet.",
                    e.at
                ),
                Some(false) => format!(
                    "{verb} started at {}, but AmpleFile recorded no outcome and is no longer running it: it was interrupted, or its outcome could not be written. Check what it changes before running it again.",
                    e.at
                ),
                None => {
                    let surface = if e.surface.as_deref() == Some("popover") {
                        "menu-bar popover"
                    } else {
                        "window"
                    };
                    format!(
                        "{verb} started at {} from the {surface}; no outcome is recorded yet.",
                        e.at
                    )
                }
            },
            _ => {
                let reason = e
                    .fields
                    .get("detail")
                    .and_then(Value::as_str)
                    .or(e.error_code.as_deref())
                    .unwrap_or("refused");
                format!(
                    "AmpleFile refused {verb} at {} without running it ({reason}). Nothing changed.",
                    e.at
                )
            }
        }
    } else if let Some(since) = since {
        format!(
            "No receipt for this request id since {since}, where the receipt journal begins, and nothing is waiting to run under it: if it was sent after that, it never ran."
        )
    } else {
        "No receipt for this request id, and nothing is waiting to run under it: it never ran."
            .into()
    }
}

/// Check replay before resolving a request's file-backed arguments. Admission
/// repeats the check after the I/O, so concurrent callers cannot both run.
pub(super) fn preflight(
    ledger: &Mutex<Ledger>,
    id: Uuid,
    name: &str,
    surface: Surface,
    prepare: impl FnOnce() -> io::Result<()>,
) -> Result<(), Response> {
    let verified = ledger
        .lock()
        .map_err(|_| io::Error::other("Receipt journal unavailable"))
        .and_then(|mut ledger| {
            ledger
                .verify_admission(id, name, surface.label())
                .map_err(Into::into)
        });
    if let Err(error) = verified {
        let mut reply = Response::from_result::<()>(Err(error.into()));
        if let Response::Error { receipt_id, .. } = &mut reply
            && ledger.lock().is_ok_and(|ledger| ledger.contains(id))
        {
            *receipt_id = Some(id);
        }
        return Err(reply);
    }
    prepare().map_err(|error| Response::from_result::<()>(Err(error.into())))
}

pub(super) fn perform<T: Serialize>(
    ledger: &Mutex<Ledger>,
    id: Uuid,
    name: &str,
    admission: Admission,
    parent: Option<&str>,
    accepting: impl FnOnce(Uuid) -> bool,
    effect: impl FnOnce(Option<Uuid>) -> io::Result<T>,
) -> Response {
    let surface = admission.surface.label();
    let journal = || {
        ledger
            .lock()
            .map_err(|_| io::Error::other("Receipt journal unavailable"))
    };
    let mut outcome_recorded = true;
    let result = (|| {
        let task = journal()?.admit(id, name, surface, parent, accepting, admission.expires)?;
        let result =
            effect(task).and_then(|data| serde_json::to_value(data).map_err(io::Error::other));
        let error = result.as_ref().err().map(|e| match e.kind() {
            io::ErrorKind::AlreadyExists | io::ErrorKind::WouldBlock => "conflict",
            io::ErrorKind::NotFound => "notFound",
            io::ErrorKind::InvalidInput => "usage",
            _ => "unavailable",
        });
        let failed = result
            .as_ref()
            .err()
            .map(|error| json!({"detail":error.to_string()}));
        outcome_recorded = journal()
            .and_then(|mut ledger| {
                ledger
                    .end(
                        id,
                        name,
                        surface,
                        error,
                        result.as_ref().ok().or(failed.as_ref()),
                    )
                    .map_err(Into::into)
            })
            .is_ok();
        result
    })();
    let mut response = match result {
        Ok(data) if !outcome_recorded => Response::with_receipt_warning(&data),
        result => Response::from_result(result.map_err(crate::HostError::from)),
    };
    if let Response::Error { receipt_id, .. } = &mut response
        && ledger.lock().is_ok_and(|ledger| ledger.contains(id))
    {
        *receipt_id = Some(id);
    }
    response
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
        "chat.rename" | "agent.chat.rename" => {
            text(&["/priorTitle"]).map(|v| ("chat-title", v.to_owned()))
        }
        "agent.chat.delete" => {
            text(&["/recentlyDeleted/entryId"]).map(|v| ("recently-deleted-entry", v.to_owned()))
        }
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
        "chat.archive" | "chat.resume" => {
            let v = if data["priorLifecycle"]["archivedAt"].is_string() {
                "archived".into()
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
    fn a_queued_cli_act_that_expires_before_admission_can_be_retried_once() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let target = tmp.path().join("sent");
        let ledger = Mutex::new(Ledger::open(tmp.path())?);
        let expired = Admission {
            surface: Surface::Cli,
            expires: Some(Instant::now()),
        };
        let run = |ledger: &Mutex<Ledger>, admission, bytes: &[u8]| {
            perform(
                ledger,
                id,
                "files.create",
                admission,
                None,
                |_| true,
                |_| fs::write(&target, bytes),
            )
            .into_result::<()>()
        };
        let error = run(&ledger, expired, b"expired").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(!target.exists());
        drop(ledger);

        let ledger = Mutex::new(Ledger::open(tmp.path())?);
        let receipt = ledger.lock().unwrap().lookup(&id.to_string());
        assert_eq!(receipt["state"], "rejected");
        assert_eq!(receipt["receipt"]["errorCode"], "timeout");
        assert!(receipt["acceptedAt"].is_null());

        run(&ledger, Surface::Cli.into(), b"accepted")?;
        let error = run(&ledger, Surface::Cli.into(), b"replayed").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(target)?, b"accepted");
        Ok(())
    }

    #[test]
    fn damaged_complete_lines_delay_admission_based_on_the_next_date_or_mtime() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("act.jsonl");
        let id = Uuid::new_v4();
        let older = chrono::Utc::now() - chrono::Duration::minutes(7);
        let row = json!({"v":3,"at":older.to_rfc3339(),"requestId":id,"command":"chat.send","outcome":"accepted"});
        fs::write(&path, format!("broken\n{row}\n"))?;
        let mut ledger = Ledger::open(tmp.path())?;
        assert_eq!(ledger.lookup(&id.to_string())["state"], "accepted");
        ledger.begin(Uuid::new_v4(), "chat.send", "cli", None)?;
        fs::write(&path, format!("{row}\nbroken\n"))?;
        let mut ledger = Ledger::open(tmp.path())?;
        assert_eq!(ledger.lookup(&id.to_string())["state"], "accepted");
        assert_eq!(
            ledger
                .begin(Uuid::new_v4(), "chat.send", "cli", None)
                .unwrap_err()
                .to_string(),
            "AmpleFile could not verify the act receipt journal."
        );
        let file = fs::File::options().write(true).open(path)?;
        file.set_modified(std::time::SystemTime::from(older))?;
        Ledger::open(tmp.path())?
            .begin(Uuid::new_v4(), "chat.send", "cli", None)
            .map_err(Into::into)
    }

    #[test]
    fn torn_terminal_write_preserves_both_effect_results_and_future_admission() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let ledger = Mutex::new(Ledger::open(tmp.path())?);
        let ok = Uuid::new_v4();
        let response = perform(
            &ledger,
            ok,
            "files.create",
            Surface::Cli.into(),
            None,
            |_| true,
            |_| {
                ledger.lock().unwrap().journals[0].fail_next_append = true;
                Ok(json!({"path":"created"}))
            },
        );
        assert!(
            matches!(response.decode::<Value>()?, Response::SuccessWithReceiptWarning(data) if data["path"] == "created")
        );
        let failed = Uuid::new_v4();
        let response = perform(
            &ledger,
            failed,
            "files.create",
            Surface::Cli.into(),
            None,
            |_| true,
            |_| {
                ledger.lock().unwrap().journals[0].fail_next_append = true;
                Err::<Value, _>(io::Error::new(
                    io::ErrorKind::NotFound,
                    "The source is missing.",
                ))
            },
        );
        let error = response.into_result::<Value>().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(error.to_string(), "The source is missing.");

        let next = Uuid::new_v4();
        perform(
            &ledger,
            next,
            "files.create",
            Surface::Cli.into(),
            None,
            |_| true,
            |_| Ok(()),
        )
        .into_result::<()>()?;
        drop(ledger);
        let reopened = Ledger::open(tmp.path())?;
        assert_eq!(reopened.lookup(&ok.to_string())["state"], "accepted");
        assert_eq!(reopened.lookup(&failed.to_string())["state"], "accepted");
        assert_eq!(reopened.lookup(&next.to_string())["state"], "ok");
        Ok(())
    }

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
        assert_eq!(ledger.lookup(&id.to_string())["state"], "ok");
        Ok(())
    }
    #[test]
    fn reads_rotate_independently_and_report_the_retained_window() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let prior = Uuid::new_v4();
        let old = Uuid::new_v4();
        let act = Uuid::new_v4();
        let row = |id, command: &str, at: &str| {
            json!({
                "v": 3,
                "at": at,
                "requestId": id,
                "command": command,
                "outcome": "accepted",
                "surface": "cli"
            })
            .to_string()
                + "\n"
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
        assert_eq!(j.lookup(&act.to_string())["state"], "accepted");
        assert_eq!(j.lookup(&prior.to_string())["state"], "not_found");
        assert_eq!(
            j.lookup(&old.to_string())["journalSince"],
            "2026-02-01T00:00:00.000Z"
        );
        assert_eq!(j.lookup(&read.to_string())["state"], "ok");
        assert_eq!(
            Ledger::open(tmp.path())?.lookup(&read.to_string())["state"],
            "ok"
        );
        Ok(())
    }

    #[test]
    fn release_ids_keep_their_outcome_and_undo_through_upgrade() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let prior = json!({
            "v": 3,
            "at": "2026-01-01T00:00:00.000Z",
            "requestId": id,
            "command": "files.create",
            "outcome": "ok",
            "connectedFolderId": "space-0123456789abcdef",
            "undoRef": {
                "kind": "created-path",
                "value": "notes"
            }
        });
        fs::write(tmp.path().join("act.1.jsonl"), prior.to_string() + "\n")?;
        let mut ledger = Ledger::open(tmp.path())?;
        assert_eq!(
            ledger
                .begin(id, "files.create", "cli", None)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            ledger.lookup(&id.to_string())["receipt"]["undoRef"],
            prior["undoRef"]
        );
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
            ledger.lookup(&created.to_string())["receipt"]["undoRef"],
            json!({"kind":"created-path","value":"daybook"})
        );
        Ok(())
    }
}
