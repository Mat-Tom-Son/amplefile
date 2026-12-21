//! Transcript virtualization, messages and turn summaries.
use super::*;

impl FileManager {
    pub(crate) fn transcript(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        use crate::transcript::{FirstMessage, LastMessage, PageDownMessages, PageUpMessages};
        self.chat
            .transcript
            .set_queued(self.chat.delivery.has_queued());
        self.chat.transcript.set_work(self.has_request_progress());
        self.chat.transcript.update_appearance(&self.chat.turns);
        self.chat.transcript.show_motion(
            &self.chat.messages,
            &self.chat.turns,
            !self.agent && self.chat.child.is_none() && !crate::appearance::reduce_motion(),
        );
        let focus = self.chat.transcript.focus.clone();
        let mut log = column()
            .id("transcript")
            .flex_1()
            .min_h_0()
            .key_context("ChatTranscript")
            .track_focus(&focus)
            .on_action(cx.listener(|this, _: &FirstMessage, w, cx| {
                this.chat.transcript.focus.focus(w);
                this.chat.transcript.first();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LastMessage, w, cx| {
                this.chat.transcript.focus.focus(w);
                this.chat.transcript.end();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageUpMessages, w, cx| {
                this.chat.transcript.focus.focus(w);
                this.chat.transcript.page(-w.viewport_size().height * 0.65);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PageDownMessages, w, cx| {
                this.chat.transcript.focus.focus(w);
                this.chat.transcript.page(w.viewport_size().height * 0.65);
                cx.notify();
            }));
        if self.chat.opening || self.chat.unavailable || self.chat.transcript.len() == 0 {
            let show_hint = !self.chat.opening
                && !self.chat.unavailable
                && !self.chat.models.open
                && !self.chat.models.context_open
                && !self.worker_mentions_open();
            return log
                .relative()
                .children(self.transcript_announcement())
                .justify_center()
                .items_center()
                .p(SPACE_24)
                .gap(SPACE_10)
                .when(self.chat.opening, |log| log.child(caption("Loading Chat…")))
                .when(self.chat.unavailable, |log| {
                    log.child(caption(
                        "This Chat is unavailable. Choose another Chat in the sidebar.",
                    ))
                })
                .when(show_hint && self.agent, |log| {
                    let hint = if self.chat.models.needs_setup() {
                        "Set up AI to start a Chat."
                    } else if self.sidebar.folders.is_empty() {
                        "Drop a file here to include it in your message."
                    } else {
                        "Type @ to choose a Worker or drop a file here."
                    };
                    let ui = crate::appearance::ui();
                    log.child(
                        amplefile_desktop::ui::icons::glyph("sparkle", SPACE_24)
                            .text_color(ui.palette.link),
                    )
                    .child(semantics::text(
                        "agent-welcome",
                        "AmpleFile Agent",
                        ui.metrics
                            .text(div(), Text::Title)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("AmpleFile Agent"),
                    ))
                    .child(semantics::text(
                        "agent-welcome-hint",
                        hint,
                        caption(hint).text_center(),
                    ))
                })
                .when(show_hint && !self.agent, |log| {
                    log.child(glyph(true, true, 52.))
                        .child(self.nav.place_name())
                });
        }
        let viewport = if self.agent {
            f32::from(window.viewport_size().width)
        } else {
            self.panel_width(window)
        };
        self.chat.transcript.sync_width(viewport);
        let content = if self.chat.transcript.virtualized() {
            let list = gpui::list(
                self.chat.transcript.list.clone(),
                cx.processor(|this, i, w, cx| {
                    this.transcript_line(i, gpui::Pixels::ZERO, None, w, cx)
                }),
            )
            .flex_1()
            .min_h_0();
            log.child(list)
        } else {
            let gutter = self.chat.transcript.scrollbar_gutter(self.agent);
            log = log
                .track_scroll(&self.chat.transcript.compact_scroll)
                .overflow_y_scroll()
                .scrollbar_width(gutter)
                .on_scroll_wheel(cx.listener(|view, _, _, cx| {
                    view.chat.transcript.cancel_resume();
                    cx.notify();
                }))
                .pt(if self.agent { SPACE_9 } else { SPACE_10 })
                .pb(SPACE_9);
            let mut pending = Vec::new();
            for i in 0..self.chat.transcript.len() {
                log = log.child(self.transcript_line(i, gutter, Some(&mut pending), window, cx));
            }
            self.chat
                .transcript
                .compact_view(log, self.agent, gutter, pending)
        };
        column()
            .id("transcript-shell")
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                column()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(content)
                    .child(self.chat.transcript.scrollbar()),
            )
            .children(self.transcript_announcement())
            .when(self.chat.transcript.away_from_latest(), |log| {
                let jump = row().flex_shrink_0().justify_center().py(SPACE_6).child(
                    Button::new("jump-to-latest")
                        .design(amplefile_desktop::ui::ButtonSize::Compact)
                        .label("↓ Latest")
                        .accessible_as(Role::Button, "Jump to Latest Message")
                        .on_click(cx.listener(|v, _, w, cx| {
                            v.chat.transcript.focus.focus(w);
                            v.chat.transcript.end();
                            cx.notify();
                        })),
                );
                let jump = if crate::appearance::reduce_motion() {
                    jump.into_any_element()
                } else {
                    jump.with_animation(
                        "jump-to-latest-entry",
                        Animation::new(std::time::Duration::from_millis(180))
                            .with_easing(crate::motion::smooth),
                        |jump, t| {
                            jump.opacity(t).paint_transform(gpui::PaintTransform::new(
                                0.96 + 0.04 * t,
                                gpui::point(gpui::Pixels::ZERO, SPACE_6 * (1. - t)),
                                gpui::point(0.5, 0.5),
                            ))
                        },
                    )
                    .into_any_element()
                };
                log.child(jump)
            })
    }

    fn transcript_announcement(&mut self) -> Option<impl IntoElement + use<>> {
        let label = self.announcement_label()?;
        let node_id = accessibility::id(("chat-announcement", &self.chat.id, self.chat.generation));
        Some(
            Description::new("chat-announcement", Role::Status, label)
                .identified_by(node_id)
                .properties(|node| node.set_live(Live::Polite))
                .wrap(div().absolute().size(gpui::Pixels::ZERO)),
        )
    }

    fn transcript_line(
        &mut self,
        index: usize,
        gutter: gpui::Pixels,
        pending: Option<&mut Vec<Entity<crate::chat_prose::Prose>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        use crate::appearance as style;
        use crate::transcript::Line;
        let viewport = if self.agent {
            f32::from(window.viewport_size().width)
        } else {
            self.panel_width(window)
        };
        // The panel includes a one-pixel divider. Give Markdown its actual reading
        // width during layout so wrapped lines count toward their message's height.
        let column_width = (viewport - f32::from(tokens::BORDER + gutter)).min(style::chat_width());
        let wrap = Transcript::line(gpui::Pixels::from(column_width), self.agent);
        let available = (column_width - f32::from(Transcript::inset(self.agent) * 2.)).max(1.);
        let Some(line) = self.chat.transcript.line(index) else {
            return wrap.into_any_element();
        };
        let mut pictures = Vec::<amplefile_engine::ChatToolImage>::new();
        let mut interruption = None;
        let mut steered = false;
        let mut chips = None;
        let mut steps = None;
        let mut file_message = None;
        let mut landing = None;
        let mut child_links = None;
        let mut question = None;
        let latest = index + 1 == self.chat.transcript.message_count();
        let text = match line {
            Line::Work => {
                return self
                    .request_progress(window, cx)
                    .map(|work| wrap.child(work).into_any_element())
                    .unwrap_or_else(|| div().into_any_element());
            }
            Line::Queued => {
                return wrap
                    .children(self.chat.delivery.queued_message(cx))
                    .into_any_element();
            }
            Line::Portable(i) => {
                let m = &self.chat.messages[i];
                match m.kind.as_deref() {
                    Some("context_compaction") => {
                        return wrap
                            .child(semantics::text(
                                SharedString::from(format!("summary-{}", m.id)),
                                m.content.clone(),
                                caption(m.content.clone()),
                            ))
                            .into_any_element();
                    }
                    Some("assistant_continuation") => {
                        let text = amplefile_engine::DELEGATED_FOLLOW_UP_NOTE;
                        return wrap
                            .child(semantics::text(
                                SharedString::from(format!("continuation-{}", m.id)),
                                text,
                                caption(text),
                            ))
                            .into_any_element();
                    }
                    _ => {}
                }
                steered = m.details.get("delivery").is_some_and(|v| v == "steer");
                interruption = self.saved_interruption(m, latest, cx);
                let reply = crate::chat_steps::saved_reply(m);
                let text = reply.text.to_owned();
                steps = self.saved_steps(m, reply, cx);
                if m.role == "assistant" {
                    child_links = self
                        .chat
                        .transcript
                        .saved_turn(i)
                        .and_then(|turn| self.child_links(Some(turn), cx));
                    file_message = Some(i);
                    if self.chat.transcript.latest_assistant == Some(i)
                        && !self.blocks_new_message()
                    {
                        landing = m
                            .details
                            .get("landing")
                            .and_then(|landing| Self::turn_summary(&m.id, landing));
                    }
                }
                if m.role == "user" {
                    chips = self.portable_attachment_chips(m, cx);
                }
                pictures.extend(
                    crate::chat_pictures::portable(m)
                        .filter_map(|item| serde_json::from_value(item.clone()).ok()),
                );
                (
                    m.id.clone(),
                    m.role == "user",
                    text,
                    chrono::DateTime::parse_from_rfc3339(&m.created_at)
                        .ok()
                        .map(|time| time.to_utc()),
                )
            }
            Line::Prompt(i) => {
                let t = &self.chat.turns[i];
                if t.delegated_follow_up {
                    return wrap
                        .child(
                            Description::new(
                                "delegated-follow-up",
                                Role::Note,
                                amplefile_engine::DELEGATED_FOLLOW_UP_NOTE,
                            )
                            .wrap(caption(amplefile_engine::DELEGATED_FOLLOW_UP_NOTE)),
                        )
                        .into_any_element();
                }
                chips = self.sent_attachment_chips(
                    t.attachments
                        .iter()
                        .map(|a| (a.kind.as_str(), a.target.as_str(), a.name.as_str())),
                    cx,
                );
                (
                    t.user_message_id(),
                    true,
                    t.request.prompt.clone(),
                    chrono::DateTime::from_timestamp_millis(t.started_at_ms as i64),
                )
            }
            Line::Reply(i) => {
                let t = &self.chat.turns[i];
                child_links = self.child_links(Some(t.request.id), cx);
                let text = if let Some(message) = t.presented_reply() {
                    let reply = crate::chat_steps::saved_reply(&message);
                    let text = reply.text.to_owned();
                    steps = self.saved_steps(&message, reply, cx);
                    text
                } else {
                    if t.tools.iter().any(|tool| tool.image.is_none()) {
                        steps = self.live_steps(t, cx);
                        question = self.child_question(t, cx);
                    }
                    t.reply.clone()
                };
                (
                    t.assistant_message_id(),
                    false,
                    text,
                    t.ended_at_ms
                        .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)),
                )
            }
            Line::Error(i) => {
                let turn = &self.chat.turns[i];
                let content = self.interrupted_turn(turn, latest, cx);
                return if let Some(error) = &turn.error {
                    Description::new(("turn-error", i), Role::Alert, error.clone())
                        .properties(|node| node.set_live(Live::Assertive))
                        .wrap(wrap.child(content))
                        .into_any_element()
                } else {
                    wrap.child(content).into_any_element()
                };
            }
            Line::Compacted => {
                return wrap
                    .child(caption(
                        "Earlier messages were summarized. Your Chat history is still available.",
                    ))
                    .into_any_element();
            }
            Line::HistoryNotice(i, j) => {
                let message = &self.chat.turns[i].history_notices[j];
                return wrap
                    .child(
                        Description::new(("history-notice", j), Role::Status, message.clone())
                            .properties(|node| node.set_live(Live::Polite))
                            .wrap(caption(message.clone())),
                    )
                    .into_any_element();
            }
            Line::Working(i) => {
                let turn = &self.chat.turns[i];
                let working = semantics::text(
                    "chat-working",
                    "Working…",
                    crate::motion::chat::Shimmer {
                        id: SharedString::from(format!("{}-working", turn.request.id)).into(),
                        label: "Working…".into(),
                    },
                );
                let id = turn.assistant_message_id();
                let status = if let Some(question) = self.child_question(turn, cx) {
                    row().pt(SPACE_8).child(question)
                } else {
                    crate::chat_steps::turn_steps(&id, div().child(working), true)
                };
                let row = Transcript::assistant(wrap, self.agent)
                    .children(self.child_links(Some(turn.request.id), cx))
                    .child(status);
                return row
                    .when_some(
                        self.chat.transcript.reply_entrance.sample(&id, 8., window),
                        |row, (transform, opacity)| row.opacity(opacity).paint_transform(transform),
                    )
                    .into_any_element();
            }
            Line::Steps(i) => {
                let turn = &self.chat.turns[i];
                let id = turn.assistant_message_id();
                let row = Transcript::assistant(wrap, self.agent)
                    .when(!self.agent && !turn.status.is_terminal(), |row| {
                        row.pt(SPACE_7 + SPACE_12)
                    })
                    .children(self.live_steps(turn, cx))
                    .children(self.child_links(Some(turn.request.id), cx))
                    .children(
                        self.child_question(turn, cx)
                            .map(|button| row().pt(SPACE_8).child(button)),
                    );
                return row
                    .when_some(
                        self.chat.transcript.reply_entrance.sample(&id, 8., window),
                        |row, (transform, opacity)| row.opacity(opacity).paint_transform(transform),
                    )
                    .into_any_element();
            }
            Line::Picture(i, j) => {
                let tool = &self.chat.turns[i].tools[j];
                let id = tool.id.clone();
                let picture = tool
                    .image
                    .clone()
                    .map(|picture| self.chat_picture(&id, picture, available.into(), cx));
                return wrap.children(picture).into_any_element();
            }
        };
        let (id, user, content, timestamp) = text;
        let files = file_message
            .and_then(|index| self.reply_files(index, gpui::Pixels::from(available), cx));
        let content: SharedString = content.into();
        let mut text_width = (available - f32::from(SPACE_4)).max(1.);
        if user {
            // The panel limits the bubble by both the viewport and the reading measure.
            let limit = if self.agent {
                available * 0.85
            } else {
                (available * 0.88).min(style::chat_width() * 0.82)
            };
            let limit = (limit - f32::from(SPACE_12 * 2.)).max(1.);
            text_width = if content.len() > 512 {
                limit
            } else {
                content
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(|line| {
                        let mut run = window.text_style().to_run(line.len());
                        run.font.family = style::reading_family();
                        let shaped = window.text_system().shape_line(
                            line.to_owned().into(),
                            gpui::Pixels::from(style::reading_size()),
                            &[run],
                            None,
                        );
                        f32::from(shaped.width).ceil() + 1.
                    })
                    .fold(1., f32::max)
                    .min(limit)
            };
        }
        let saved_reply = match line {
            Line::Portable(i) => self.chat.messages[i].role == "assistant",
            Line::Reply(i) => self.chat.turns[i].status.is_terminal(),
            _ => false,
        };
        let links = saved_reply.then(|| self.reply_file_links(cx)).flatten();
        let body = crate::chat_prose::message(&id, content.clone(), text_width, links, window, cx);
        if let Some(pending) = pending
            && body.read(cx).waiting_for_layout()
        {
            pending.push(body.clone());
        }
        let paragraph_margin = if self.agent {
            0.
        } else {
            style::paragraph_gap()
        };
        let surface = if user {
            Transcript::user_bubble(style::chat_bubble(), gpui::Pixels::from(paragraph_margin))
        } else {
            column()
                .flex_shrink_0()
                .when(self.agent, |surface| surface.px(SPACE_2))
        }
        .child(body);
        let reply_footer =
            !user && !self.agent && interruption.is_none() && files.is_none() && landing.is_none();
        let message_focus = window
            .use_keyed_state(
                SharedString::from(format!("message-focus-{id}")),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let message_focused = message_focus.contains_focused(window, cx);
        let wrap = if user {
            wrap
        } else {
            Transcript::assistant(wrap, self.agent)
        };
        let row = wrap
            .id(SharedString::from(format!("message-row-{id}")))
            .track_focus(&message_focus)
            .group("chat-message")
            .when(user, |d| d.items_end())
            .children(chips)
            .children(steps)
            .children(child_links)
            .children(question.map(|button| row().pt(SPACE_8).child(button)))
            .when(!content.is_empty(), |message| {
                message.child(
                    Description::new(
                        SharedString::from(format!("chat-message-{id}")),
                        Role::Paragraph,
                        content.to_string(),
                    )
                    .wrap(surface),
                )
            })
            .children(interruption)
            .children(files)
            .children(landing)
            .when_some(timestamp.filter(|_| !content.is_empty()), |d, time| {
                let copied_at = self
                    .chat
                    .copied_message
                    .as_ref()
                    .filter(|(copied, _)| copied == &id)
                    .map(|(_, started)| *started);
                let copied = copied_at.is_some();
                let message_id = id.clone();
                let copy_id = SharedString::from(format!("copy-{id}"));
                let label = if copied {
                    "Copied Message"
                } else {
                    "Copy Message"
                };
                let copy = Description::new(copy_id.clone(), Role::Button, label).press(
                    Transcript::copy(style::ui(), copy_id, self.agent)
                        .tooltip(move |_w, cx| crate::controls::tooltip(label, cx))
                        .child(copied_at.map_or_else(
                            || crate::motion::chat::control_icon("copy", 13.).into_any_element(),
                            |started| {
                                crate::motion::copied_check(started, window).into_any_element()
                            },
                        )),
                    cx.listener(move |v, _, _, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(content.to_string()));
                        let id = message_id.clone();
                        let stamp = (id, std::time::Instant::now());
                        v.chat.copied_message = Some(stamp.clone());
                        cx.spawn(async move |view, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(1500))
                                .await;
                            let _ = view.update(cx, |v, cx| {
                                if v.chat.copied_message.as_ref() == Some(&stamp) {
                                    v.chat.copied_message = None;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                        cx.notify();
                    }),
                );
                let time = div()
                    .id(SharedString::from(format!("message-time-{id}")))
                    .opacity(if copied || message_focused { 1. } else { 0. })
                    .group_hover("chat-message", |d| d.opacity(1.))
                    .transition_feedback(100, None)
                    .text_size(crate::appearance::ui().metrics.font(Text::Caption))
                    .text_color(rgb(MUTED))
                    .child(
                        time.with_timezone(&chrono::Local)
                            .format("%b %-d, %-I:%M %p")
                            .to_string(),
                    )
                    .when(steered, |footer| footer.child(caption("Sent Mid-Turn")))
                    .when(copied, |footer| footer.child(caption("Copied Message")));
                let copy = copy.into_any_element();
                let time = time.into_any_element();
                let metadata = if user && !self.agent {
                    [time, copy]
                } else {
                    [copy, time]
                };
                d.child(
                    Transcript::footer(user, self.agent)
                        .when(reply_footer, |footer| {
                            footer.mt(SPACE_2.max(gpui::Pixels::from(paragraph_margin)))
                        })
                        .id(SharedString::from(format!("message-footer-{id}")))
                        .opacity(if copied || message_focused { 1. } else { 0. })
                        .group_hover("chat-message", |style| style.opacity(1.))
                        .when(!self.agent, |footer| {
                            footer.map(|mut footer| {
                                footer.interactivity().set_style_transition(
                                    gpui::StyleTransition {
                                        easing: crate::motion::ease,
                                        ..crate::controls::transition(120, None)
                                    },
                                );
                                footer
                            })
                        })
                        .children(metadata),
                )
            })
            .children(
                pictures
                    .into_iter()
                    .map(|image| self.chat_picture(&id, image, available.into(), cx)),
            );
        let entrance = if matches!(line, Line::Reply(_)) {
            &mut self.chat.transcript.reply_entrance
        } else {
            &mut self.chat.transcript.message_entrance
        };
        row.when_some(
            entrance.sample(&id, 8., window),
            |row, (transform, opacity)| row.opacity(opacity).paint_transform(transform),
        )
        .into_any_element()
    }
    fn turn_summary(id: &str, landing: &serde_json::Value) -> Option<impl IntoElement + use<>> {
        let summary = landing["summary"].as_str()?.trim();
        if summary.is_empty() {
            return None;
        }
        let card = column()
            .gap(SPACE_5)
            .rounded(RADIUS_SOFT)
            .p(SPACE_9)
            .bg(rgb(Color::Button))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Turn Summary"),
            )
            .child(caption(summary.to_owned()))
            .children(
                landing["nextActions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|action| action.as_str())
                    .map(|action| caption(format!("•  {action}"))),
            );
        Some(crate::motion::chat::Landing {
            id: SharedString::from(format!("landing-{id}")).into(),
            card: div()
                .child(Description::new("turn-summary", Role::Group, "Turn Summary").wrap(card)),
        })
    }
}
