//! A window reads new admissions through the same host as its own Send action.
//! Once admitted, a turn can have in-memory deltas between durable records.
use super::*;
use amplefile_core::read_chat;
use amplefile_engine::TurnRecord;
use amplefile_host::HostClient;
use std::io;

#[derive(Clone)]
struct Chat {
    folder: PathBuf,
    scope: String,
    id: String,
    agent: bool,
}
impl Chat {
    fn contains(&self, turn: &TurnRecord) -> bool {
        turn.is_agent == self.agent
            && turn.request.chat_id == self.id
            && (self.agent
                || turn
                    .connected_folder_id
                    .as_deref()
                    .map_or(turn.request.cwd == self.folder, |id| id == self.scope))
    }
    fn turns(&self, host: &HostClient) -> io::Result<Vec<TurnRecord>> {
        let mut turns = if self.agent {
            host.list_agent()?
        } else {
            host.list(Some(&self.id))?
        };
        turns.retain(|turn| self.contains(turn));
        turns.sort_by_key(|turn| turn.started_at_ms);
        Ok(turns)
    }
}
impl FileManager {
    pub(super) fn retry_chat_read(&mut self, cx: &mut Context<Self>) {
        let Some((folder, scope)) = self.chat_context() else {
            return;
        };
        self.chat.error = None;
        self.chat.retry_error = None;
        self.chat.unavailable = false;
        self.chat.opening = true;
        self.chat.busy = true;
        self.observe_chat(
            folder,
            scope,
            self.chat.id.clone(),
            self.chat.generation,
            true,
            cx,
        );
        cx.notify();
    }

