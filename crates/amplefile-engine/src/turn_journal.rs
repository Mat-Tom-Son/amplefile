//! The installed desktop's machine-local turn journal remains readable across
//! an upgrade or rollback. The portable Chat is the complete text authority.
use crate::{TurnRecord, TurnStatus, lock, stamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
};

const COMPACT: u64 = 16 * 1024 * 1024;
const TERMINAL_LIMIT: usize = 1_000;

pub(super) struct Journal {
    path: PathBuf,
    compact_after: Mutex<u64>,
}
fn bounded(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut units = 0;
    for (i, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return &text[..i];
        }
    }
    text
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AttachmentRef<'a> {
    kind: &'a str,
    target: &'a str,
    name: &'a str,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DigestInput<'a> {
    content: &'a str,
    context_paths: Vec<&'a str>,
    actor_kind: Option<&'a str>,
    continued_from_ample_file_agent_task_id: Option<crate::Uuid>,
    ample_file_agent_attachments: Vec<AttachmentRef<'a>>,
}
fn digest(r: &TurnRecord) -> io::Result<String> {
    let mut input = DigestInput {
        content: &r.request.prompt,
        context_paths: vec![],
        actor_kind: r.actor_kind.as_deref(),
        continued_from_ample_file_agent_task_id: r.parent_agent_task,
        ample_file_agent_attachments: vec![],
    };
    for a in &r.attachments {
        if r.is_agent {
            input.ample_file_agent_attachments.push(AttachmentRef {
                kind: &a.kind,
                target: &a.target,
                name: &a.name,
            });
        } else {
            input.context_paths.push(&a.target);
        }
    }
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(&input)?)))
}
fn terminal(status: TurnStatus) -> &'static str {
    match status {
        TurnStatus::Running => "running",
        TurnStatus::Succeeded => "succeeded",
        TurnStatus::Failed => "failed",
        TurnStatus::Interrupted => "interrupted",
        TurnStatus::Stopped => "aborted",
    }
}
fn row(r: &TurnRecord, status: &str) -> io::Result<Value> {
    let mut row = json!({
        "schema": "amplefile.turn.v1",
        "turnId": r.request.id,
        "requestId": r.request.id,
        "requestDigest": digest(r)?,
        "userMessageId": r.user_message_id(),
        "userMessageCreatedAt": stamp(r.started_at_ms),
        "connectedFolderId": r.connected_folder_id.as_deref().unwrap_or("amplefile-agent"),
        "conversationId": r.request.chat_id,
        "actorKind": r.actor_kind.as_deref().unwrap_or("system"),
        "status": status,
        "userMessagePersisted": r.user_message_persisted,
        "acceptedAt": stamp(r.started_at_ms),
        "updatedAt": stamp(r.ended_at_ms.unwrap_or(r.started_at_ms)),
        "assistantText": bounded(&r.reply,2_000_000)
    });
    if r.status.is_terminal() {
        if !r.reply.is_empty() {
            row["messageId"] = r.assistant_message_id().into();
        }
        if let Some(ref error) = r.error {
            row["error"] = bounded(error, 2048).into();
        }
        if let Some(ref usage) = r.usage {
            row["usage"] = serde_json::to_value(usage)?;
        }
        if let Some(ref changes) = r.file_changes {
            row["fileChanges"] = serde_json::to_value(changes)?;
        }
    }
    Ok(row)
}
impl Journal {
    pub(super) fn open(base: &Path) -> io::Result<Self> {
        let dir = base.join("turns");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        if !dir.symlink_metadata()?.is_dir() {
            return Err(crate::invalid("Expected the profile's turns directory."));
        }
        let path = dir.join("turns.jsonl");
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600)
            .open(&path)?;
        if !file.metadata()?.is_file() {
            return Err(crate::invalid("Expected a regular turn journal."));
        }
        let len = file.metadata()?.len();
        if len > 0 {
            file.seek(SeekFrom::End(-1))?;
            let mut end = [0];
            std::io::Read::read_exact(&mut file, &mut end)?;
            if end[0] != b'\n' {
                // Locate only the final line. A partial append can be safely
                // discarded, while a complete last record needs its delimiter.
                let mut at = len;
                let start = loop {
                    if at == 0 {
                        break 0;
                    }
                    let n = at.min(8192) as usize;
                    at -= n as u64;
                    file.seek(SeekFrom::Start(at))?;
                    let mut buf = [0; 8192];
                    std::io::Read::read_exact(&mut file, &mut buf[..n])?;
                    if let Some(i) = buf[..n].iter().rposition(|b| *b == b'\n') {
                        break at + i as u64 + 1;
                    }
                };
                file.seek(SeekFrom::Start(start))?;
                if serde_json::from_reader::<_, Value>(&file)
                    .is_ok_and(|v| v["schema"] == "amplefile.turn.v1")
                {
                    file.write_all(b"\n")?;
                } else {
                    file.set_len(start)?;
                }
                file.sync_data()?;
            }
        }
        Ok(Self {
            path,
            compact_after: Mutex::new(COMPACT),
        })
    }
    pub(super) fn write(&self, r: &TurnRecord, status: &str) -> io::Result<()> {
        if r.compaction || (!r.is_agent && r.connected_folder_id.is_none()) {
            return Ok(());
        }
        let mut limit = lock(&self.compact_after);
        let mut f = OpenOptions::new()
            .append(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&self.path)?;
        let mut bytes = serde_json::to_vec(&row(r, status)?)?;
        bytes.push(b'\n');
        f.write_all(&bytes)?;
        f.sync_data()?;
        if f.metadata()?.len() > *limit {
            let size = self.compact()?;
            *limit = COMPACT.max(size.saturating_add(COMPACT / 2));
        }
        Ok(())
    }
    pub(super) fn terminal(&self, r: &TurnRecord) -> io::Result<()> {
        self.write(r, terminal(r.status))
    }
    pub(super) fn backfill(&self, r: &TurnRecord) -> io::Result<()> {
        // Pre-journal native records predate the persistence flag. A
        // successful settled turn has durably delivered its user message.
        let mut record = r.clone();
        if record.status == TurnStatus::Succeeded {
            record.user_message_persisted = true;
        }
        self.terminal(&record)
    }
    pub(super) fn latest_for(
        &self,
        ids: &std::collections::HashSet<&str>,
    ) -> io::Result<HashMap<String, ReleasedTurn>> {
        let mut latest = HashMap::new();
        if ids.is_empty() {
            return Ok(latest);
        }
        let _reading = lock(&self.compact_after);
        for row in crate::journal::read_typed_rows::<ReleasedTurn>(File::open(&self.path)?) {
            let record = row?;
            if record.schema.as_deref() == Some("amplefile.turn.v1")
                && let Some(id) = record.turn_id.as_deref().filter(|id| ids.contains(id))
            {
                latest.insert(id.to_owned(), record);
            }
        }
        Ok(latest)
    }
    fn compact(&self) -> io::Result<u64> {
        let mut latest = HashMap::new();
        for line in BufReader::new(File::open(&self.path)?).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let record: Value = serde_json::from_str(&line)?;
            let id = record["turnId"]
                .as_str()
                .filter(|_| record["schema"] == "amplefile.turn.v1")
                .ok_or_else(|| crate::invalid("Unknown record in the turn journal."))?;
            latest.insert(id.to_owned(), record);
        }
        let mut rows: Vec<_> = latest.into_values().collect();
        rows.sort_by(|a, b| {
            b["updatedAt"]
                .as_str()
                .cmp(&a["updatedAt"].as_str())
                .then_with(|| b["turnId"].as_str().cmp(&a["turnId"].as_str()))
        });
        let mut kept = 0;
        rows.retain(|r| {
            if matches!(r["status"].as_str(), Some("running" | "accepted")) {
                true
            } else {
                kept += 1;
                kept <= TERMINAL_LIMIT
            }
        });
        let parent = self
            .path
            .parent()
            .ok_or_else(|| crate::invalid("Missing turn journal folder."))?;
        let mut out = tempfile::NamedTempFile::new_in(parent)?;
        for row in rows.iter().rev() {
            serde_json::to_writer(&mut out, row)?;
            out.write_all(b"\n")?;
        }
        out.as_file().sync_all()?;
        let size = out.as_file().metadata()?.len();
        out.persist(&self.path)?;
        File::open(parent)?.sync_all()?;
        Ok(size)
    }
}

