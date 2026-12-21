use crate::{TurnRecord, TurnRequest, TurnStatus, Uuid, now};
pub(crate) use amplefile_core::write_atomic as atomic;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    fs::{self, File, OpenOptions},
    io,
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::Mutex,
};

#[cfg(test)]
type SaveBarrier = std::sync::mpsc::Sender<std::sync::mpsc::Sender<()>>;

// Resume the first unfinished durable step after a transient storage error.
#[derive(Default, PartialEq)]
pub(super) enum Settlement {
    #[default]
    Record,
    Journal,
    RunningMarker,
    DirectorySync,
    Complete,
}

pub struct Store {
    pub root: PathBuf,
    pub base: PathBuf,
    _owner: File,
    turns: Mutex<TurnIndex>,
    #[cfg(test)]
    pub(super) before_save: Mutex<Option<SaveBarrier>>,
    pub(super) journal: crate::turn_journal::Journal,
}
/// Entries are never reparented to another Chat. Keeping just the keys
/// avoids caching potentially large replies or attachments for settled turns.
#[derive(Default)]
struct TurnIndex {
    all: BTreeSet<(u64, Uuid)>,
    chats: HashMap<String, BTreeSet<(u64, Uuid)>>,
}

impl TurnIndex {
    fn insert(&mut self, record: &TurnRecord) {
        let order = (record.started_at_ms, record.request.id);
        if self.all.insert(order) {
            self.chats
                .entry(record.request.chat_id.clone())
                .or_default()
                .insert(order);
        }
    }
}

impl Store {
    pub fn open(base: &Path) -> crate::EngineResult<Self> {
        let root = base.join("native-engine-v1");
        for path in [
            &root,
            &crate::turn_updates_dir(base),
            &root.join("running"),
            &root.join("sessions"),
            &root.join("pi"),
        ] {
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(path)?;
        }
        let owner = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(root.join("owner.lock"))?;
        owner
            .try_lock()
            .map_err(crate::error::EngineFailure::AcquireState)?;
        let store = Self {
            journal: crate::turn_journal::Journal::open(base)?,
            root,
            base: fs::canonicalize(base)?,
            _owner: owner,
            turns: Mutex::default(),
            #[cfg(test)]
            before_save: Mutex::default(),
        };
        for item in fs::read_dir(store.root.join("running"))? {
            let item = item?;
            let id =
                Uuid::parse_str(&item.file_name().to_string_lossy()).map_err(io::Error::other)?;
            match store.get(id) {
                Ok(mut record) if record.status == TurnStatus::Running => {
                    record.status = TurnStatus::Interrupted;
                    record.clear_interactions();
                    record.ended_at_ms = Some(now());
                    record.error = Some("AmpleFile exited before this turn settled.".into());
                    store.settle(&mut record)?;
                }
                Ok(mut record) => store.settle(&mut record)?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => fs::remove_file(item.path())?,
                Err(e) => return Err(e),
            }
        }
        let migration = store.root.join("shared-turn-journal-v1");
        let migrate = !migration.try_exists()?;
        let mut backfill = Vec::new();
        for item in fs::read_dir(store.root.join("turns"))? {
            let path = item?.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Some(id) = path
                .file_stem()
                .and_then(|name| name.to_str())
                .and_then(|name| Uuid::parse_str(name).ok())
            else {
                continue;
            };
            if let Some(record) = store.for_listing(id)? {
                crate::lock(&store.turns).insert(&record);
                if migrate && record.status.is_terminal() {
                    backfill.push(record);
                }
            }
        }
        if migrate {
            backfill.sort_by_key(|r| r.started_at_ms);
            for record in &backfill {
                store.journal.backfill(record)?;
            }
            atomic(&migration, b"1")?;
        }
        Ok(store)
    }

