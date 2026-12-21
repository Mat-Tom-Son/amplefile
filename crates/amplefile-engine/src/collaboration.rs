use crate::{
    Engine, TurnRecord, TurnRequest, Uuid,
    error::RequestError,
    lock,
    requests::{Admission, Field, ReportInput, ResultFile, ResultRecord, missing},
};
use amplefile_core::RecoverPoison;
use serde_json::Value;
use std::{io, sync::atomic::Ordering};

/// A durable question and the party that may answer it.
#[derive(Clone, Copy)]
pub struct QuestionInput<'a> {
    pub text: &'a str,
    pub options: &'a [String],
    pub respondent: &'a str,
    pub asynchronous: bool,
}

/// A settled Chat change and the deferred shutdown of its sharing transport.
#[must_use = "finish the Chat change after releasing any caller reservations"]
pub struct SettledChatChange<T> {
    result: io::Result<T>,
    stop: Box<dyn FnOnce()>,
}

impl<T> SettledChatChange<T> {
    pub fn finish(self) -> crate::EngineResult<T> {
        (self.stop)();
        self.result.map_err(Into::into)
    }
}

#[derive(Clone)]
pub(crate) struct QueuedAnswer {
    receipt: Uuid,
    owner: Option<String>,
    folder: Option<String>,
    chat: String,
    text: String,
}
// The claim's tuple layout is shared with earlier receipts.
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct HandoffClaim(
    Option<String>,
    Uuid,
    String,
    Option<String>,
    String,
    Vec<String>,
);

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HandoffPin {
    #[serde(skip_serializing_if = "Field::is_missing")]
    claim: Field<HandoffClaim>,
    #[serde(skip_serializing_if = "Field::is_missing")]
    copied: Field<Vec<String>>,
    #[serde(skip_serializing_if = "Field::is_missing")]
    checkpoint_id: Field<String>,
    #[serde(skip_serializing_if = "Field::is_missing")]
    result: Field<Value>,
    #[serde(flatten)]
    extra: std::collections::BTreeMap<String, Value>,
}

impl Engine {
    pub fn accepting_parent(&self, task: Uuid) -> bool {
        let state = lock(&self.inner.state);
        state.active.get(&task).is_some_and(|turn| {
            !turn.cancelled.load(std::sync::atomic::Ordering::Acquire)
                && !turn.asking
                && !turn.record.compaction
        })
    }

    pub fn record_parent_action(&self, task: Uuid, action: Value) -> crate::EngineResult<()> {
        lock(&self.inner.graph).record_action(task, serde_json::from_value(action)?)
    }