    pub fn observe_chat(
        &mut self,
        folder: PathBuf,
        scope: String,
        id: String,
        generation: u64,
        opening: bool,
        cx: &mut Context<Self>,
    ) {
        self.observe_person_questions((!self.agent).then(|| scope.clone()), id.clone(), cx);
        self.observe_queue(scope.clone(), id.clone(), cx);
        let target = Chat {
            folder,
            scope,
            id,
            agent: self.agent,
        };
        let allow_missing = self.is_agent_new_draft();
        let state = self.state.clone();
        let initial_state = state.clone();
        let initial = cx.background_executor().spawn(async move {
            let host = HostClient::launch(&initial_state);
            let subscription = host.as_ref().ok().and_then(|_| {
                crate::folder_watch::Subscription::open(
                    amplefile_engine::turn_updates_dir(&initial_state),
                    false,
                )
                .inspect_err(|e| eprintln!("Could not observe turn updates: {e}"))
                .ok()
            });
            // Subscribe before reading. Any admission concurrent with the initial read
            // is queued for the same identity and coalesced by its turn id.
            let messages = if opening {
                match read_chat(&target.folder, &target.id) {
                    Err(e) if allow_missing && e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
                    other => other,
                }
            } else {
                Ok(vec![])
            };
            let turns = host
                .as_ref()
                .map_err(|e| io::Error::other(e.to_string()))
                .and_then(|h| target.turns(h));
            (target, subscription, messages, turns)
        });
        self.chat.events = Some(cx.spawn(async move |weak, cx| {
            let (target, subscription, messages, turns) = initial.await;
            let current = weak.update(cx, |view, cx| {
                if view.chat.generation != generation {
                    return false;
                }
                if opening {
                    view.chat.busy = false;
                    view.chat.opening = false;
                    match messages {
                        Ok(messages) => view.chat.messages = messages,
                        Err(error) => {
                            view.chat.unavailable = true;
                            let message = error.to_string();
                            view.chat.retry_error =
                                Some((message.clone(), crate::chat::NoticeRetry::Read));
                            view.chat.error = Some(message);
                        }
                    };
                }
                match turns {
                    Ok(turns) => {
                        if opening {
                            view.chat.turns = turns;
                            view.invalidate_composer_hint(cx);
                        } else {
                            view.merge_turns(turns, cx);
                        }
                    }
                    Err(e) if !view.chat.unavailable => view.chat.error = Some(e.to_string()),
                    Err(_) => {}
                }
                if opening {
                    view.mark_current_reply_seen(cx);
                    view.chat
                        .transcript
                        .load(&view.chat.messages, &view.chat.turns);
                    if view.chat.child.is_none()
                        && let Some((_, scope)) = view.chat_context()
                        && let Some(place) = view
                            .chat
                            .reading_places
                            .remove(&(scope, view.chat.id.clone()))
                    {
                        view.chat
                            .transcript
                            .resume(place, &view.chat.messages, &view.chat.turns);
                    }
                    let running: Vec<_> = view
                        .chat
                        .turns
                        .iter()
                        .filter(|r| !r.status.is_terminal())
                        .map(|r| r.request.id)
                        .collect();
                    for id in running {
                        view.watch(id, cx);
                    }
                    if let Some((prompt, refs, window)) = view.chat.deferred_send.take()
                        && !view.chat.unavailable
                        && view.chat.error.is_none()
                    {
                        let owner = cx.weak_entity();
                        cx.defer(move |cx| {
                            let _ = window.update(cx, |_, w, cx| {
                                let _ = owner.update(cx, |v, cx| {
                                    if v.chat.generation == generation
                                        && v.chat.input.read(cx).value().trim() == prompt
                                        && v.effective_references() == refs
                                    {
                                        v.send(w, cx);
                                    }
                                });
                            });
                        });
                    }
                    cx.notify();
                }
                true
            });
            if !matches!(current, Ok(true)) {
                return;
            }
            let Some(subscription) = subscription else {
                return;
            };
            while let Ok(paths) = subscription.changed_children().await {
                let ids = paths.map(|paths| {
                    paths
                        .into_iter()
                        .filter_map(|p| {
                            (p.extension()?.to_str()? == "json").then_some(())?;
                            Uuid::parse_str(p.file_stem()?.to_str()?).ok()
                        })
                        .collect::<Vec<_>>()
                });
                if ids.as_ref().is_some_and(Vec::is_empty) {
                    continue;
                }
                let scope = target.clone();
                let state = state.clone();
                let read = cx
                    .background_executor()
                    .spawn(async move {
                        let host = HostClient::connect(&state)?;
                        if let Some(ids) = ids {
                            let mut turns = Vec::new();
                            let mut other_worker_updates = Vec::new();
                            for id in ids {
                                match host.get(id) {
                                    Ok(turn) if scope.contains(&turn) => turns.push(turn),
                                    Ok(turn)
                                        if !scope.agent
                                            && !turn.is_agent
                                            && turn.connected_folder_id.as_deref().map_or(
                                                turn.request.cwd == scope.folder,
                                                |id| id == scope.scope,
                                            ) =>
                                    {
                                        other_worker_updates.push((id, turn.status.is_terminal()));
                                    }
                                    Ok(_) => {}
                                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                                    Err(e) => return Err(e),
                                }
                            }
                            Ok((turns, other_worker_updates))
                        } else {
                            scope.turns(&host).map(|turns| (turns, Vec::new()))
                        }
                    })
                    .await;
                let current = weak.update(cx, |view, cx| {
                    if view.chat.generation != generation {
                        return false;
                    }
                    match read {
                        Ok((turns, updates)) => {
                            let mut settled = false;
                            for (id, done) in updates {
                                if done {
                                    view.chat.other_workers.remove(&id);
                                    settled = true;
                                } else {
                                    view.chat.other_workers.insert(id);
                                }
                            }
                            if settled {
                                view.refresh_worker_receipt(true, cx);
                            }
                            view.merge_turns(turns, cx);
                            cx.notify();
                        }
                        Err(e) => {
                            view.chat.error = Some(e.to_string());
                            cx.notify();
                        }
                    }
                    true
                });
                if !matches!(current, Ok(true)) {
                    break;
                }
            }
        }));
    }
    pub(super) fn merge_turns(&mut self, turns: Vec<TurnRecord>, cx: &mut Context<Self>) {
        let mut changed = false;
        let mut settled = false;
        for turn in turns {
            self.sync_native_children(&turn, cx);
            let id = turn.request.id;
            let done = turn.status.is_terminal();
            if let Some(old) = self.chat.turns.iter_mut().find(|r| r.request.id == id) {
                // A disk wake and an active-delta read may finish out of order.
                if (old.status.is_terminal() && !done)
                    || (!done && old.reply.len() > turn.reply.len())
                {
                    continue;
                }
                if old.status == turn.status
                    && old.reply == turn.reply
                    && old.error == turn.error
                    && old.history_notices == turn.history_notices
                    && old.native_children == turn.native_children
                    && old.native_question == turn.native_question
                    && old.interaction == turn.interaction
                    && old.tools == turn.tools
                    && old.can_steer == turn.can_steer
                    && old.advertised_compaction == turn.advertised_compaction
                    && old.file_changes.as_ref().map(|x| &x.after_checkpoint_id)
                        == turn.file_changes.as_ref().map(|x| &x.after_checkpoint_id)
                {
                    continue;
                }
                *old = turn;
            } else {
                self.chat.turns.push(turn);
            }
            changed = true;
            if done {
                settled = true;
            } else {
                self.watch(id, cx);
            }
        }
        if changed {
            self.chat.turns.sort_by_key(|turn| turn.started_at_ms);
            self.chat.transcript.update(&self.chat.turns, false);
            self.invalidate_composer_hint(cx);
            if settled {
                self.refresh_worker_receipt(true, cx);
                self.refresh_chat_list(cx);
            }
            cx.notify();
        }
    }
}
