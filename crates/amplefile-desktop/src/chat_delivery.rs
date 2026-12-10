use super::*;
use crate::{appearance, controls::Button, views::caption};
use amplefile_desktop::ui::tokens::*;
use amplefile_engine::TurnRecord;
use amplefile_host::{
    ChatQueue, ConversationAct, HostClient, QueueEdit, QueueVersion, QueuedMessage, Surface,
};
use gpui::{Div, EntityInputHandler, KeyBinding, div};
use gpui_component::Disableable;
use std::io;

gpui::actions!(chat_delivery, [ComposerLineBreak]);

pub(super) fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("shift-enter", ComposerLineBreak, Some("ChatComposer")),
        KeyBinding::new("alt-enter", ComposerLineBreak, Some("ChatComposer")),
    ]);
}

#[derive(Default)]
pub(super) struct Delivery {
    queue: ChatQueue,
    editing: bool,
    steering: bool,
    watch: Option<gpui::Task<()>>,
}

impl Delivery {
    pub(super) fn has_queued(&self) -> bool {
        self.queue.draft.is_some()
    }

    fn queued(&self) -> Option<&QueuedMessage> {
        self.queue.draft.as_ref()
    }

    fn version(&self) -> QueueVersion {
        self.queue.version
    }

    fn pending(&self) -> bool {
        self.editing || self.steering || self.queue.sending
    }

    fn refresh(&mut self, snapshot: ChatQueue) -> bool {
        if self.queue == snapshot {
            return false;
        }
        if snapshot.version.session != self.queue.version.session
            || snapshot.version.revision >= self.queue.version.revision
        {
            self.queue = snapshot;
            return true;
        }
        false
    }

    fn apply_edit(&mut self, snapshot: ChatQueue) {
        // Only serial reads from the observer switch sessions. An edit reply can
        // arrive after the observer has already seen the next host.
        if snapshot.version.session == self.queue.version.session {
            self.refresh(snapshot);
        }
    }
}