impl crate::Engine {
    /// A checkpoint pair is eligible only when a settled turn recorded it in
    /// this Connected Folder. The shared journal includes pre-upgrade turns.
    pub fn worker_history_pair(
        &self,
        owner: &str,
        wanted: Option<(&str, &str)>,
    ) -> io::Result<Option<(String, String, String)>> {
        let journal = &self.inner.store.journal;
        let _reading = lock(&journal.compact_after);
        let mut latest: Option<(String, String, String)> = None;
        for line in BufReader::new(File::open(&journal.path)?).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let row: Value = serde_json::from_str(&line)?;
            if row["schema"] != "amplefile.turn.v1"
                || row["connectedFolderId"] != owner
                || !matches!(
                    row["status"].as_str(),
                    Some("succeeded" | "failed" | "aborted" | "interrupted")
                )
            {
                continue;
            }
            let value = &row["fileChanges"];
            if let (Some(before), Some(after), Some(at)) = (
                value["beforeCheckpointId"].as_str(),
                value["afterCheckpointId"].as_str(),
                row["updatedAt"].as_str(),
            ) && wanted.is_none_or(|p| p == (before, after))
                && latest
                    .as_ref()
                    .is_none_or(|(_, _, last)| at >= last.as_str())
            {
                latest = Some((before.into(), after.into(), at.into()));
            }
        }
        Ok(latest.filter(|(before, after, _)| before != after))
    }
}

/// Fields of a released turn used to reconcile a request without dispatch.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleasedTurn {
    schema: Option<String>,
    turn_id: Option<String>,
    pub connected_folder_id: Option<String>,
    pub conversation_id: Option<String>,
    pub status: Option<String>,
    pub updated_at: Option<String>,
    pub message_id: Option<String>,
    pub error: Option<String>,
    #[serde(default, deserialize_with = "read_usage")]
    pub usage: Option<crate::TurnUsage>,
}

fn read_usage<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<crate::TurnUsage>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(deserializer)?).ok())
}
