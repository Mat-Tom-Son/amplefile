use crate::portable::{child_dir, file_at, filenames, invalid, optional, root_dir};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    os::fd::OwnedFd,
    path::Path,
};

/// Keeps the release's optional tool, attachment, interruption and presentation
/// fields intact. The transcript remains the source of the visible reply.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub role: String,
    pub content: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(flatten)]
    pub details: Map<String, Value>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    (1..=128).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b.iter()
            .all(|v| v.is_ascii_alphanumeric() || b"_.-".contains(v))
}

fn conversations_dir(root: &Path) -> crate::CoreResult<OwnedFd> {
    let dir = child_dir(&root_dir(root)?, ".amplefile")?;
    child_dir(&dir, "conversations")
}

fn parse_messages(file: File, mut consume: impl FnMut(ChatMessage)) -> crate::CoreResult<()> {
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if let Some(message) = parse_line(&line) {
            consume(message)
        }
    }
}

pub(crate) fn parse_line(line: &[u8]) -> Option<ChatMessage> {
    let message: ChatMessage = serde_json::from_slice(line).ok()?;
    if !matches!(message.role.as_str(), "user" | "assistant" | "system") {
        return None;
    }
    if message.kind.as_deref() == Some("conversation_lifecycle") {
        let patch = message
            .details
            .get("lifecycle")
            .and_then(Value::as_object)?;
        if patch.is_empty()
            || patch.iter().any(|(key, val)| match key.as_str() {
                "archived" => !val.is_boolean(),
                // Old portable transcripts may contain this field. It has no effect.
                "snoozedUntil" => false,
                _ => true,
            })
        {
            return None;
        }
    }
    Some(message)
}

pub fn read_chat(root: &Path, chat_id: &str) -> crate::CoreResult<Vec<ChatMessage>> {
    if !valid_id(chat_id) {
        return Err(invalid("Invalid Chat id.").into());
    }
    let dir = conversations_dir(root)?;
    let file = file_at(&dir, &format!("{chat_id}.jsonl"))?;
    let mut messages = Vec::new();
    parse_messages(file, |message| messages.push(message))?;
    Ok(messages)
}