    pub fn start_worker_from(
        &self,
        request: TurnRequest,
        folder_id: &str,
        surface: &str,
        parent_task: Option<Uuid>,
    ) -> crate::EngineResult<TurnRecord> {
        self.start_with_identity(
            request,
            Some(folder_id),
            false,
            Admission::Root {
                picture: false,
                automation_title: None,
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
    ) -> crate::EngineResult<TurnRecord> {
        self.start_with_identity(
            request,
            None,
            true,
            Admission::Root {
                picture: false,
                automation_title: None,
                surface,
                parent: parent_task,
            },
        )
    }
    pub fn stop_agent(&self, task: &str) -> crate::EngineResult<Value> {
        let writer = lock(&self.inner.turn_writer);
        let snapshot = lock(&self.inner.graph).snapshot(task)?;
        let r = snapshot.load()?.record;
        if !r.owner().connected_folder_id.is_missing()
            || !matches!(r.kind.as_deref(), Some("agent" | "automation"))
        {
            return Err(RequestError::WorkerTask.into());
        }
        let already_ended = !matches!(
            r.state.as_deref(),
            Some("working" | "waiting" | "handed_off")
        );
        let tasks = lock(&self.inner.graph).stop_key(task)?;
        let (agent_aborted, workers) = {
            let state = lock(&self.inner.state);
            let mut agent_aborted = false;
            let mut workers = Vec::new();
            for task in &tasks {
                if let Some(active) = state.active.get(task) {
                    if active.record.is_agent {
                        agent_aborted = true;
                    } else {
                        workers.push(task);
                    }
                }
            }
            (agent_aborted, workers)
        };
        let children: Vec<_> = workers
            .into_iter()
            .map(|task| {
                let snapshot = lock(&self.inner.graph).snapshot(&task.to_string()).ok();
                let name = snapshot
                    .and_then(|snapshot| snapshot.load().ok())
                    .and_then(|child| child.record.owner().connected_folder_name.as_ref().cloned());
                serde_json::json!({
                    "taskId": task, "connectedFolderName": name, "aborted": true
                })
            })
            .collect();
        self.inner.jobs.cancel_tasks(&tasks, "request");
        let shutdown = self.revoke_turns(&mut lock(&self.inner.state), &tasks);
        drop(writer);
        for stop_helper in shutdown {
            stop_helper();
        }
        Ok(serde_json::json!({
            "taskId": task, "requestId": r.request_id,
            "stopped": !already_ended || agent_aborted || !children.is_empty(),
            "ampleFileAgentAborted": agent_aborted,
            "children": children
        }))
    }
    pub fn while_chat_settled<T>(
        &self,
        folder: &str,
        chat: &str,
        action: impl FnOnce() -> io::Result<T>,
    ) -> crate::EngineResult<SettledChatChange<T>> {
        let _writer = lock(&self.inner.turn_writer);
        let state = lock(&self.inner.state);
        let busy = state.active.values().any(|a| {
            a.record.connected_folder_id.as_deref() == Some(folder)
                && a.record.request.chat_id == chat
        }) || state
            .pending_handoffs
            .contains_key(&(folder.to_owned(), chat.to_owned()));
        drop(state);
        if busy || lock(&self.inner.graph).unsettled_chat(Some(folder), Some(chat)) {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::WouldBlock,
                "Finish or stop this Chat’s outstanding work before deleting it.",
            ));
        }
        let stop = self.revoke_computer_sharing(Some(folder), Some(chat));
        let result = action();
        Ok(SettledChatChange {
            result,
            stop: Box::new(stop),
        })
    }
    pub fn while_agent_chat_settled<T>(
        &self,
        chat: &str,
        action: impl FnOnce() -> io::Result<T>,
    ) -> crate::EngineResult<SettledChatChange<T>> {
        let _writer = lock(&self.inner.turn_writer);
        let state = lock(&self.inner.state);
        let busy = state
            .active
            .values()
            .any(|turn| turn.record.is_agent && turn.record.request.chat_id == chat);
        drop(state);
        if busy || lock(&self.inner.graph).unsettled_chat(None, Some(chat)) {
            return Err(crate::EngineError::with_kind(
                io::ErrorKind::WouldBlock,
                "Finish or stop this Chat's outstanding work before deleting it.",
            ));
        }
        let stop = self.revoke_computer_sharing(None, Some(chat));
        let result = action();
        Ok(SettledChatChange {
            result,
            stop: Box::new(stop),
        })
    }

