use crate::{
    Engine, TurnRecord, TurnRequest, Uuid, invalid, lock,
    requests::{Admission, missing},
};
use serde_json::Value;
use std::{io, sync::atomic::Ordering};

impl Engine {
    pub fn start_worker_from(
        &self,
        request: TurnRequest,
        folder_id: &str,
        surface: &str,
        parent_task: Option<Uuid>,
    ) -> io::Result<TurnRecord> {
        self.start_with_identity(
            request,
            Some(folder_id),
            false,
            Admission::Root {
                surface,
                parent: parent_task,
            },
        )
    }
    pub fn start_agent(
        &self,
        request: TurnRequest,
        surface: &str,
        parent_task: Option<Uuid>,
    ) -> io::Result<TurnRecord> {
        self.start_with_identity(
            request,
            None,
            true,
            Admission::Root {
                surface,
                parent: parent_task,
            },
        )
    }
    pub fn stop_agent(&self, task: &str) -> io::Result<Value> {
        let mut state = lock(&self.inner.state);
        let mut graph = lock(&self.inner.graph);
        let r = graph.show(task)?;
        if r["record"]["owner"].get("connectedFolderId").is_some() || r["record"]["kind"] != "agent"
        {
            return Err(invalid("This task belongs to a Worker."));
        }
        let tasks = graph.stop_key(task)?;
        self.inner.jobs.cancel_tasks(&tasks, "request");
        for task in tasks {
            if let Some(a) = state.active.get_mut(&task) {
                a.asking = false;
                a.cancelled.store(true, Ordering::Release);
            }
        }
        Ok(serde_json::json!({"taskId":task,"requestId":r["record"]["requestId"],"stopped":true}))
    }
    pub fn has_unsettled_work(&self, folder_id: &str) -> bool {
        lock(&self.inner.state)
            .active
            .values()
            .any(|a| a.record.connected_folder_id.as_deref() == Some(folder_id))
            || lock(&self.inner.graph).unsettled(folder_id)
    }
    pub(crate) fn set_checklist(
        &self,
        task: Uuid,
        owner: Option<&str>,
        items: Value,
    ) -> io::Result<Value> {
        let state = lock(&self.inner.state);
        if state
            .active
            .get(&task)
            .is_none_or(|t| t.cancelled.load(Ordering::Acquire))
        {
            return Err(invalid("The task is no longer running."));
        }
        lock(&self.inner.graph).checklist(task, owner, items)
    }
    pub(crate) fn job_delivery(
        &self,
        id: &str,
        r: &Value,
        task: Uuid,
        owner: Option<&str>,
    ) -> io::Result<()> {
        let st = lock(&self.inner.state);
        let t = st.active.get(&task).ok_or_else(missing)?;
        if t.record.connected_folder_id.as_deref() != owner
            || r["conversationId"] != t.record.request.chat_id
        {
            return Err(invalid("The job belongs to another Chat."));
        }
        let request = r["requestId"].as_str().ok_or_else(missing)?;
        lock(&self.inner.graph).mark_read(request, id)?;
        self.inner.jobs.delivered(id, task, "read")
    }
    pub fn requests(&self, folder_id: Option<&str>) -> io::Result<Vec<Value>> {
        Ok(lock(&self.inner.graph).list(folder_id))
    }
    pub fn request(&self, id: &str) -> io::Result<Value> {
        lock(&self.inner.graph).show(id)
    }
    pub fn request_for(&self, caller: Uuid, request_id: &str) -> io::Result<Value> {
        lock(&self.inner.graph).show_for(caller, request_id)
    }
    pub fn ask(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        text: &str,
        options: &[String],
        respondent: &str,
    ) -> io::Result<Value> {
        let mut state = lock(&self.inner.state);
        let active = state.active.get_mut(&task).ok_or_else(missing)?;
        if active.cancelled.load(Ordering::Acquire) {
            return Err(invalid("This task is already draining."));
        }
        let q = lock(&self.inner.graph).ask(receipt, task, owner, text, options, respondent)?;
        active.asking = true;
        active.cancelled.store(true, Ordering::Release);
        Ok(q)
    }
    pub fn report(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        envelope: Value,
    ) -> io::Result<Value> {
        let mut envelope = envelope;
        if let Some(files) = envelope.get_mut("files") {
            let references = files
                .as_array()
                .ok_or_else(|| invalid("Result files must be a list."))?;
            let worker = self.get(task)?;
            if worker.connected_folder_id.as_deref() != owner
                || worker.is_agent && !references.is_empty()
            {
                return Err(invalid("A file result needs its owning Connected Folder."));
            }
            if !references.is_empty()
                && self.inner.store.folder_id(&worker.request.cwd)?.as_deref() != owner
            {
                return Err(invalid("The Connected Folder registration has changed."));
            }
            let checked = references
                .iter()
                .map(|v| file_result(&worker.request.cwd, v))
                .collect::<io::Result<Vec<_>>>()?;
            *files = Value::Array(checked);
        }
        let state = lock(&self.inner.state);
        let active = state.active.get(&task).ok_or_else(missing)?;
        if active.cancelled.load(Ordering::Acquire) {
            return Err(invalid("This task is already draining."));
        }
        lock(&self.inner.graph).report(receipt, task, owner, envelope)
    }
    pub fn answer(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        question: &str,
        text: &str,
    ) -> io::Result<TurnRecord> {
        if text.trim().is_empty() || text.len() > 1024 * 1024 {
            return Err(invalid("An answer must fit in one model turn."));
        }
        let (q, r) = lock(&self.inner.graph).answering(owner, question)?;
        if q["continuationTaskId"] == receipt.to_string() && q["answer"] == text {
            return self.get(receipt);
        }
        if q["state"] != "open" {
            return Err(invalid("This question already closed."));
        }
        let task = q["taskId"]
            .as_str()
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| invalid("This older task does not have a native continuation."))?;
        let original = self.get(task)?;
        // An accepted blocking question interrupts the asking harness. Wait
        // through its drain before releasing the Chat's next turn.
        let guard = lock(&self.inner.state);
        let (guard, _) = self
            .inner
            .drained
            .wait_timeout_while(guard, std::time::Duration::from_secs(2), |s| {
                s.active.get(&task).is_some_and(|a| a.asking)
            })
            .unwrap_or_else(|e| e.into_inner());
        drop(guard);
        let original_id = r["owner"]["connectedFolderId"].as_str();
        let request = TurnRequest {
            id: receipt,
            prompt: format!(
                "{}\n\nAnswer: {}",
                q["text"].as_str().unwrap_or("Question"),
                text
            ),
            ..original.request
        };
        self.start_with_identity(
            request,
            original_id,
            original.is_agent,
            Admission::Answer {
                question,
                text,
                owner,
            },
        )
    }
    pub fn handoff(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        target: &str,
        chat: Option<&str>,
        prompt: &str,
    ) -> io::Result<TurnRecord> {
        lock(&self.inner.graph).own(task, owner)?;
        let registry = amplefile_core::Registry::load(&self.inner.store.base)?;
        let folder = registry.select(target)?;
        let chat = chat
            .map(str::to_owned)
            .unwrap_or_else(|| receipt.to_string());
        let choice = self.resolve_model(Some(&folder.id), Some(&chat))?;
        self.start_worker_from(
            TurnRequest {
                id: receipt,
                chat_id: chat,
                cwd: folder.root.clone(),
                harness: choice.id,
                prompt: prompt.into(),
                model: Some(choice.model),
            },
            &folder.id,
            "system",
            Some(task),
        )
    }
}

