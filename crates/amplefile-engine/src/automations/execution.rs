//! Execute admitted hops, carry their History witnesses and settle the run.
use super::*;
use crate::{ModelChoice, TurnRequest};

struct ChatCheckpoints {
    folder: ConnectedFolder,
    pair: Option<(String, String)>,
}

impl Automations {
    pub(super) fn execute(
        &self,
        ctx: &Value,
        row: &Value,
        cancel: &AtomicBool,
    ) -> crate::EngineResult<bool> {
        let run = field(ctx, "runId")?;
        let id = field(ctx, "automationId")?;
        let mut created = BTreeMap::new();
        let mut failure: Option<(String, io::Error)> = None;
        let mut partial = false;
        for step in row["declaration"]["steps"]
            .as_array()
            .ok_or_else(|| invalid("Invalid Automation steps."))?
        {
            let mut hop = json!({
                "scope": "hop",
                "outcome": "accepted",
                "automationId": id,
                "runId": run,
                "hopId": step["id"],
                "hopKind": step["kind"],
                "digest": row["digest"]
            });
            if cancel.load(Ordering::Acquire) || failure.is_some() {
                hop["outcome"] = "skipped".into();
                hop["detail"] = if cancel.load(Ordering::Acquire) {
                    let state = lock(&self.inner.state);
                    if state.quitting
                        || state
                            .active
                            .get(run)
                            .is_some_and(|active| active.interrupted)
                    {
                        "The run was interrupted before this hop.".into()
                    } else {
                        "The run was stopped before this hop.".into()
                    }
                } else if let Some((failed_hop, _)) = &failure {
                    hop["failedHopId"] = json!(failed_hop);
                    format!("Hop \"{failed_hop}\" failed, so this hop did not run.").into()
                } else {
                    Value::Null
                };
                self.append(hop)?;
                continue;
            }
            let mut current = self.show(id)?;
            if current["health"] == "completed" && current["atOccurrence"]["runId"] == run {
                current["health"] = "enabled".into();
            }
            self.exact(&current)?;
            // Keep the declared route on the admission and its outcome, even
            // if resolving a source or running the Worker fails.
            match step["kind"].as_str() {
                Some("chat") => hop["connectedFolderId"] = step["connectedFolder"].clone(),
                Some("files") => {
                    hop["fromConnectedFolderId"] = step["fromConnectedFolder"].clone();
                    hop["toConnectedFolderId"] = step["toConnectedFolder"].clone();
                }
                _ => {}
            }
            self.append(hop.clone())?;
            let result = self.step(ctx, step, &mut created, cancel, &mut hop);
            if let Some(active) = lock(&self.inner.state).active.get_mut(run) {
                active.turn = None;
            }
            match &result {
                Ok(()) => {
                    hop["outcome"] = "succeeded".into();
                    partial |= hop["partial"] == true;
                }
                Err(e) => {
                    hop["outcome"] = if cancel.load(Ordering::Acquire) {
                        "stopped"
                    } else {
                        "failed"
                    }
                    .into();
                    hop["detail"] = e.to_string().into();
                }
            }
            self.append(hop)?;
            if let Err(error) = result {
                let step_id = field(step, "id")?;
                let error = if step["kind"] == "files" {
                    io::Error::new(
                        error.kind(),
                        format!("Automation step “{step_id}” failed. {error}"),
                    )
                } else {
                    error.into()
                };
                failure = Some((step_id.to_owned(), error));
            }
        }
        failure.map_or(Ok(partial), |(_, error)| Err(error.into()))
    }
    fn step(
        &self,
        ctx: &Value,
        s: &Value,
        created: &mut BTreeMap<String, ChatCheckpoints>,
        cancel: &AtomicBool,
        hop: &mut Value,
    ) -> crate::EngineResult<()> {
        match field(s, "kind")? {
            "files" => {
                let source = self.folder(field(s, "fromConnectedFolder")?)?;
                let dest = self.folder(field(s, "toConnectedFolder")?)?;
                let selector = &s["from"];
                let to = Path::new(s["to"].as_str().unwrap_or(""));
                let added = if selector["kind"] == "step-created-files" {
                    let handoff =
                        self.handoff(created, field(selector, "step")?, &selector["extensions"])?;
                    let paths = handoff.files().map(|(path, _)| path).collect::<Vec<_>>();
                    let bytes = handoff
                        .files()
                        .fold(0u64, |total, (_, bytes)| total.saturating_add(bytes));
                    let max_files = selector["maxFiles"].as_u64().unwrap_or(0);
                    let max_bytes = selector["maxTotalBytes"].as_u64().unwrap_or(0);
                    if paths.len() as u64 > max_files {
                        return Err(invalid(format!(
                            "The turn created or changed {} matching files, more than this handoff's bound of {max_files}.",
                            paths.len()
                        )).into());
                    }
                    if bytes > max_bytes {
                        return Err(invalid(format!(
                            "The turn's matching files total {bytes} bytes, more than this handoff's bound of {max_bytes}."
                        )).into());
                    }
                    hop["sourcePaths"] = json!(paths);
                    if paths.is_empty() {
                        None
                    } else {
                        Some(amplefile_core::copy_from_checkpoint(
                            &self.inner.root,
                            &handoff,
                            &dest,
                            to,
                        )?)
                    }
                } else {
                    let paths =
                        automation_watch::source_paths(&self.inner.root, &source, selector)?;
                    if selector["kind"] != "tree" {
                        hop["sourcePaths"] = json!(paths);
                    }
                    if paths.is_empty() {
                        None
                    } else {
                        Some(amplefile_core::copy_from_connected_folder(
                            &self.inner.root,
                            &source,
                            &paths,
                            &dest,
                            to,
                        )?)
                    }
                };
                let (copied, files, bytes) = if let Some(added) = added {
                    hop["restorePointId"] = json!(added.checkpoint_id);
                    (added.copied, added.counts.files, added.counts.bytes)
                } else {
                    (vec![], 0, 0)
                };
                hop["fileCount"] = files.into();
                hop["totalBytes"] = bytes.into();
                let mut st = lock(&self.inner.state);
                Self::placed_direct(&mut st, &dest.root, &copied);
                hop["copiedPaths"] = json!(copied);
            }
            _ => {
                let worker = s["kind"] == "chat";
                let folder = if worker {
                    Some(self.folder(field(s, "connectedFolder")?)?)
                } else {
                    None
                };
                let scope = folder.as_ref().map_or("amplefile-agent", |f| f.id.as_str());
                let chat = Uuid::new_v4().to_string();
                let choice = if let Some(m) = s.get("model") {
                    let c = ModelChoice {
                        id: field(m, "provider")?.parse()?,
                        model: field(m, "id")?.into(),
                        thinking: None,
                    };
                    self.inner
                        .engine
                        .choose_model(Some(scope), Some(&chat), Some(c.clone()))?;
                    c
                } else {
                    self.inner.engine.resolve_model(Some(scope), Some(&chat))?
                };
                let mut prompt = field(s, "message")?.to_owned();
                let definition = self.show(field(ctx, "automationId")?)?;
                let declaration = &definition["declaration"];
                if declaration["version"].as_u64().unwrap_or(1) >= 4 {
                    let (resolved, values) = crate::automation_message::resolve(
                        &prompt,
                        declaration,
                        &ctx["cause"],
                        |step| {
                            Ok(self
                                .handoff(created, step, &Value::Null)?
                                .files()
                                .map(|(path, _)| path.to_owned())
                                .collect())
                        },
                    )?;
                    if !values.is_empty() {
                        hop["messageBytes"] = json!(resolved.len());
                        hop["placeholders"] = json!(values);
                    }
                    prompt = resolved;
                }
                let task = Uuid::new_v4();
                let req = TurnRequest {
                    id: task,
                    chat_id: chat.clone(),
                    cwd: folder.as_ref().map(|f| f.root.clone()).unwrap_or_default(),
                    harness: choice.id,
                    model: Some(choice.model),
                    prompt,
                };
                {
                    let mut st = lock(&self.inner.state);
                    let active = st
                        .active
                        .get_mut(field(ctx, "runId")?)
                        .ok_or_else(not_found)?;
                    if active.cancel.load(Ordering::Acquire) {
                        return Err(crate::EngineError::with_kind(
                            io::ErrorKind::Interrupted,
                            "Automation stopped.",
                        ));
                    }
                    self.inner.engine.start_with_identity(
                        req,
                        folder.as_ref().map(|f| f.id.as_str()),
                        !worker,
                        crate::Admission::Root {
                            picture: false,
                            surface: "system",
                            parent: None,
                            automation_title: Some(field(ctx, "title")?),
                        },
                    )?;
                    active.turn = Some(task);
                }
                hop["taskId"] = json!(task);
                hop["conversationId"] = json!(chat);
                let run = field(ctx, "runId")?;
                let mut stopped = false;
                let checkpoints = loop {
                    // Stop is a signal from other threads. Only this executor
                    // calls Engine Stop for the hop, outside the Automation lock.
                    if cancel.load(Ordering::Acquire)
                        && !stopped
                        && let Ok(tasks) = self.inner.engine.stop_tasks(task)
                    {
                        if let Some(active) = lock(&self.inner.state).active.get_mut(run) {
                            active.stopped_tasks.extend(tasks);
                        }
                        stopped = true;
                    }
                    let turn = self.inner.engine.get(task)?;
                    if turn.status.is_terminal() {
                        let snapshot = {
                            let engine = &self.inner.engine.inner;
                            let _writer = lock(&engine.turn_writer);
                            let active: Vec<_> =
                                lock(&engine.state).active.keys().copied().collect();
                            let graph = lock(&engine.graph);
                            if active
                                .into_iter()
                                .any(|other| graph.in_lineage(task, None, Some(other)))
                            {
                                None
                            } else {
                                Some(graph.snapshot(turn.request_id.as_deref().ok_or_else(
                                    || io::Error::other("AmpleFile lost track of this request."),
                                )?)?)
                            }
                        };
                        let Some(snapshot) = snapshot else {
                            std::thread::sleep(Duration::from_millis(80));
                            continue;
                        };
                        let detail = snapshot.load()?;
                        let state = detail.record.state.as_deref();
                        if matches!(state, Some("working" | "handed_off")) {
                            std::thread::sleep(Duration::from_millis(80));
                            continue;
                        }
                        let latest = detail.record.turns.iter().last().ok_or_else(|| {
                            io::Error::other("AmpleFile lost track of this request.")
                        })?;
                        // Even a stopped or waiting turn can have changed files.
                        // Record the History pair before returning any failure,
                        // but only offer successful steps as handoff sources.
                        let first = turn.file_changes;
                        let last_task = latest
                            .task_id
                            .as_deref()
                            .and_then(|task| task.parse::<Uuid>().ok())
                            .filter(|latest| *latest != task);
                        let last = if let Some(last_task) = last_task {
                            self.inner.engine.get(last_task)?.file_changes
                        } else {
                            first.clone()
                        };
                        let checkpoints = first.zip(last).map(|(before, after)| {
                            (before.before_checkpoint_id, after.after_checkpoint_id)
                        });
                        if worker && let Some((before, after)) = &checkpoints {
                            hop["checkpointIds"] = json!([before, after]);
                        }
                        if state == Some("waiting") {
                            return Err(crate::EngineError::failure(
                                "The Worker request needs an answer in its Chat. This Automation ended here. Answering does not replay later steps.",
                            ));
                        }
                        let outcome = match state {
                            Some("done") => "succeeded",
                            Some("partial") => "partial",
                            _ => "failed",
                        };
                        let summary = detail
                            .results
                            .iter()
                            .rfind(|report| report.task_id.as_deref() == latest.task_id.as_deref())
                            .and_then(|report| report.envelope.as_ref())
                            .filter(|envelope| envelope.outcome.as_deref() == Some(outcome))
                            .and_then(|envelope| envelope.summary.as_deref())
                            .map(receipt::scrub_detail);
                        if outcome == "failed" {
                            let detail =
                                summary.or_else(|| latest.error.as_deref().map(str::to_owned));
                            return Err(crate::EngineError::failure(detail.unwrap_or_else(|| {
                                format!("The Worker request ended {}.", state.unwrap_or("failed"))
                            })));
                        }
                        if let Some(summary) = summary {
                            hop["detail"] = summary.into();
                        }
                        if outcome == "partial" {
                            hop["partial"] = true.into();
                        }
                        break checkpoints;
                    }
                    std::thread::sleep(Duration::from_millis(40));
                };
                if let Some(folder) = folder {
                    created.insert(
                        field(s, "id")?.into(),
                        ChatCheckpoints {
                            folder,
                            pair: checkpoints,
                        },
                    );
                }
            }
        }
        Ok(())
    }
    fn handoff(
        &self,
        created: &BTreeMap<String, ChatCheckpoints>,
        step: &str,
        extensions: &Value,
    ) -> crate::EngineResult<amplefile_core::CheckpointHandoff> {
        let chat = created.get(step).ok_or_else(|| {
            invalid(format!(
                "The created-files handoff needs chat hop \"{step}\" to have succeeded in this run."
            ))
        })?;
        let (before, after) = chat.pair.as_ref().ok_or_else(|| invalid(format!(
            "Chat hop \"{step}\" did not record its pre/post-turn checkpoint pair, so the created files cannot be resolved."
        )))?;
        amplefile_core::checkpoint_handoff(&self.inner.root, &chat.folder, before, after, |path| {
            automation_watch::matches_ext(path, extensions)
        })
        .map_err(Into::into)
    }
    pub(super) fn finish(&self, run: &str, mut r: Value, result: io::Result<bool>) {
        let mut state = lock(&self.inner.state);
        let stop = state
            .active
            .get(run)
            .is_some_and(|a| a.cancel.load(Ordering::Acquire));
        r["startedAt"] = r["at"].clone();
        r["outcome"] = if state.quitting
            || state
                .active
                .get(run)
                .is_some_and(|active| active.interrupted)
        {
            "interrupted"
        } else if stop {
            "stopped"
        } else if result.is_err() {
            "failed"
        } else {
            "succeeded"
        }
        .into();
        match result {
            Err(e) => r["detail"] = e.to_string().into(),
            Ok(true) if r["outcome"] == "succeeded" => r["partial"] = true.into(),
            Ok(_) => {}
        }
        if r["outcome"] == "stopped"
            && let Some(active) = state.active.get(run)
            && !active.stopped_tasks.is_empty()
        {
            r["stoppedHopTaskIds"] = json!(active.stopped_tasks);
        }
        let id = r["automationId"].as_str().unwrap_or_default().to_owned();
        match self.append(r) {
            Ok(terminal) if terminal["occurrenceId"].is_string() => {
                // The run and claim are durable. Startup can repair a missing
                // completion receipt without rearming this occurrence.
                if let Err(error) = self.finish_once(&mut state, &terminal) {
                    eprintln!("Could not finish one-time Automation {id}: {error}");
                }
            }
            Ok(_) => {}
            Err(_) => {
                // Leave the durable admission for recovery. It is no longer live.
                lock(&self.inner.runs).records.remove(run);
            }
        }
        if stop && let Some(w) = state.watch.get_mut(&id) {
            w.followup = true;
        }
        state.active.remove(run);
        self.inner.drained.notify_all();
    }
}
