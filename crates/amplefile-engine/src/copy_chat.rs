//! Branch only through the last saved reply. New message IDs have no request or
//! delivery lineage. A fresh vendor session can always reconstruct that point
//! from the portable copy; a confirmed Codex fork keeps native context too.
use crate::{
    Engine, Harness, TurnRecord, TurnStatus, Uuid, invalid, lock, process::Wire, protocol, store,
};
use amplefile_core::{ChatMessage, Registry};
use rustix::fs::{self, AtFlags, Mode, OFlags, RenameFlags};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, BufReader, Write},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

impl Engine {
    pub fn authorize_copy(
        &self,
        folder: &str,
        conversation: &str,
        caller: Option<Uuid>,
        agent_parent: Option<Uuid>,
    ) -> crate::EngineResult<()> {
        let state = lock(&self.inner.state);
        let graph = lock(&self.inner.graph);
        let live = |id: Uuid| {
            state
                .active
                .get(&id)
                .filter(|a| !a.cancelled.load(std::sync::atomic::Ordering::Acquire) && !a.asking)
                .ok_or_else(|| invalid("The calling turn has stopped."))
        };
        if let Some(id) = agent_parent {
            if !live(id)?.record.is_agent {
                return Err(invalid("The parent task must belong to the AmpleFile Agent.").into());
            }
            graph.own(id, None)?;
        }
        if let Some(id) = caller {
            let turn = &live(id)?.record;
            let parent = graph.own(id, turn.connected_folder_id.as_deref())?;
            graph.authorize_chat(&parent, folder, conversation)?;
        }
        Ok(())
    }
    pub fn copy_chat(
        &self,
        receipt: Uuid,
        folder: &str,
        chat: &str,
        title: Option<&str>,
    ) -> crate::EngineResult<Value> {
        if !amplefile_core::valid_chat_id(chat) {
            return Err(invalid("Invalid Chat id.").into());
        }
        let registry = Registry::load(&self.inner.store.base)?;
        let source = registry.select(folder)?;
        if self.inner.store.folder_id(&source.root)?.as_deref() != Some(folder) {
            return Err(invalid("The source Connected Folder changed.").into());
        }
        let destination = format!("chat-{receipt}");
        let claim_file = self.inner.store.root.join(format!("copy-{receipt}.json"));
        let claim = json!([folder, chat, title]);
        let (copied, original, branch_point) = {
            let _writer = lock(&self.inner.turn_writer);
            let state = lock(&self.inner.state);
            if state.active.values().any(|t| {
                t.record.compaction
                    && t.record.connected_folder_id.as_deref() == Some(folder)
                    && t.record.request.chat_id == chat
            }) {
                return Err(invalid("This Chat is being compacted.").into());
            }
            if claim_file.exists() {
                let earlier: Value = serde_json::from_reader(File::open(&claim_file)?)?;
                if earlier["claim"] != claim {
                    return Err(invalid("A different copy uses this request id.").into());
                }
                if let Some(done) = earlier.get("result") {
                    return Ok(done.clone());
                }
                if let Ok(summary) = amplefile_core::chat_summary(&source.root, &destination) {
                    return Ok(json!({"conversation":summary,"copiedMessages":earlier["count"]}));
                }
            }
            let summary = amplefile_core::chat_summary(&source.root, chat)?;
            let messages = amplefile_core::read_chat(&source.root, chat)?;
            let last = messages.iter().rposition(|m| m.role == "assistant");
            let original = last.map(|n| messages[n].id.clone());
            let label = title
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{} (copy)", summary.title))
                .chars()
                .take(200)
                .collect();
            let mut header =
                ChatMessage::turn(Uuid::new_v4().to_string(), "system", label, crate::now());
            header.kind = Some("conversation_title".into());
            header.details.insert("titleSource".into(), "manual".into());
            let mut rows = vec![header];
            for mut m in messages
                .into_iter()
                .take(last.map_or(0, |n| n + 1))
                .filter(|m| m.role != "system")
            {
                m.id = Uuid::new_v4().to_string();
                for key in ["turnId", "requestId", "delivery"] {
                    m.details.remove(key);
                }
                rows.push(m);
            }
            let count = rows.len() - 1;
            store::atomic(
                &claim_file,
                &serde_json::to_vec(&json!({"claim":claim,"count":count}))?,
            )?;
            publish(&source.root, folder, &destination, &rows)?;
            (
                count,
                original,
                rows.last()
                    .expect("The copy always includes the destination Chat record")
                    .id
                    .clone(),
            )
        };
        let mut result = json!({
            "conversation": amplefile_core::chat_summary(&source.root,&destination)?,
            "copiedMessages": copied
        });
        if let Some(point) = original
            && let Some(parent) = self.list(Some(chat))?.into_iter().find(|r| {
                r.assistant_message_id() == point
                    && r.status == TurnStatus::Succeeded
                    && r.connected_folder_id.as_deref() == Some(folder)
            })
            && self
                .fork_session(&parent, &destination, &branch_point)
                .unwrap_or(false)
        {
            result["sessionForked"] = true.into();
        }
        store::atomic(
            &claim_file,
            &serde_json::to_vec(&json!({"claim":claim,"count":copied,"result":result}))?,
        )?;
        Ok(result)
    }
    fn fork_session(
        &self,
        source: &TurnRecord,
        chat: &str,
        last: &str,
    ) -> crate::EngineResult<bool> {
        let harness = source.request.harness;
        let Some(session) = &source.session_id else {
            return Ok(false);
        };
        let Some(bin) = self.executable(harness) else {
            return Ok(false);
        };
        let args = match harness {
            Harness::Codex => ["app-server", "--listen", "stdio://"]
                .map(OsString::from)
                .to_vec(),
            Harness::Antigravity => {
                crate::setup::auth::antigravity_args(&self.inner.store.base, &bin)
            }
            Harness::Copilot => ["--acp", "--stdio"].map(OsString::from).to_vec(),
            _ => return Ok(false),
        };
        let mut wire = Wire::launch_command(
            self.external_command(harness, &bin)?,
            &args,
            &source.request.cwd,
            Arc::new(AtomicBool::new(false)),
        )?;
        let fork = if harness == Harness::Codex {
            protocol::codex_init(&mut wire)?;
            let result = wire.call(
                "thread/fork",
                json!({"threadId":session,"cwd":source.request.cwd}),
            )?;
            result["thread"]["id"].clone()
        } else {
            let info = protocol::acp_init(&mut wire)?;
            if !info
                .pointer("/agentCapabilities/sessionCapabilities/fork")
                .is_some_and(serde_json::Value::is_object)
            {
                return Ok(false);
            }
            protocol::authenticate_acp(&mut wire, &info, harness)?;
            let result = wire.call(
                "session/fork",
                json!({"sessionId":session,"cwd":source.request.cwd,"mcpServers":[]}),
            )?;
            result["sessionId"].clone()
        };
        let Some(id) = fork
            .as_str()
            .filter(|v| !v.is_empty() && v.len() <= 4096 && *v != session)
        else {
            return Ok(false);
        };
        let _writer = lock(&self.inner.turn_writer);
        let matches = |r: &TurnRecord| {
            r.connected_folder_id == source.connected_folder_id
                && (r.request.chat_id == source.request.chat_id || r.request.chat_id == chat)
        };
        if lock(&self.inner.state)
            .active
            .values()
            .any(|t| matches(&t.record))
        {
            return Ok(false);
        }
        for chat in [&source.request.chat_id, chat] {
            for id in self.inner.store.turn_ids(Some(chat)) {
                let r = self.inner.store.get(id)?;
                if matches(&r) && id != source.request.id && r.started_at_ms >= source.started_at_ms
                {
                    return Ok(false);
                }
            }
        }
        let mut dest = source.request.clone();
        dest.chat_id = chat.into();
        let key = self
            .inner
            .store
            .session_path(&dest, source.connected_folder_id.as_deref());
        store::atomic(&key.with_extension("last-message"), last.as_bytes())?;
        store::atomic(&key, id.as_bytes())?;
        Ok(true)
    }
}
fn publish(root: &Path, id: &str, chat: &str, rows: &[ChatMessage]) -> crate::EngineResult<()> {
    let flags = OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY;
    let dir = fs::open(root, flags, Mode::empty())?;
    let meta = fs::openat(&dir, ".amplefile", flags, Mode::empty())?;
    let manifest = fs::openat(
        &meta,
        "connected-folder.json",
        OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::RDONLY,
        Mode::empty(),
    )?;
    let v: Value = serde_json::from_reader(BufReader::new(File::from(manifest)))?;
    if v["id"] != id {
        return Err(invalid("The Connected Folder identity changed before copying.").into());
    }
    let chats = fs::openat(&meta, "conversations", flags, Mode::empty())?;
    let temp = format!(".copy-{}.tmp", Uuid::new_v4());
    let mut file = File::from(fs::openat(
        &chats,
        temp.as_str(),
        OFlags::CLOEXEC | OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
        Mode::from_bits_truncate(0o600),
    )?);
    let result = (|| -> io::Result<()> {
        for r in rows {
            serde_json::to_writer(&file, r)?;
            file.write_all(b"\n")?;
        }
        file.sync_all()?;
        fs::renameat_with(
            &chats,
            temp.as_str(),
            &chats,
            format!("{chat}.jsonl"),
            RenameFlags::NOREPLACE,
        )?;
        fs::fsync(&chats)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::unlinkat(&chats, temp.as_str(), AtFlags::empty());
    }
    result.map_err(Into::into)
}