fn file_result(root: &std::path::Path, item: &Value) -> io::Result<Value> {
    use rustix::fs::{Mode, OFlags, open, openat};
    use sha2::{Digest, Sha256};
    use std::{
        fs::File,
        io::Read,
        os::unix::fs::MetadataExt,
        path::{Component, Path},
    };
    let path = item
        .as_str()
        .or_else(|| item["path"].as_str())
        .ok_or_else(|| invalid("A result file needs a relative path."))?;
    if path.len() > 1024
        || path
            .split('/')
            .any(|s| s.is_empty() || matches!(s, "." | ".." | ".amplefile" | ".pi"))
    {
        return Err(invalid(
            "Choose an ordinary file inside this Connected Folder.",
        ));
    }
    let mut components = Path::new(path).components().peekable();
    let dir = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::DIRECTORY;
    let mut fd = open(root, dir, Mode::empty())?;
    while let Some(c) = components.next() {
        let Component::Normal(part) = c else {
            return Err(invalid("A result file needs a relative path."));
        };
        let flags = if components.peek().is_some() {
            dir
        } else {
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK
        };
        fd = openat(&fd, part, flags, Mode::empty())?;
    }
    let mut f = File::from(fd);
    let before = f.metadata()?;
    if !before.is_file() {
        return Err(invalid("A result file must be a regular file."));
    }
    let mut hash = Sha256::new();
    let mut bytes = 0u64;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        bytes += n as u64;
    }
    let meta = f.metadata()?;
    if meta.ctime() != before.ctime()
        || meta.ctime_nsec() != before.ctime_nsec()
        || bytes != before.len()
    {
        return Err(io::Error::other(
            "The result file changed while reading it.",
        ));
    }
    let digest = format!("{:x}", hash.finalize());
    if item
        .get("sha256")
        .is_some_and(|v| v.as_str() != Some(&digest))
        || item
            .get("sizeBytes")
            .is_some_and(|v| v.as_u64() != Some(bytes))
    {
        return Err(invalid("The result file changed."));
    }
    Ok(serde_json::json!({"path":path,"sha256":digest,"sizeBytes":bytes}))
}