fn title(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect()
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SummaryBuilder {
    summary: ChatSummary,
    has_message: bool,
    manual: Option<String>,
    generated: Option<String>,
    first: bool,
}
impl SummaryBuilder {
    pub(crate) fn new(id: &str) -> Self {
        Self {
            summary: ChatSummary {
                id: id.into(),
                title: "New Chat".into(),
                created_at: String::new(),
                updated_at: String::new(),
                archived_at: None,
            },
            has_message: false,
            manual: None,
            generated: None,
            first: true,
        }
    }
    pub(crate) fn observe(&mut self, m: ChatMessage) {
        if self.first {
            self.summary.created_at = m.created_at.clone();
        }
        self.has_message |= m.role != "system";
        if m.kind.as_deref() == Some("conversation_lifecycle") {
            let patch = &m.details["lifecycle"];
            if let Some(archived) = patch.get("archived").and_then(Value::as_bool) {
                self.summary.archived_at = archived.then(|| m.created_at.clone());
            }
        } else {
            self.summary.updated_at = m.created_at.clone();
        }
        let mut generated_here = None;
        if m.role == "system" && m.kind.as_deref() == Some("conversation_title") {
            let name = title(&m.content);
            if !name.is_empty() {
                match m.details.get("titleSource").and_then(Value::as_str) {
                    Some("placeholder" | "attempted") => {}
                    Some("generated") => generated_here = Some(name),
                    _ if !(self.first && name == "New Chat") => self.manual = Some(name),
                    _ => {}
                }
            }
        }
        if let Some(name) = generated_here.or_else(|| {
            m.details
                .get("landing")?
                .get("conversationTitle")?
                .as_str()
                .map(title)
                .filter(|s| !s.is_empty())
        }) {
            self.generated = Some(name);
        }
        self.first = false;
    }
    pub(crate) fn finish(self) -> Option<ChatSummary> {
        if !self.has_message {
            return None;
        }
        self.finish_existing()
    }
    fn finish_existing(mut self) -> Option<ChatSummary> {
        if self.first {
            return None;
        }
        if let Some(name) = self.manual.or(self.generated) {
            self.summary.title = name;
        }
        Some(self.summary)
    }
}
fn summarize(file: File, id: &str) -> crate::CoreResult<Option<ChatSummary>> {
    let mut builder = SummaryBuilder::new(id);
    parse_messages(file, |m| builder.observe(m))?;
    Ok(builder.finish())
}

/// An explicitly opened Chat can still have just its placeholder title.
pub fn chat_summary(root: &Path, id: &str) -> crate::CoreResult<ChatSummary> {
    chat_summary_at(&conversations_dir(root)?, id)
}

pub(crate) fn chat_summary_at(dir: &OwnedFd, id: &str) -> crate::CoreResult<ChatSummary> {
    if !valid_id(id) {
        return Err(invalid("Invalid Chat id.").into());
    }
    let file = file_at(dir, &format!("{id}.jsonl"))?;
    let mut builder = SummaryBuilder::new(id);
    parse_messages(file, |message| builder.observe(message))?;
    builder
        .finish_existing()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Chat not found."))
        .map_err(Into::into)
}
/// A read only folds title and lifecycle records. A damaged line does not hide
/// the surrounding messages; viewing a folder never deletes an abandoned Chat.
pub fn list_chats(root: &Path) -> crate::CoreResult<Vec<ChatSummary>> {
    let Some(dir) = optional(conversations_dir(root))? else {
        return Ok(Vec::new());
    };
    let mut chats = Vec::new();
    for name in filenames(&dir)? {
        let Some(id) = name.strip_suffix(".jsonl").filter(|v| valid_id(v)) else {
            continue;
        };
        let file = match file_at(&dir, &name) {
            Ok(file) => file,
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    || e.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error())
                    || e.kind() == io::ErrorKind::InvalidData =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        if let Some(summary) = summarize(file, id)? {
            chats.push(summary);
        }
    }
    chats.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(chats)
}

impl ChatMessage {
    pub fn turn(id: String, role: &str, content: String, timestamp_ms: u64) -> Self {
        use chrono::{DateTime, SecondsFormat, Utc};
        let date = i64::try_from(timestamp_ms)
            .ok()
            .and_then(DateTime::<Utc>::from_timestamp_millis)
            .unwrap_or(DateTime::UNIX_EPOCH);
        Self {
            id,
            role: role.into(),
            content,
            created_at: date.to_rfc3339_opts(SecondsFormat::Millis, true),
            kind: None,
            details: Map::new(),
        }
    }
}

pub fn valid_chat_id(id: &str) -> bool {
    valid_id(id)
}

/// One durable, replayable delivery. Pinning the portable id prevents a
/// replaced folder from inheriting an accepted turn's messages.
pub fn append_chat_message_pinned(
    root: &Path,
    connected_folder_id: &str,
    chat_id: &str,
    message: &ChatMessage,
) -> crate::CoreResult<()> {
    append_at(
        &pinned_metadata(root, connected_folder_id)?,
        chat_id,
        message,
        None,
    )
    .map(|_| ())
}

pub(crate) fn pinned_metadata(
    root: &Path,
    connected_folder_id: &str,
) -> crate::CoreResult<OwnedFd> {
    use crate::{
        portable::json_at,
        registry::{MANIFEST, identity_from},
    };
    let metadata = child_dir(&crate::portable::root_dir_no_link(root)?, ".amplefile")?;
    let identity = identity_from(json_at(&metadata, MANIFEST, 1024 * 1024)?)?;
    if identity.id != connected_folder_id {
        return Err(invalid(
            "Connected Folder identity changed before the message could be saved.",
        )
        .into());
    }
    Ok(metadata)
}

/// Title generation is single-attempt. A delayed result must still belong to the
/// original transcript and must yield to a person's rename, including "New Chat".
pub fn append_automatic_title(
    root: &Path,
    folder_id: &str,
    chat_id: &str,
    source_message: &str,
    message: &ChatMessage,
) -> crate::CoreResult<bool> {
    append_title_at(
        &pinned_metadata(root, folder_id)?,
        chat_id,
        source_message,
        message,
    )
}

/// Agent Chats have no Connected Folder identity. Only open existing,
/// machine-local metadata, even if a title finishes after deletion.
pub fn append_automatic_agent_title(
    state: &Path,
    chat_id: &str,
    source_message: &str,
    message: &ChatMessage,
) -> crate::CoreResult<bool> {
    let management = child_dir(&root_dir(state)?, "management")?;
    let metadata = child_dir(&management, ".amplefile")?;
    append_title_at(&metadata, chat_id, source_message, message)
}

fn append_title_at(
    metadata: &OwnedFd,
    chat_id: &str,
    source_message: &str,
    message: &ChatMessage,
) -> crate::CoreResult<bool> {
    if message.kind.as_deref() != Some("conversation_title")
        || message.role != "system"
        || !matches!(
            message.details.get("titleSource").and_then(Value::as_str),
            Some("attempted" | "generated")
        )
    {
        return Err(invalid("Expected an automatic Chat title event.").into());
    }
    append_at(metadata, chat_id, message, Some(source_message))
}

pub fn append_agent_chat_message(
    state: &Path,
    chat_id: &str,
    message: &ChatMessage,
) -> crate::CoreResult<()> {
    use crate::portable::ensure_dir_at;
    let management = ensure_dir_at(&root_dir(state)?, "management")?;
    let metadata = ensure_dir_at(&management, ".amplefile")?;
    append_at(&metadata, chat_id, message, None).map(|_| ())
}

fn append_at(
    metadata: &OwnedFd,
    chat_id: &str,
    message: &ChatMessage,
    title_source: Option<&str>,
) -> crate::CoreResult<bool> {
    use crate::portable::ensure_dir_at;
    use rustix::fs::{self, FlockOperation, Mode, OFlags};
    use std::{
        io::{Read, Seek, SeekFrom, Write},
        os::unix::fs::MetadataExt,
    };
    if !valid_chat_id(chat_id)
        || message.id.is_empty()
        || !matches!(message.role.as_str(), "user" | "assistant" | "system")
        || ["id", "role", "content", "createdAt", "kind"]
            .iter()
            .any(|key| message.details.contains_key(*key))
    {
        return Err(invalid("Invalid Chat message.").into());
    }
    let logs = if title_source.is_some() {
        child_dir(metadata, "conversations")?
    } else {
        ensure_dir_at(metadata, "conversations")?
    };
    let name = format!("{chat_id}.jsonl");
    let fd = fs::openat(
        &logs,
        name.as_str(),
        OFlags::RDWR
            | OFlags::APPEND
            | if title_source.is_some() {
                OFlags::empty()
            } else {
                OFlags::CREATE
            }
            | OFlags::CLOEXEC
            | OFlags::NOFOLLOW
            | OFlags::NONBLOCK,
        Mode::from_raw_mode(0o600),
    )?;
    let mut log = File::from(fd);
    fs::flock(&log, FlockOperation::LockExclusive)?;
    let info = log.metadata()?;
    if !info.is_file() || info.nlink() != 1 {
        return Err(
            invalid("Chat messages can only be saved to a regular, unlinked transcript.").into(),
        );
    }
    let mut existing = None;
    let mut summary = title_source.map(|_| SummaryBuilder::new(chat_id));
    let mut has_source = false;
    let mut attempted = false;
    parse_messages(log.try_clone()?, |prior| {
        if let Some(fold) = &mut summary {
            has_source |= prior.role == "user" && Some(prior.id.as_str()) == title_source;
            attempted |= prior.kind.as_deref() == Some("conversation_title")
                && prior.details.get("titleSource").and_then(Value::as_str) == Some("attempted");
            fold.observe(prior.clone());
        }
        if prior.id == message.id {
            existing = Some(prior)
        }
    })?;
    if let Some(fold) = summary {
        let generating = message.details["titleSource"] == "generated";
        if !has_source
            || fold.manual.is_some()
            || fold.generated.is_some()
            || attempted != generating
        {
            return Ok(false);
        }
    }
    if let Some(prior) = existing {
        if serde_json::to_value(&prior)? != serde_json::to_value(message)? {
            return Err(invalid("A different Chat message already uses this id.").into());
        }
        // A prior delivery may have returned after a failed sync.
        log.sync_all()?;
        fs::fsync(&logs)?;
        return Ok(false);
    }
    let mut record = Vec::new();
    if info.len() > 0 {
        let mut last = [0u8; 1];
        log.seek(SeekFrom::End(-1))?;
        log.read_exact(&mut last)?;
        if last[0] != b'\n' {
            record.push(b'\n');
        }
    }
    serde_json::to_writer(&mut record, message)?;
    record.push(b'\n');
    log.write_all(&record)?;
    log.sync_all()?;
    fs::fsync(&logs)?;
    Ok(true)
}