    pub fn get(&self, id: Uuid) -> crate::EngineResult<TurnRecord> {
        let record: TurnRecord =
            serde_json::from_reader(io::BufReader::new(File::open(self.turn_path(id))?))?;
        if record.request.id != id {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::InvalidData,
                "Turn record identity does not match.",
            ));
        }
        Ok(record)
    }
    pub(super) fn turn_ids(&self, chat: Option<&str>) -> Vec<Uuid> {
        let turns = crate::lock(&self.turns);
        let index = match chat {
            None => Some(&turns.all),
            Some(chat) => turns.chats.get(chat),
        };
        index.into_iter().flatten().map(|(_, id)| *id).collect()
    }

    pub(super) fn for_listing(&self, id: Uuid) -> crate::EngineResult<Option<TurnRecord>> {
        match self.get(id) {
            Ok(record) => Ok(Some(record)),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::InvalidData
                        | io::ErrorKind::UnexpectedEof
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    pub fn admit(&self, record: &TurnRecord) -> crate::EngineResult<()> {
        let marker = self
            .root
            .join("running")
            .join(record.request.id.to_string());
        atomic(&marker, &[])?;
        self.save(record)?;
        self.journal.write(record, "accepted")
    }
    pub fn mark_running(&self, record: &TurnRecord) -> crate::EngineResult<()> {
        self.save(record)?;
        self.journal.write(record, "running")
    }
    pub fn save(&self, record: &TurnRecord) -> crate::EngineResult<()> {
        #[cfg(test)]
        {
            let entered = crate::lock(&self.before_save).take();
            if let Some(entered) = entered {
                let (resume, waiting) = std::sync::mpsc::channel();
                if entered.send(resume).is_ok() {
                    waiting.recv().map_err(io::Error::other)?;
                }
            }
        }
        atomic(
            &self.turn_path(record.request.id),
            &serde_json::to_vec(record)?,
        )?;
        crate::lock(&self.turns).insert(record);
        Ok(())
    }
    pub fn folder_id(&self, cwd: &Path) -> crate::EngineResult<Option<String>> {
        Ok(self.connected_folder(cwd)?.map(|folder| folder.id))
    }

    pub fn connected_folder(
        &self,
        cwd: &Path,
    ) -> crate::EngineResult<Option<amplefile_core::ConnectedFolder>> {
        let registry = amplefile_core::Registry::load(&self.base)?;
        let Some(folder) = registry.root_at(cwd) else {
            return Ok(None);
        };
        if amplefile_core::read_identity(cwd)?.is_none_or(|m| m.id != folder.id) {
            return Err(crate::EngineError::failure(
                "The Connected Folder identity has changed.",
            ));
        }
        Ok(Some(folder.clone()))
    }

    pub fn deliver(&self, record: &TurnRecord, settled: bool) -> crate::EngineResult<()> {
        use amplefile_core::{ChatMessage, append_chat_message_pinned};
        let pin = record.connected_folder_id.as_deref();
        if !record.is_agent && pin.is_none() {
            return Ok(());
        }
        let request = &record.request;
        if pin.is_some() && self.folder_id(&request.cwd)?.as_deref() != pin {
            return Err(crate::EngineError::failure(
                "The Connected Folder has moved or disconnected.",
            ));
        }
        if record.compaction {
            if !settled || record.status != TurnStatus::Succeeded {
                return Ok(());
            }
            let mut note = ChatMessage::turn(
                record.assistant_message_id(),
                "system",
                "Earlier messages were summarized. Your Chat history is still available.".into(),
                record.ended_at_ms.unwrap_or(record.started_at_ms),
            );
            note.kind = Some("context_compaction".into());
            return if let Some(pin) = pin {
                append_chat_message_pinned(&request.cwd, pin, &request.chat_id, &note)
                    .map_err(Into::into)
            } else {
                amplefile_core::append_agent_chat_message(&self.base, &request.chat_id, &note)
                    .map_err(Into::into)
            };
        }
        let append = |id: String, role: &str, content: &str, timestamp_ms, kind: Option<&str>| {
            let mut message = ChatMessage::turn(id, role, content.to_owned(), timestamp_ms);
            message.kind = kind.map(str::to_owned);
            message
                .details
                .insert("turnId".into(), request.id.to_string().into());
            message.details.insert(
                "requestId".into(),
                record
                    .request_id
                    .clone()
                    .unwrap_or_else(|| request.id.to_string())
                    .into(),
            );
            if role == "assistant" && kind.is_none() {
                record.add_reply_details(&mut message);
            }
            if role == "user" && !record.addressed_connected_folder_ids.is_empty() {
                message.details.insert(
                    "addressedConnectedFolderIds".into(),
                    serde_json::to_value(&record.addressed_connected_folder_ids)?,
                );
            }
            if role == "user" && !record.attachments.is_empty() {
                message.details.insert(
                    "attachments".into(),
                    serde_json::json!(
                        record
                            .attachments
                            .iter()
                            .map(|a| if record.is_agent {
                                a.reference()
                            } else {
                                a.portable()
                            })
                            .collect::<Vec<_>>()
                    ),
                );
            }
            if let Some(pin) = pin {
                append_chat_message_pinned(&request.cwd, pin, &request.chat_id, &message)
            } else {
                amplefile_core::append_agent_chat_message(&self.base, &request.chat_id, &message)
            }
        };
        let (role, prompt, kind) = if record.delegated_follow_up {
            (
                "assistant",
                crate::DELEGATED_FOLLOW_UP_NOTE,
                Some("assistant_continuation"),
            )
        } else {
            ("user", request.prompt.as_str(), None)
        };
        append(
            record.user_message_id(),
            role,
            prompt,
            record.started_at_ms,
            kind,
        )?;
        if settled && (!record.reply.is_empty() || !record.tools.is_empty()) {
            append(
                record.assistant_message_id(),
                "assistant",
                &record.reply,
                record.ended_at_ms.unwrap_or(record.started_at_ms),
                None,
            )?;
        }
        Ok(())
    }

    pub fn settle(&self, record: &mut TurnRecord) -> crate::EngineResult<()> {
        self.settle_remaining(record, &mut Settlement::default())
    }

    pub(super) fn settle_remaining(
        &self,
        record: &mut TurnRecord,
        stage: &mut Settlement,
    ) -> crate::EngineResult<()> {
        if *stage == Settlement::Record {
            self.save_result(record)?;
            *stage = Settlement::Journal;
        }
        if *stage == Settlement::Journal {
            self.journal.terminal(record)?;
            *stage = Settlement::RunningMarker;
        }
        let dir = self.root.join("running");
        if *stage == Settlement::RunningMarker {
            match fs::remove_file(dir.join(record.request.id.to_string())) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                result => result?,
            }
            *stage = Settlement::DirectorySync;
        }
        if *stage == Settlement::DirectorySync {
            File::open(dir)?.sync_all()?;
            *stage = Settlement::Complete;
        }
        Ok(())
    }

    fn save_result(&self, record: &mut TurnRecord) -> crate::EngineResult<()> {
        // The terminal receipt must survive an exit between the two portable appends.
        self.save(record)?;
        if let Err(error) = self.deliver(record, true) {
            if matches!(
                error.kind(),
                io::ErrorKind::StorageFull
                    | io::ErrorKind::QuotaExceeded
                    | io::ErrorKind::ReadOnlyFilesystem
                    | io::ErrorKind::Interrupted
                    | io::ErrorKind::WouldBlock
                    | io::ErrorKind::ResourceBusy
                    | io::ErrorKind::TimedOut
            ) {
                return Err(error);
            }
            if record.status == TurnStatus::Succeeded {
                record.status = TurnStatus::Failed;
            }
            record
                .error
                .get_or_insert_with(|| format!("The Chat transcript could not be saved: {error}"));
            self.save(record)?;
        }
        if !record.compaction
            && record.status == TurnStatus::Succeeded
            && let Some(id) = &record.session_id
        {
            let path = self.session_path(&record.request, record.connected_folder_id.as_deref());
            atomic(&path, id.as_bytes())?;
            if (record.connected_folder_id.is_some() || record.is_agent) && !record.reply.is_empty()
            {
                atomic(
                    &path.with_extension("last-message"),
                    record.assistant_message_id().as_bytes(),
                )?;
            }
        }
        Ok(())
    }
    /// Restore the same settled user/assistant records the released app used
    /// when it launched a fresh thread. The machine-local request stores the
    /// person's original text, never an expanded copy of their transcript.
    pub fn prepare_prompt(&self, record: &mut TurnRecord) -> crate::EngineResult<()> {
        let pin = record.connected_folder_id.as_deref();
        if !record.is_agent && pin.is_none() {
            return Ok(());
        }
        if pin.is_some() && self.folder_id(&record.request.cwd)?.as_deref() != pin {
            return Err(crate::EngineError::failure(
                "The Connected Folder registration has changed.",
            ));
        }
        let messages = amplefile_core::read_chat(&record.request.cwd, &record.request.chat_id)?;
        let Some(end) = messages.iter().rposition(|m| m.role == "assistant") else {
            return Ok(());
        };
        let path = self
            .session_path(&record.request, pin)
            .with_extension("last-message");
        let last = match fs::read_to_string(path) {
            Ok(v) => Some(v),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        if record.session_id.is_some() && last.as_deref() == Some(&messages[end].id) {
            return Ok(());
        }
        record.session_id = None;
        let mut history = Vec::new();
        let mut size = 0;
        for msg in messages
            .into_iter()
            .take(end + 1)
            .filter(|m| m.role != "system")
        {
            let mut row = serde_json::json!({"role":msg.role,"content":msg.content});
            if let Some(files) = msg.details.get("attachments") {
                row["attachments"] = files.clone();
            }
            if let Some(stop) = msg
                .details
                .get("interruption")
                .and_then(|v| v.get("message"))
            {
                row["interruption"] = stop.clone();
            }
            size += row.to_string().len();
            if size > crate::process::MAX_REPLY {
                return Err(crate::EngineError::failure(
                    "This Chat history exceeds 8 MiB. Start a new Chat to continue.",
                ));
            }
            history.push(row);
        }
        record.request.prompt = format!(
            "Earlier messages from this Chat, in order:\n{}\n\n{}",
            serde_json::to_string(&history)?,
            record.request.prompt
        );
        Ok(())
    }

    pub fn session(
        &self,
        request: &TurnRequest,
        pin: Option<&str>,
    ) -> crate::EngineResult<Option<String>> {
        match fs::read_to_string(self.session_path(request, pin)) {
            Ok(id) => Ok(Some(id)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn turn_path(&self, id: Uuid) -> PathBuf {
        self.root.join("turns").join(format!("{id}.json"))
    }
    pub(crate) fn session_path(&self, request: &TurnRequest, pin: Option<&str>) -> PathBuf {
        let mut hash = Sha256::new();
        for value in [
            pin.map_or(request.cwd.as_os_str().as_bytes(), str::as_bytes),
            request.chat_id.as_bytes(),
            request.harness.id().as_bytes(),
        ] {
            hash.update((value.len() as u64).to_be_bytes());
            hash.update(value);
        }
        self.root
            .join("sessions")
            .join(format!("{:x}", hash.finalize()))
    }
}

impl TurnRecord {
    pub fn has_presented_reply(&self) -> bool {
        self.status.is_terminal() && !self.reply_segments.is_empty() && !self.reply.is_empty()
    }

    /// The open Chat can still be displaying the completed turn before it
    /// reads the portable transcript. Give both views the same step ordering.
    pub fn presented_reply(&self) -> Option<amplefile_core::ChatMessage> {
        if !self.has_presented_reply() {
            return None;
        }
        let mut message = amplefile_core::ChatMessage::turn(
            self.assistant_message_id(),
            "assistant",
            self.reply.clone(),
            self.ended_at_ms.unwrap_or(self.started_at_ms),
        );
        self.add_reply_details(&mut message);
        Some(message)
    }

    fn add_reply_details(&self, message: &mut amplefile_core::ChatMessage) {
        if !self.reply_segments.is_empty() {
            message.details.insert(
                "assistantPresentation".into(),
                serde_json::json!({
                    "version": 1, "segments": self.reply_segments, "truncated": false
                }),
            );
        }
        if !self.tools.is_empty() {
            let mut segments = self.reply_segments.iter().peekable();
            let mut order = 0;
            let trail = self
                .tools
                .iter()
                .map(|tool| {
                    while segments.next_if(|segment| segment.order == order).is_some() {
                        order += 1;
                    }
                    let kind = if tool.name == "Thinking" {
                        "thinking"
                    } else {
                        "tool"
                    };
                    let phase = match tool.status.as_str() {
                        "succeeded" => "complete",
                        "failed" => "error",
                        other => other,
                    };
                    let mut row = serde_json::json!({
                        "kind": kind,
                        "text": tool.name,
                        "toolName": tool.name,
                        "phase": phase,
                        "order": order
                    });
                    order += 1;
                    if let Some(detail) = &tool.detail {
                        row["detail"] = detail.clone().into();
                    }
                    if !tool.paths.is_empty() {
                        row["paths"] = serde_json::json!(tool.paths);
                    }
                    if let Some(duration) = tool.duration_ms {
                        row["durationMs"] = duration.into();
                    }
                    if let Some(image) = &tool.image {
                        row["image"] = serde_json::json!(image);
                    }
                    row
                })
                .collect::<Vec<_>>();
            message.details.insert("workTrail".into(), trail.into());
        }
    }
}