impl FileManager {
    pub(super) fn observe_queue(&mut self, scope: String, chat: String, cx: &mut Context<Self>) {
        if self.agent {
            return;
        }
        let generation = self.chat.generation;
        let state = self.state.clone();
        let setup_state = state.clone();
        let setup = cx.background_executor().spawn(async move {
            HostClient::launch(&setup_state)?;
            let event = amplefile_host::queue_event(&setup_state);
            let parent = event
                .parent()
                .ok_or_else(|| io::Error::other("Chat queue has no owner."))?;
            let watch = crate::folder_watch::Subscription::open(parent.to_path_buf(), false)?;
            Ok::<_, io::Error>((event, watch))
        });
        self.chat.delivery.watch = Some(cx.spawn(async move |view, cx| {
            let Ok((event, watch)) = setup.await else {
                return;
            };
            loop {
                let (state, scope, chat) = (state.clone(), scope.clone(), chat.clone());
                let read = cx
                    .background_executor()
                    .spawn(async move { HostClient::connect(&state)?.chat_queue(&scope, &chat) })
                    .await;
                let active = view.update(cx, |v, cx| {
                    if v.chat.generation != generation {
                        return false;
                    }
                    if let Ok(queue) = read
                        && v.chat.delivery.refresh(queue)
                    {
                        cx.notify();
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    return;
                }
                loop {
                    match watch.changed_children().await {
                        Ok(Some(paths)) if !paths.contains(&event) => continue,
                        Ok(_) => break,
                        Err(_) => return,
                    }
                }
            }
        }));
    }

    fn running_turn(&self) -> Option<&TurnRecord> {
        self.chat
            .turns
            .iter()
            .find(|turn| !turn.status.is_terminal())
    }

    pub(super) fn can_queue(&self) -> bool {
        !self.agent && self.running_turn().is_some_and(|turn| !turn.compaction)
    }

    fn steering_available(&self) -> bool {
        self.running_turn()
            .is_some_and(|turn| turn.can_steer && !turn.compaction)
            && self.chat.refs.checking == 0
            && !self.has_references()
    }

    pub(super) fn draft_for_next_message(&self) -> bool {
        self.blocks_new_message()
            && !self.can_queue()
            && !(self.steering_available() && !self.chat.mentions.draft_addresses_worker)
    }

    pub(super) fn send_during_turn(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.steering_available() && self.addressed_workers(&text).is_empty() {
            self.steer_message(text, window, cx);
        } else if self.can_queue() {
            self.queue_message(text, window, cx);
        }
    }

    fn steer_message(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.delivery.steering || !self.steering_available() {
            return;
        }
        let Some(turn) = self.chat.running() else {
            return;
        };
        let Some((root, scope)) = self.chat_context() else {
            return;
        };
        let agent = self.agent;
        let generation = self.chat.generation;
        let chat = self.chat.id.clone();
        let key = (scope.clone(), chat.clone());
        let id = Uuid::new_v4();
        let original = self.chat.input.read(cx).value().to_string();
        let state = self.state.clone();
        self.chat.delivery.steering = true;
        self.chat
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.stash_draft(cx);
        let work = cx.background_executor().spawn(async move {
            let result = HostClient::connect(&state).and_then(|host| {
                host.conversation(
                    id,
                    (!agent).then_some(scope.as_str()),
                    ConversationAct::Steer {
                        target: turn,
                        caller: None,
                        text,
                    },
                    if agent {
                        Surface::Popover
                    } else {
                        Surface::MainWindow
                    },
                )
            });
            let messages = amplefile_core::read_chat(&root, &chat);
            // A lost IPC reply can follow the harness acknowledgement and saved message.
            if let Err(error) = result
                && !messages.as_ref().is_ok_and(|messages| {
                    let sent = format!("{id}-steer");
                    messages.iter().any(|message| message.id == sent)
                })
            {
                return Err(error);
            }
            Ok(messages)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |v, w, cx| {
                let original_view = v.chat.generation == generation;
                if original_view {
                    v.chat.delivery.steering = false;
                }
                match result {
                    Ok(Ok(messages)) if original_view => {
                        v.chat.messages = messages;
                        v.chat.transcript.load(&v.chat.messages, &v.chat.turns);
                    }
                    Ok(Err(error)) if original_view => v.chat.error = Some(error.to_string()),
                    Ok(_) => {}
                    Err(error) => {
                        let visible = v.chat.id == key.1
                            && v.chat_context().is_some_and(|(_, scope)| scope == key.0);
                        if visible {
                            v.chat.error = Some(error.to_string());
                        }
                        v.restore_from_queue(
                            key,
                            QueuedMessage {
                                content: original,
                                attachments: Vec::new(),
                                addressed_connected_folder_ids: Vec::new(),
                            },
                            visible,
                            w,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn queue_message(&mut self, text: String, window: &Window, cx: &mut Context<Self>) {
        if !self.can_queue() || self.chat.refs.checking != 0 || text.is_empty() {
            return;
        }
        let Some(after) = self.chat.running() else {
            return;
        };
        let previous = self.chat.delivery.queued();
        let content = previous.map_or_else(
            || text.clone(),
            |queued| format!("{}\n{text}", queued.content),
        );
        let refs = self.effective_references();
        let mut attachments = previous.map_or_else(Vec::new, |draft| draft.attachments.clone());
        for path in &refs {
            if !attachments.contains(path) {
                attachments.push(path.clone());
            }
        }
        let addressed_connected_folder_ids = self.addressed_workers(&content);
        self.edit_queue(
            Some((
                after,
                QueuedMessage {
                    content,
                    attachments,
                    addressed_connected_folder_ids,
                },
            )),
            Some((text, refs)),
            window.window_handle(),
            cx,
        );
    }

    pub(super) fn stoppable_queue_version(&self) -> Option<QueueVersion> {
        self.chat
            .delivery
            .queued()
            .map(|_| self.chat.delivery.version())
    }

    pub(super) fn edit_queued_message(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.chat.delivery.has_queued() {
            self.edit_queue(None, None, window.window_handle(), cx);
        }
    }

    fn edit_queue(
        &mut self,
        draft: Option<(Uuid, QueuedMessage)>,
        sent: Option<(String, Vec<String>)>,
        window: gpui::AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        if self.chat.delivery.editing || self.chat.delivery.queue.sending {
            return;
        }
        let Some((_, scope)) = self.chat_context() else {
            return;
        };
        let chat = self.chat.id.clone();
        let state = self.state.clone();
        let generation = self.chat.generation;
        let version = self.chat.delivery.version();
        let key = (scope.clone(), chat.clone());
        self.chat.delivery.editing = true;
        let update = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.edit_chat_queue(&scope, &chat, version, draft)
        });
        cx.spawn(async move |view, cx| {
            let result = update.await;
            let _ = window.update(cx, |_, w, cx| {
                let _ = view.update(cx, |v, cx| {
                    let current = v.chat.generation == generation;
                    if current {
                        v.chat.delivery.editing = false;
                    }
                    match result {
                        Ok(QueueEdit { current: queue, conflict, taken }) => {
                            if current {
                                v.chat.delivery.apply_edit(queue);
                            }
                            if conflict {
                                if current {
                                    v.chat.error = Some("The queued message changed. Review the current draft before editing it again.".into());
                                }
                            } else if let Some(taken) = taken {
                                v.restore_from_queue(key, taken, current, w, cx);
                            } else if let Some((text, refs)) = sent {
                                if current {
                                    if v.chat.input.read(cx).value().trim() == text {
                                        v.chat.input.update(cx, |input, cx| input.set_value("", w, cx));
                                        v.chat.refs.items.retain(|path| !refs.contains(path));
                                    }
                                    v.chat.transcript.end();
                                } else if v.chat.drafts.by_chat.get(&key).is_some_and(|draft| draft.text.trim() == text && draft.items == refs) {
                                    v.chat.drafts.by_chat.remove(&key);
                                    let _ = crate::chat_drafts::write(&v.state, &key, None);
                                }
                            }
                        }
                        Err(error) if current => v.chat.error = Some(error.to_string()),
                        Err(_) => {}
                    }
                    cx.notify();
                });
            });
        }).detach();
        cx.notify();
    }

    pub(super) fn restore_from_queue(
        &mut self,
        key: (String, String),
        queued: QueuedMessage,
        current: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prepend = |draft: &str| {
            if draft.trim().is_empty() {
                queued.content.clone()
            } else {
                format!("{}\n{draft}", queued.content)
            }
        };
        let add_refs = |refs: &mut Vec<String>| {
            for path in &queued.attachments {
                if !refs.contains(path) {
                    refs.push(path.clone());
                }
            }
        };
        if current {
            let text = prepend(&self.chat.input.read(cx).value());
            self.chat.input.update(cx, |input, cx| {
                let end = input.value().encode_utf16().count();
                input.replace_text_in_range(Some(0..end), &text, w, cx);
                input.focus(w, cx);
            });
            add_refs(&mut self.chat.refs.items);
            self.schedule_draft_write(cx);
        } else {
            let draft = self.chat.drafts.by_chat.entry(key.clone()).or_default();
            draft.text = prepend(&draft.text);
            add_refs(&mut draft.items);
            let _ = crate::chat_drafts::write(&self.state, &key, Some(draft));
        }
    }

    pub(super) fn delivery_input(&self, input: Div, mentions: bool, cx: &Context<Self>) -> Div {
        let queued = self.chat.delivery.has_queued() && !self.chat.has_message;
        input
            .key_context("ChatComposer")
            .capture_action(
                cx.listener(move |s, a: &gpui_component::input::Enter, w, cx| {
                    cx.stop_propagation();
                    if a.secondary && s.chat.running().is_some() {
                        s.queue_message(s.chat.input.read(cx).value().trim().to_owned(), w, cx);
                    } else if mentions && !a.secondary {
                        s.choose_worker(w, cx);
                    } else {
                        s.send(w, cx);
                    }
                }),
            )
            .capture_action(cx.listener(|s, _: &ComposerLineBreak, w, cx| {
                cx.stop_propagation();
                s.chat.input.update(cx, |input, cx| {
                    input.replace_text_in_range(None, "\n", w, cx)
                });
            }))
            .when(queued && !mentions, |input| {
                input.capture_action(cx.listener(|s, _: &gpui_component::input::MoveUp, w, cx| {
                    cx.stop_propagation();
                    s.edit_queued_message(w, cx);
                }))
            })
            .when(mentions, |input| self.mention_keys(input, cx))
    }

    pub(super) fn delivery_actions(&self, cx: &Context<Self>) -> Option<Div> {
        if !self.blocks_new_message() || !self.chat.has_message {
            return None;
        }
        let can_steer = self.steering_available() && !self.chat.mentions.draft_addresses_worker;
        let can_queue = self.can_queue();
        let busy = self.chat.delivery.pending();
        if !can_steer && !can_queue {
            return Some(crate::views::caption(
                "Send this draft after the current work finishes.",
            ));
        }
        let queue = if can_steer {
            if cfg!(target_os = "macos") {
                "Queue ⌘↩"
            } else {
                "Queue Ctrl+↩"
            }
        } else {
            "Queue ↩"
        };
        Some(
            div()
                .flex()
                .justify_end()
                .gap(SPACE_6)
                .when(can_steer, |row| {
                    row.child(
                        Button::new("steer-message")
                            .compact()
                            .label("Steer ↩")
                            .tooltip("Send to the running turn")
                            .disabled(busy)
                            .on_click(cx.listener(|v, _, w, cx| {
                                let text = v.chat.input.read(cx).value().trim().to_owned();
                                if v.steering_available() && v.addressed_workers(&text).is_empty() {
                                    v.steer_message(text, w, cx);
                                }
                            })),
                    )
                })
                .when(can_queue, |row| {
                    row.child(
                        Button::new("queue-message")
                            .compact()
                            .label(queue)
                            .tooltip("Send after this turn")
                            .disabled(busy)
                            .on_click(cx.listener(|v, _, w, cx| {
                                v.queue_message(
                                    v.chat.input.read(cx).value().trim().to_owned(),
                                    w,
                                    cx,
                                )
                            })),
                    )
                }),
        )
    }
}

impl Delivery {
    pub(super) fn queued_message(&self, cx: &Context<FileManager>) -> Option<Div> {
        let queue = &self.queue;
        let message = queue.draft.as_ref()?;
        let label = if queue.held {
            "Held After Stop"
        } else {
            "Queued"
        };
        Some(
            div()
                .flex()
                .items_end()
                .justify_end()
                .gap(SPACE_6)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .max_w(gpui::relative(0.85))
                        .px(SPACE_12)
                        .py(SPACE_7)
                        .gap(SPACE_4)
                        .rounded(RADIUS_BUBBLE)
                        .bg(appearance::chat_bubble())
                        .child(caption(label))
                        .child(
                            div()
                                .font_family(appearance::reading_family())
                                .text_size(gpui::Pixels::from(appearance::reading_size()))
                                .child(message.content.clone()),
                        )
                        .when_some(queue.error.clone(), |card, error| {
                            card.child(caption(error))
                        }),
                )
                .child(
                    Button::new("edit-queued-message")
                        .label("Edit")
                        .accessible_as(accesskit::Role::Button, "Edit Queued Message")
                        .compact()
                        .tooltip("Return to Message Box")
                        .disabled(self.editing || self.queue.sending)
                        .on_click(cx.listener(|v, _, w, cx| v.edit_queued_message(w, cx))),
                ),
        )
    }
}