    /// Invalidate a matching grant before the scope is removed. Run the
    /// returned transport cleanup after releasing the Engine state lock.
    pub fn revoke_computer_sharing(
        &self,
        folder: Option<&str>,
        chat: Option<&str>,
    ) -> impl FnOnce() + 'static {
        let computer = &self.inner.computer;
        let task = computer.sharing_scope_task().filter(|&task| {
            self.inner.store.get(task).is_ok_and(|turn| {
                turn.connected_folder_id.as_deref() == folder
                    && (folder.is_some() || turn.is_agent)
                    && chat.is_none_or(|chat| turn.request.chat_id == chat)
            })
        });
        let stop = task.map(|task| computer.revoke(&task.to_string()));
        move || {
            if let Some(stop) = stop {
                stop();
            }
        }
    }
    pub fn has_running_worker(&self, folder_id: &str) -> bool {
        lock(&self.inner.state).active.values().any(|turn| {
            !turn.record.is_agent && turn.record.connected_folder_id.as_deref() == Some(folder_id)
        })
    }

    pub fn has_unsettled_work(&self, folder_id: &str) -> bool {
        self.has_unsettled_requests(folder_id) || self.inner.jobs.busy_folder(folder_id)
    }
    pub fn has_unsettled_requests(&self, folder_id: &str) -> bool {
        let state = lock(&self.inner.state);
        let active = state
            .admitting
            .as_ref()
            .is_some_and(|a| a.connected_folder_id.as_deref() == Some(folder_id))
            || state
                .active
                .values()
                .any(|a| a.record.connected_folder_id.as_deref() == Some(folder_id))
            || state
                .pending_handoffs
                .keys()
                .any(|(folder, _)| folder == folder_id);
        drop(state);
        active || lock(&self.inner.graph).unsettled(folder_id)
    }
    pub fn background_job_blocker(&self, folder_id: &str) -> Option<String> {
        self.inner.jobs.writing_blocker(folder_id)
    }
    pub(crate) fn set_checklist(
        &self,
        task: Uuid,
        owner: Option<&str>,
        items: Value,
    ) -> crate::EngineResult<Value> {
        let _writer = lock(&self.inner.turn_writer);
        let state = lock(&self.inner.state);
        if state
            .active
            .get(&task)
            .is_none_or(|t| t.cancelled.load(Ordering::Acquire))
        {
            return Err(RequestError::TaskNoLongerRunning.into());
        }
        drop(state);
        lock(&self.inner.graph).checklist(task, owner, items)
    }
    pub(crate) fn job_delivery(
        &self,
        id: &str,
        r: &crate::requests::JobRecord,
        task: Uuid,
        owner: Option<&str>,
    ) -> crate::EngineResult<()> {
        let _writer = lock(&self.inner.turn_writer);
        let st = lock(&self.inner.state);
        let t = st.active.get(&task).ok_or_else(missing)?;
        if t.record.connected_folder_id.as_deref() != owner
            || r.conversation_id.as_deref() != Some(t.record.request.chat_id.as_str())
        {
            return Err(RequestError::JobInAnotherChat.into());
        }
        drop(st);
        let request = r.request_id.as_deref().ok_or_else(missing)?;
        lock(&self.inner.graph).mark_read(request, id)?;
        self.inner.jobs.delivered(id, task, "read")
    }
    pub fn requests(
        &self,
        folder_id: Option<&str>,
    ) -> crate::EngineResult<Vec<crate::RequestRecord>> {
        Ok(lock(&self.inner.graph).list(folder_id))
    }
    pub fn open_person_questions(
        &self,
        folder: Option<&str>,
        chat: &str,
    ) -> Vec<crate::PersonQuestion> {
        lock(&self.inner.graph).open_person_questions(folder, chat)
    }
    pub fn open_questions(&self, id: &str) -> usize {
        lock(&self.inner.graph).open_question_count(id)
    }
    pub fn note_child_read(
        &self,
        reader: &str,
        task: &str,
        result: bool,
    ) -> crate::EngineResult<()> {
        lock(&self.inner.graph).note_child_read(reader, task, result)
    }
    pub fn request_detail(&self, id: &str) -> crate::EngineResult<crate::RequestDetail> {
        let snapshot = lock(&self.inner.graph).snapshot(id)?;
        snapshot.load()
    }
    pub fn request(&self, id: &str) -> crate::EngineResult<Value> {
        Ok(serde_json::to_value(self.request_detail(id)?)?)
    }
    pub fn request_for(&self, caller: Uuid, request_id: &str) -> crate::EngineResult<Value> {
        let snapshot = lock(&self.inner.graph).snapshot_for(caller, request_id)?;
        Ok(serde_json::to_value(snapshot.load()?)?)
    }
    pub fn ask(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        text: &str,
        options: &[String],
        respondent: &str,
    ) -> crate::EngineResult<Value> {
        self.ask_with_options(
            receipt,
            owner,
            task,
            QuestionInput {
                text,
                options,
                respondent,
                asynchronous: false,
            },
        )
    }
    pub fn ask_with_options(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        input: QuestionInput<'_>,
    ) -> crate::EngineResult<Value> {
        Ok(serde_json::to_value(
            self.ask_record(receipt, owner, task, input)?,
        )?)
    }
    pub fn ask_record(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        input: QuestionInput<'_>,
    ) -> crate::EngineResult<crate::Question> {
        let _writer = lock(&self.inner.turn_writer);
        {
            let state = lock(&self.inner.state);
            let active = state.active.get(&task).ok_or_else(missing)?;
            if active.cancelled.load(Ordering::Acquire) {
                return Err(RequestError::Draining.into());
            }
        }
        let q = lock(&self.inner.graph).ask(receipt, task, owner, input)?;
        if !input.asynchronous {
            let mut state = lock(&self.inner.state);
            let active = state.active.get_mut(&task).ok_or_else(missing)?;
            active.asking = true;
            active.cancelled.store(true, Ordering::Release);
        }
        Ok(q)
    }
    pub fn report(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        envelope: Value,
    ) -> crate::EngineResult<Value> {
        Ok(serde_json::to_value(
            self.report_record(receipt, owner, task, envelope)?,
        )?)
    }

    pub fn report_record(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        envelope: Value,
    ) -> crate::EngineResult<ResultRecord> {
        let input: Option<ReportInput> = envelope
            .is_object()
            .then(|| serde_json::from_value(envelope))
            .transpose()?;
        let files = if let Some(input) = input.as_ref().filter(|input| !input.files.is_missing()) {
            let references = input
                .files
                .as_ref()
                .and_then(Value::as_array)
                .ok_or(RequestError::ResultFiles)?;
            let worker = self.get(task)?;
            if worker.connected_folder_id.as_deref() != owner
                || worker.is_agent && !references.is_empty()
            {
                return Err(RequestError::ResultFileOwner.into());
            }
            if !references.is_empty()
                && self.inner.store.folder_id(&worker.request.cwd)?.as_deref() != owner
            {
                return Err(RequestError::ResultFolderChanged.into());
            }
            let registry = amplefile_core::Registry::load(&self.inner.store.base)?;
            let mut checked = Vec::with_capacity(references.len());
            for reference in references {
                if !reference.is_string() && !reference.is_object() {
                    return Err(RequestError::ResultFileRelative.into());
                }
                let reference = serde_json::from_value::<ResultFileInput>(reference.clone())
                    .map_err(|_| RequestError::ResultFileRelative)?;
                let (path, pin) = match &reference {
                    ResultFileInput::Path(path) => (path.as_str(), None),
                    ResultFileInput::Pinned(pin) => (
                        pin.path.as_str().ok_or(RequestError::ResultFileRelative)?,
                        Some(pin),
                    ),
                };
                if registry
                    .context(&worker.request.cwd.join(path))
                    .map(|f| f.id.as_str())
                    != owner
                {
                    return Err(RequestError::ResultFileOutside.into());
                }
                checked.push(file_result(&worker.request.cwd, path, pin)?);
            }
            Field::Present(checked)
        } else {
            Field::Missing
        };
        let _writer = lock(&self.inner.turn_writer);
        let state = lock(&self.inner.state);
        let active = state.active.get(&task).ok_or_else(missing)?;
        if active.cancelled.load(Ordering::Acquire) {
            return Err(RequestError::Draining.into());
        }
        drop(state);
        lock(&self.inner.graph).report(receipt, task, owner, input, files)
    }
    /// Return immediately when an asynchronous answer belongs behind an active
    /// turn. The answer is already durable when the UI receives "queued".
    pub fn answer_record(
        &self,
        owner: Option<&str>,
        question: &str,
    ) -> crate::EngineResult<(crate::Question, crate::RequestRecord)> {
        lock(&self.inner.graph).answering(owner, question)
    }

    pub fn answered_question(
        &self,
        owner: Option<&str>,
        question: &str,
    ) -> crate::EngineResult<(Value, Value)> {
        let (question, record) = self.answer_record(owner, question)?;
        Ok((
            serde_json::to_value(question)?,
            serde_json::to_value(record)?,
        ))
    }
    pub fn answer_or_queue(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        question: &str,
        text: &str,
    ) -> crate::EngineResult<Option<TurnRecord>> {
        let text = text.trim();
        if text.is_empty() || text.len() > crate::limits::ANSWER_BYTES {
            return Err(RequestError::AnswerLimit.into());
        }
        {
            let _writer = lock(&self.inner.turn_writer);
            if lock(&self.inner.state).shutting_down {
                return Err(crate::EngineError::failure("The Engine is shutting down."));
            }
            let (q, r) = lock(&self.inner.graph).answering(owner, question)?;
            // The continuing turn can itself be what makes the Chat busy.
            // Keep the same receipt replayable and pending replies queueable.
            if q.state.as_deref() == Some("answered")
                && let Some(task) = q.continuation_task_id.as_deref()
            {
                if task == receipt.to_string() && q.answer.as_deref() == Some(text) {
                    drop(_writer);
                    return self.get(receipt).map(Some);
                }
                return Err(RequestError::QuestionAlreadyAnswered.into());
            }
            let chat = r.owner().conversation_id.as_deref().ok_or_else(missing)?;
            let folder = r.owner().connected_folder_id.as_deref();
            let busy = lock(&self.inner.state)
                .active
                .values()
                .find(|a| {
                    a.record.connected_folder_id.as_deref() == folder
                        && a.record.request.chat_id == chat
                })
                .map(|active| active.record.request.id);
            if let Some(active) = busy {
                if q.asynchronous.as_ref() != Some(&true)
                    && q.task_id.as_deref() != Some(active.to_string().as_str())
                {
                    return Err(crate::EngineError::with_kind(
                        io::ErrorKind::WouldBlock,
                        "This Chat is busy.",
                    ));
                }
                lock(&self.inner.graph).queue_answer(owner, question, text)?;
                lock(&self.inner.state)
                    .queued_answers
                    .entry(question.to_owned())
                    .or_insert_with(|| QueuedAnswer {
                        receipt,
                        owner: owner.map(str::to_owned),
                        folder: folder.map(str::to_owned),
                        chat: chat.into(),
                        text: text.into(),
                    });
                return Ok(None);
            }
        }
        self.answer(receipt, owner, question, text).map(Some)
    }

    pub(crate) fn deliver_queued_answers(&self, folder: Option<&str>, chat: &str) {
        let eligible: Vec<_> = lock(&self.inner.state)
            .queued_answers
            .iter()
            .filter(|(_, q)| q.folder.as_deref() == folder && q.chat == chat)
            .map(|(id, q)| (id.clone(), q.clone()))
            .collect();
        for (question, q) in eligible {
            match self.answer_or_queue(q.receipt, q.owner.as_deref(), &question, &q.text) {
                Ok(None) => break,
                Ok(Some(_)) => {
                    lock(&self.inner.state).queued_answers.remove(&question);
                    break;
                }
                Err(_) => {
                    lock(&self.inner.state).queued_answers.remove(&question);
                }
            }
        }
    }
    pub fn answer(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        question: &str,
        text: &str,
    ) -> crate::EngineResult<TurnRecord> {
        if text.trim().is_empty() || text.len() > crate::limits::ANSWER_BYTES {
            return Err(RequestError::AnswerLimit.into());
        }
        let (q, r) = lock(&self.inner.graph).answering(owner, question)?;
        if q.continuation_task_id.as_deref() == Some(receipt.to_string().as_str())
            && q.answer.as_deref() == Some(text)
        {
            return self.get(receipt);
        }
        let pending = q.state.as_deref() == Some("answered")
            && q.continuation_task_id.is_null()
            && q.answer.as_deref() == Some(text);
        if q.state.as_deref() != Some("open") && !pending {
            return Err(RequestError::QuestionClosed.into());
        }
        let task = q
            .task_id
            .as_deref()
            .and_then(|v| v.parse().ok())
            .ok_or(RequestError::NoNativeContinuation)?;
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
            .recover_poison();
        drop(guard);
        let original_id = r.owner().connected_folder_id.as_deref();
        let request = TurnRequest {
            id: receipt,
            prompt: text.to_owned(),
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
    ) -> crate::EngineResult<TurnRecord> {
        self.handoff_files(receipt, owner, task, target, chat, prompt, &[])
            .map(|v| v.0)
    }
    pub fn authorize_steer(
        &self,
        folder: &str,
        target: Uuid,
        caller: Uuid,
    ) -> crate::EngineResult<()> {
        let st = lock(&self.inner.state);
        let live = |id| {
            st.active
                .get(&id)
                .filter(|a| !a.asking && !a.cancelled.load(Ordering::Acquire))
                .ok_or_else(missing)
        };
        let source = &live(caller)?.record;
        let dest = &live(target)?.record;
        if dest.connected_folder_id.as_deref() != Some(folder) {
            return Err(missing().into());
        }
        let graph = lock(&self.inner.graph);
        let r = graph.own(caller, source.connected_folder_id.as_deref())?;
        graph.handed_to(&r, folder, &dest.request.chat_id)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn handoff_files(
        &self,
        receipt: Uuid,
        owner: Option<&str>,
        task: Uuid,
        target: &str,
        chat: Option<&str>,
        prompt: &str,
        files: &[String],
    ) -> crate::EngineResult<(TurnRecord, Vec<String>, Option<String>)> {
        use std::{
            fs::File,
            path::{Path, PathBuf},
        };
        if prompt.trim().is_empty() || prompt.len() > 1024 * 1024 {
            return Err(RequestError::HandoffPrompt.into());
        }
        let registry = amplefile_core::Registry::load(&self.inner.store.base)?;
        let dest = registry.select(target)?;
        let chat_id = chat
            .map(str::to_owned)
            .unwrap_or_else(|| receipt.to_string());
        if !amplefile_core::valid_chat_id(&chat_id) {
            return Err(RequestError::HandoffDestination.into());
        }
        let slot = (dest.id.clone(), chat_id.clone());
        let path = self
            .inner
            .store
            .root
            .join(format!("handoff-{receipt}.json"));
        let claim = HandoffClaim(
            owner.map(str::to_owned),
            task,
            dest.id.clone(),
            chat.map(str::to_owned),
            prompt.into(),
            files.to_vec(),
        );
        {
            let _writer = lock(&self.inner.turn_writer);
            if path.try_exists()? {
                let prior: HandoffPin = serde_json::from_reader(File::open(&path)?)?;
                if prior.claim.as_ref() != Some(&claim) {
                    return Err(RequestError::HandoffReceiptConflict.into());
                }
                if !prior.result.is_missing() {
                    return Ok(serde_json::from_value(
                        prior.result.as_ref().cloned().unwrap_or_default(),
                    )?);
                }
                return Err(RequestError::HandoffPending.into());
            }
            let st = lock(&self.inner.state);
            let actor = st
                .active
                .get(&task)
                .filter(|t| !t.asking && !t.cancelled.load(Ordering::Acquire))
                .ok_or_else(missing)?;
            if actor.record.connected_folder_id.as_deref() != owner {
                return Err(missing().into());
            }
            drop(st);
            let graph = lock(&self.inner.graph);
            let r = graph.own(task, owner)?;
            if chat.is_some() {
                amplefile_core::chat_summary(&dest.root, &chat_id)?;
                graph.handed_to(&r, &dest.id, &chat_id)?;
            }
            drop(graph);
            let mut st = lock(&self.inner.state);
            if st.pending_handoffs.contains_key(&slot)
                || st.active.values().any(|t| {
                    t.record.connected_folder_id.as_deref() == Some(&dest.id)
                        && t.record.request.chat_id == chat_id
                })
            {
                return Err(RequestError::HandoffDestinationBusy.into());
            }
            st.pending_handoffs.insert(slot.clone(), receipt);
        }
        let effect = (|| -> crate::EngineResult<_> {
            let choice = self.resolve_model(Some(&dest.id), Some(&chat_id))?;
            let mut copied = vec![];
            let mut checkpoint = None;
            let mut pin = HandoffPin {
                claim: claim.into(),
                ..Default::default()
            };
            let sources = files.iter().map(PathBuf::from).collect::<Vec<_>>();
            if !sources.is_empty() && (owner.is_none() || owner == Some(dest.id.as_str())) {
                return Err(RequestError::HandoffFileScope.into());
            }
            for source in files {
                crate::automation_declaration::relative(source, false)?;
            }
            crate::store::atomic(&path, &serde_json::to_vec(&serde_json::to_value(&pin)?)?)?;
            if let Some(f) = owner.filter(|_| !sources.is_empty()) {
                let source = registry.select(f)?;
                let done = amplefile_core::copy_from_connected_folder(
                    &self.inner.store.base,
                    source,
                    &sources,
                    dest,
                    Path::new(""),
                )?;
                copied = done.copied;
                checkpoint = Some(done.checkpoint_id);
                self.note_tool_placement(
                    task,
                    &dest.root,
                    copied.iter().map(PathBuf::from).collect(),
                );
                pin.copied = copied.clone().into();
                pin.checkpoint_id = checkpoint.clone().into();
                crate::store::atomic(&path, &serde_json::to_vec(&serde_json::to_value(&pin)?)?)?;
            }
            let turn = self.start_worker_from(
                TurnRequest {
                    id: receipt,
                    chat_id,
                    cwd: dest.root.clone(),
                    harness: choice.id,
                    prompt: prompt.into(),
                    model: Some(choice.model),
                },
                &dest.id,
                "system",
                Some(task),
            )?;
            let result = (turn, copied, checkpoint);
            pin.result = serde_json::to_value(&result)?.into();
            crate::store::atomic(&path, &serde_json::to_vec(&serde_json::to_value(&pin)?)?)?;
            Ok(result)
        })();
        lock(&self.inner.state).pending_handoffs.remove(&slot);
        effect
    }
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum ResultFileInput {
    Path(String),
    Pinned(ResultFilePin),
}

#[derive(serde::Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ResultFilePin {
    path: Value,
    sha256: Field<Value>,
    size_bytes: Field<Value>,
}

fn file_result(
    root: &std::path::Path,
    path: &str,
    pin: Option<&ResultFilePin>,
) -> crate::EngineResult<ResultFile> {
    use rustix::fs::{Mode, OFlags, open, openat};
    use sha2::{Digest, Sha256};
    use std::{
        fs::File,
        io::Read,
        os::unix::fs::MetadataExt,
        path::{Component, Path},
    };
    if path.len() > 1024
        || path
            .split('/')
            .any(|s| s.is_empty() || matches!(s, "." | ".." | ".amplefile" | ".pi"))
    {
        return Err(RequestError::ResultFileOrdinary.into());
    }
    let mut components = Path::new(path).components().peekable();
    let dir = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::DIRECTORY;
    let mut fd = open(root, dir, Mode::empty())?;
    while let Some(c) = components.next() {
        let Component::Normal(part) = c else {
            return Err(RequestError::ResultFilePath.into());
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
        return Err(RequestError::ResultFileRegular.into());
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
        return Err(crate::EngineError::failure(
            "The result file changed while reading it.",
        ));
    }
    let digest = format!("{:x}", hash.finalize());
    if pin.is_some_and(|pin| {
        (!pin.sha256.is_missing()
            && pin.sha256.as_ref().and_then(Value::as_str) != Some(digest.as_str()))
            || (!pin.size_bytes.is_missing()
                && pin.size_bytes.as_ref().and_then(Value::as_u64) != Some(bytes))
    }) {
        return Err(RequestError::ResultFilePinChanged.into());
    }
    Ok(ResultFile {
        path: path.into(),
        extra: [
            ("sha256".into(), digest.into()),
            ("sizeBytes".into(), bytes.into()),
        ]
        .into(),
    })
}
