use super::*;
use crate::appearance::theme::Color;
use crate::semantics::{self, Description};
use crate::{
    appearance::rgb,
    chat::{NoticeRetry, PanelTab},
    controls::{Button, ControlFeedback},
    views::{ACTIVE, BLUE, CONTROL, MUTED, caption, column, glyph, icon, row},
};
use accesskit::{Action, ActionData, ActionRequest, Live, Role};
use amplefile_desktop::ui::{Field, FieldKind, IconButton, IconButtonSize, tokens};
use gpui::{Animation, AnimationExt, Div, FontWeight, SharedString, Stateful, div};
use gpui_component::{Disableable, Sizable, input::Input};
use std::rc::Rc;

#[path = "chat_announcement.rs"]
pub(super) mod announcement;

impl FileManager {
    pub(crate) fn chat_harness_mark(&self) -> Option<impl IntoElement + use<>> {
        use amplefile_engine::Harness::*;
        let harness = self
            .chat
            .turns
            .last()
            .filter(|turn| !turn.status.is_terminal())
            .map(|turn| turn.request.harness)
            .or_else(|| self.chat.models.selected.as_ref().map(|choice| choice.id))
            .or_else(|| self.chat.turns.last().map(|turn| turn.request.harness))
            .or_else(|| {
                let last = self
                    .chat
                    .messages
                    .get(self.chat.transcript.latest_assistant?)?;
                let provider = last
                    .details
                    .get("turnModel")
                    .or_else(|| last.details.get("interruption"))?
                    .get("provider")?
                    .as_str()?;
                amplefile_engine::Harness::ALL
                    .into_iter()
                    .find(|harness| harness.id() == provider)
            })?;
        let asset = match harness {
            ClaudeCode => "harness-claude",
            Codex => "harness-codex",
            Antigravity => "harness-antigravity",
            Copilot => "harness-copilot",
            Pi => "harness-pi",
        };
        let mark = div()
            .id("chat-harness")
            .flex_shrink_0()
            .child(icon(asset, 14., MUTED))
            .tooltip(move |_, cx| crate::controls::tooltip(harness.label(), cx));
        let mark = if crate::appearance::reduce_motion() {
            mark.into_any_element()
        } else {
            mark.with_animation(
                asset,
                Animation::new(std::time::Duration::from_millis(180))
                    .with_easing(crate::motion::ease_out),
                |mark, t| {
                    mark.opacity(t).paint_transform(gpui::PaintTransform::new(
                        0.6 + 0.4 * t,
                        gpui::Point::default(),
                        gpui::point(0.5, 0.5),
                    ))
                },
            )
            .into_any_element()
        };
        Some(
            Description::new(
                "chat-harness-mark",
                Role::Image,
                format!("Runs on {}", harness.label()),
            )
            .wrap(mark),
        )
    }

    pub(super) fn chat_notice(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let error = self.chat.error.as_ref()?;
        let retry = self
            .chat
            .retry_error
            .as_ref()
            .filter(|(message, retry)| {
                message == error
                    && !self.chat.busy
                    && (matches!(retry, NoticeRetry::Read) || self.chat.has_message)
            })
            .map(|(_, retry)| *retry);
        let notice = row()
            .justify_between()
            .items_start()
            .gap(px(8.))
            .mx(px(12.))
            .child(
                caption(error.clone())
                    .min_w_0()
                    .text_color(rgb(Color::DangerText)),
            )
            .child(
                Button::new("dismiss-chat-notice")
                    .compact()
                    .ghost()
                    .label("Dismiss")
                    .accessible()
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.chat.error = None;
                        v.chat.retry_error = None;
                        cx.notify();
                    })),
            )
            .when_some(retry, |notice, retry| {
                notice.child(
                    Button::new("retry-chat-notice")
                        .compact()
                        .ghost()
                        .label("Try Again")
                        .accessible()
                        .on_click(cx.listener(move |v, _, w, cx| match retry {
                            NoticeRetry::Read => v.retry_chat_read(cx),
                            NoticeRetry::Send => v.send(w, cx),
                        })),
                )
            });
        Some(Description::new("chat-notice", Role::Alert, error.clone()).wrap(notice))
    }

    pub(super) fn transcript(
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
            return log
                .relative()
                .children(self.transcript_announcement())
                .justify_center()
                .items_center()
                .p(px(25.))
                .gap(px(10.))
                .when(self.chat.opening, |log| log.child(caption("Loading Chat…")))
                .when(self.chat.unavailable, |log| {
                    log.child(caption(
                        "This Chat is unavailable. Choose another Chat in the sidebar.",
                    ))
                })
                .when(
                    !self.chat.opening && !self.chat.unavailable && !self.agent,
                    |log| log.child(glyph(true, true, 52.)).child(self.place_name()),
                );
        }
        let content = if self.chat.transcript.virtualized() {
            let list = gpui::list(
                self.chat.transcript.list.clone(),
                cx.processor(|this, i, w, cx| this.transcript_line(i, w, cx)),
            )
            .flex_1()
            .min_h_0();
            log.child(list)
        } else {
            log = log
                .track_scroll(&self.chat.transcript.compact_scroll)
                .overflow_y_scroll()
                .on_scroll_wheel(cx.listener(|_, _, _, cx| cx.notify()))
                .pt(px(if self.agent { 9. } else { 21. }))
                .pb(px(9.));
            for i in 0..self.chat.transcript.len() {
                log = log.child(self.transcript_line(i, window, cx));
            }
            self.chat.transcript.compact_view(log)
        };
        column()
            .id("transcript-shell")
            .relative()
            .flex_1()
            .min_h_0()
            .child(content)
            .children(self.transcript_announcement())
            .when(self.chat.transcript.away_from_latest(), |log| {
                let jump = div().absolute().right(px(24.)).bottom(px(10.)).child(
                    Button::new("jump-to-latest")
                        .compact()
                        .label("↓ Latest")
                        .on_click(cx.listener(|v, _, _, cx| {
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
                                gpui::point(px(0.), px(6. * (1. - t))),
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
                .wrap(div().absolute().size(px(0.))),
        )
    }

    fn transcript_line(
        &mut self,
        index: usize,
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
        let column_width = (viewport - 1.).min(style::chat_width());
        let inset = if self.agent { 20. } else { 32. };
        let wrap = column()
            .w(px(column_width))
            .flex_shrink_0()
            .mx_auto()
            .px(px(inset))
            .py(px(7.));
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
                steps = self.saved_steps(m, cx);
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
                    crate::chat_interruptions::saved_reply_text(m).to_owned(),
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
                if t.tools.iter().all(|tool| tool.image.is_some()) {
                    child_links = self.child_links(Some(t.request.id), cx);
                }
                (
                    t.assistant_message_id(),
                    false,
                    t.reply.clone(),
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
                let row = wrap
                    .children(self.child_links(Some(turn.request.id), cx))
                    .child(crate::chat_steps::turn_steps(
                        &id,
                        div().child(working),
                        true,
                    ));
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
                let row = wrap
                    .children(self.live_steps(turn, cx))
                    .children(self.child_links(Some(turn.request.id), cx));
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
                    .map(|picture| self.chat_picture(&id, picture, cx));
                return wrap.children(picture).into_any_element();
            }
        };
        let (id, user, content, timestamp) = text;
        let files = file_message.and_then(|index| self.reply_files(index, cx));
        let content: SharedString = content.into();
        let available = (column_width - 2. * inset).max(1.);
        let mut text_width = available - 4.;
        if user {
            // Short prompts hug their text. A long or multiline prompt uses the
            // same 85% maximum as the release, regardless of the selected font.
            let limit = (available * 0.85 - 24.).max(1.);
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
                            px(style::reading_size()),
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
        let surface = column()
            .flex_shrink_0()
            .when(user, |d| {
                d.px(px(12.))
                    .pt(px(7.))
                    .pb(px(7. + style::paragraph_gap()))
                    .rounded(px(16.))
                    .bg(style::chat_bubble())
            })
            .when(!user, |d| d.px(px(2.)).py(px(6.)))
            .child(body);
        let message_focus = window
            .use_keyed_state(
                SharedString::from(format!("message-focus-{id}")),
                cx,
                |_, cx| cx.focus_handle(),
            )
            .read(cx)
            .clone();
        let message_focused = message_focus.contains_focused(window, cx);
        let row = wrap
            .id(SharedString::from(format!("message-row-{id}")))
            .track_focus(&message_focus)
            .group("chat-message")
            .when(user, |d| d.items_end())
            .children(chips)
            .children(steps)
            .children(child_links)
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
                let copy_ink = if self.agent {
                    Color::TextMuted
                } else {
                    Color::TextSubtle
                };
                let copy_hover_ink = if self.agent { copy_ink } else { Color::Text };
                let copy = Description::new(copy_id.clone(), Role::Button, label).press(
                    row()
                        .id(copy_id)
                        .justify_center()
                        .w(px(22.))
                        .h(px(20.))
                        .rounded(px(5.))
                        .cursor_default()
                        .text_color(rgb(copy_ink))
                        .opacity(if copied || self.agent { 1. } else { 0.6 })
                        .hover(|style| {
                            style
                                .opacity(1.)
                                .bg(rgb(Color::RowHover))
                                .text_color(rgb(copy_hover_ink))
                        })
                        .in_focus(|style| {
                            style
                                .opacity(1.)
                                .bg(rgb(Color::RowHover))
                                .text_color(rgb(copy_hover_ink))
                        })
                        .transition_feedback(
                            if self.agent { 100 } else { 110 },
                            (!self.agent).then_some(crate::controls::CONTROL_PRESS_SCALE),
                        )
                        .tooltip(move |_, cx| crate::controls::tooltip(label, cx))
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
                d.child(
                    row()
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
                        .h(px(24.))
                        .mt(px(2.))
                        .gap(px(4.))
                        .when(user, |d| d.mb(px(-8.)))
                        .child(copy)
                        .child(
                            div()
                                .id(SharedString::from(format!("message-time-{id}")))
                                .opacity(if copied || message_focused { 1. } else { 0. })
                                .group_hover("chat-message", |d| d.opacity(1.))
                                .transition_feedback(100, None)
                                .text_size(px(11.))
                                .text_color(rgb(MUTED))
                                .child(
                                    time.with_timezone(&chrono::Local)
                                        .format("%b %-d, %-I:%M %p")
                                        .to_string(),
                                )
                                .when(steered, |footer| footer.child(caption("Sent Mid-Turn")))
                                .when(copied, |footer| footer.child(caption("Copied Message"))),
                        ),
                )
            })
            .children(
                pictures
                    .into_iter()
                    .map(|image| self.chat_picture(&id, image, cx)),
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
            .gap(px(5.))
            .rounded(px(8.))
            .p(px(9.))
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

    fn follow_up_prompt(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.agent
            || self.chat.opening
            || self.chat.unavailable
            || self.blocks_new_message()
            || self.chat.tab != PanelTab::Chat
        {
            return None;
        }
        let index = self.chat.transcript.latest_assistant?;
        let prompt = self
            .chat
            .messages
            .get(index)?
            .details
            .get("landing")?
            .get("followUpPrompt")?
            .as_str()?
            .trim()
            .to_owned();
        if prompt.is_empty() {
            return None;
        }
        let accent = self
            .folder
            .as_ref()
            .and_then(|folder| self.extras.styles.get(&folder.id).map(|style| style.color))
            .unwrap_or(crate::appearance::theme::SUGGESTED_PROMPT_ACCENT);
        let text = rgb(Color::AccentText);
        let outline = gpui::rgb(accent);
        let tint = |a| gpui::Rgba { a, ..outline };
        let highlight = move |mut style: gpui::StyleRefinement| {
            style.box_shadow = Some(vec![crate::controls::focus_ring(tint(0.12), 3.)]);
            style.bg(tint(0.17)).text_color(text).border_color(outline)
        };
        let tooltip = SharedString::from(prompt.clone());
        Some(
            Description::new(
                "suggested-follow-up",
                Role::Button,
                format!("Use suggested prompt: {prompt}"),
            )
            .press(
                row()
                    .id("suggested-follow-up")
                    .h(px(28.))
                    .px(px(9.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(tint(0.38))
                    .bg(tint(0.11))
                    .text_color(text)
                    .cursor_default()
                    .transition_feedback_with(160, None, crate::motion::smooth)
                    .hover(highlight)
                    .in_focus(highlight)
                    .tooltip(move |_, cx| crate::controls::tooltip(tooltip.clone(), cx))
                    .child(div().truncate().text_size(px(12.)).child(prompt.clone())),
                cx.listener(move |view, _, w, cx| {
                    if !view.blocks_new_message() {
                        view.chat.input.update(cx, |input, cx| {
                            input.set_value(prompt.clone(), w, cx);
                            input.focus(w, cx);
                        });
                    }
                }),
            ),
        )
    }
    pub(super) fn worker_chat_header(&self, cx: &Context<Self>) -> gpui::AnyElement {
        let title = self
            .chat
            .chats
            .iter()
            .find(|c| c.id == self.chat.id)
            .map_or("New Chat", |c| c.title.as_str())
            .to_owned();
        let view = cx.weak_entity();
        let back_label = self.back_label();
        let header = row()
            .id("worker-chat-header")
            .w_full()
            .h(px(56.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(6.))
            .child(
                Description::new("back-from-chat", Role::Button, back_label).press(
                    row()
                        .id("back-from-chat")
                        .w(px(28.))
                        .h(px(26.))
                        .flex_shrink_0()
                        .justify_center()
                        .rounded_full()
                        .control_feedback()
                        .tooltip(move |_, cx| crate::controls::tooltip(back_label, cx))
                        .child(icon("back-20", 16., MUTED)),
                    cx.listener(|v, _, w, cx| v.show_folder_panel(v.chat.return_to_history, w, cx)),
                ),
            )
            .child(
                Button::new("worker-chat-title")
                    .ghost()
                    .compact()
                    .min_w_0()
                    .px(px(6.))
                    .h(px(26.))
                    .gap(px(4.))
                    .cursor_default()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(crate::appearance::text_size()))
                            .font_family(
                                if crate::appearance::reading_family()
                                    == crate::appearance::interface_family()
                                {
                                    crate::appearance::strong_reading_family()
                                } else {
                                    crate::appearance::interface_family()
                                },
                            )
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.clone()),
                    )
                    .child(icon("chevron", 10., MUTED))
                    .dropdown_menu(title.clone(), move |mut menu, w, cx| {
                        let new_view = view.clone();
                        menu = menu.entry(crate::menus::PopupMenuItem::new("New Chat").on_click(
                            move |_, w, cx| {
                                let _ = new_view.update(cx, |v, cx| v.new_worker_message(w, cx));
                            },
                        ));
                        crate::child_chats::chat_menu(menu, view.clone(), w, cx)
                    }),
            )
            .children(self.chat_harness_mark());
        header.into_any_element()
    }
    pub(super) fn composer(&self, footer: Div, window: &Window, cx: &Context<Self>) -> Div {
        let running = self.blocks_new_message();
        let can_send = self.chat.has_message
            && self.chat.refs.checking == 0
            && (!self.chat.busy || !self.agent && self.chat.opening)
            && self.chat.deferred_send.is_none();
        let panel_width = if self.agent {
            f32::from(window.viewport_size().width)
        } else {
            self.panel_width(window)
        };
        // GPUI's text input needs a measured width for its text and caret layout.
        let chat_panel = !self.agent && self.chat.tab == PanelTab::Chat;
        let ui = crate::appearance::ui();
        let input_width = if self.agent {
            px((panel_width - 72.).max(1.))
        } else {
            Field::composer_text_width(px(panel_width), chat_panel)
        };
        let field_focused = self.chat.input.read(cx).focus_handle(cx).is_focused(window)
            || self.chat.send_focus.is_focused(window);
        let accent = gpui::rgb(crate::appearance::accent_roles().focus);
        let mentions = self.worker_mentions(cx);
        let mention_keys = mentions.is_some();
        let enabled = !self.chat.stopping && (running || can_send);
        let label = if self.chat.stopping {
            "Stopping"
        } else if running && self.agent {
            "Stop"
        } else if running {
            "Stop Worker"
        } else if can_send {
            "Send Message"
        } else {
            "Send"
        };
        let tooltip = match label {
            "Stopping" if cfg!(target_os = "macos") => "Stopping (⌘.)",
            "Stop Worker" if cfg!(target_os = "macos") => "Stop Worker (⌘.)",
            "Stop" if cfg!(target_os = "macos") => "Stop (⌘.)",
            "Stopping" => "Stopping (Ctrl+.)",
            "Stop Worker" => "Stop Worker (Ctrl+.)",
            "Stop" => "Stop (Ctrl+.)",
            _ => "Send Message (Return)",
        };
        let command = if self.agent {
            crate::controls::agent_composer_button(tooltip, running, enabled)
        } else {
            IconButton::new(
                ui,
                "send-stop",
                tooltip,
                if running {
                    "stop"
                } else if chat_panel {
                    "send"
                } else {
                    "message-send"
                },
            )
            .size(IconButtonSize::Send)
            .selected(enabled)
            .disabled(!enabled)
            .build()
        }
        .flex_shrink_0();
        let command = if chat_panel {
            command
                .opacity(1.)
                .transition_feedback(110, enabled.then_some(crate::controls::CONTROL_PRESS_SCALE))
                .on_hover(cx.listener(|view, hovered, _, cx| {
                    let motion = view.chat.send_motion.get_mut();
                    if motion.hovered != *hovered {
                        motion.hovered = *hovered;
                        cx.notify();
                    }
                }))
                .when(enabled, |command| {
                    command
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|view, _, _, cx| {
                                view.chat.send_motion.get_mut().pressed = true;
                                cx.notify();
                            }),
                        )
                        .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::release_send))
                        .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::release_send))
                })
        } else {
            command
        };
        let desc = Description::new("composer-command", Role::Button, label);
        let desc = if enabled {
            desc.focused_with(self.chat.send_focus.clone())
        } else {
            desc
        };
        let command = if enabled {
            desc.press(
                command,
                cx.listener(move |this, _, w, cx| {
                    if running {
                        this.stop(w, cx)
                    } else {
                        this.send(w, cx)
                    }
                }),
            )
            .into_any_element()
        } else {
            desc.properties(|node| node.set_disabled())
                .wrap(command)
                .into_any_element()
        };
        let command = if chat_panel {
            let focused = self.chat.send_focus.is_focused(window);
            self.chat
                .send_motion
                .borrow_mut()
                .paint(command, enabled, focused, window)
        } else {
            command
        };
        footer
            .relative()
            .when_some(mentions, |footer, menu| {
                footer.child(
                    div()
                        .absolute()
                        .bottom(gpui::relative(1.))
                        .left(Field::composer_inset(chat_panel))
                        .right(Field::composer_inset(chat_panel))
                        .mb(tokens::SPACE_4)
                        .child(
                            gpui::deferred(menu.when(
                                !crate::appearance::reduce_motion(),
                                |menu| {
                                    menu.capture_paint(self.chat.composer_motion.mentions.clone())
                                },
                            ))
                            .with_priority(1),
                        ),
                )
            })
            .children(self.follow_up_prompt(cx))
            .children(self.reference_chips(cx))
            .child(
                (if self.agent {
                    row()
                        .bg(rgb(CONTROL))
                        .rounded(px(17.))
                        .border_1()
                        .border_color(rgb(if field_focused { BLUE } else { ACTIVE }))
                        .p(tokens::SPACE_3)
                        .pl(tokens::SPACE_10)
                } else {
                    Field::layout(ui, FieldKind::Message)
                        .when(field_focused, |field| field.border_color(accent))
                })
                .id("composer-drop")
                .map(|mut row| {
                    row.interactivity()
                        .set_style_transition(gpui::StyleTransition {
                            easing: crate::motion::smooth,
                            ..crate::controls::transition(180, None)
                        });
                    row
                })
                .relative()
                .children(self.tour.mark(tour::Step::Message, cx))
                .w_full()
                .when(!self.agent, |row| {
                    row.drag_over::<crate::transfers::Dragged>(|s, _, _, _| {
                        s.border_color(rgb(Color::AccentText))
                    })
                    .drag_over::<gpui::ExternalPaths>(|s, _, _, _| {
                        s.border_color(rgb(Color::AccentText))
                    })
                    .on_drop(cx.listener(|s, files: &crate::transfers::Dragged, _, cx| {
                        cx.stop_propagation();
                        s.drop_worker_files(files.paths(), cx)
                    }))
                    .on_drop(cx.listener(
                        |s, files: &gpui::ExternalPaths, _, cx| {
                            cx.stop_propagation();
                            s.drop_worker_files(files.paths().to_vec(), cx)
                        },
                    ))
                })
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        this.chat.input.update(cx, |s, cx| s.focus(w, cx))
                    }),
                )
                .child(
                    div()
                        .relative()
                        .w(input_width)
                        .min_h(if self.agent {
                            tokens::TOOL_GROUP_HEIGHT
                        } else {
                            ui.metrics.message_entry()
                        })
                        .map(|input| self.delivery_input(input, mention_keys, cx))
                        .child(self.composer_entry(input_width, cx)),
                )
                .child(command)
                .when(chat_panel, |row| {
                    row.children(self.chat.composer_motion.field_ring(
                        field_focused,
                        accent,
                        window,
                    ))
                }),
            )
            .children(self.delivery_actions(cx))
            .child(self.model_control(cx).when(!self.agent, |row| {
                row.mt(tokens::SPACE_6)
                    .ml(tokens::SPACE_8)
                    .mr(tokens::SPACE_9)
            }))
            .children(self.chat.composer_motion.mention_exit(mention_keys, window))
    }
    fn release_send(&mut self, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.chat.send_motion.get_mut().pressed) {
            cx.notify();
        }
    }

    fn composer_entry(&self, width: gpui::Pixels, cx: &Context<Self>) -> impl IntoElement {
        let disabled = self.agent_send_pending();
        let input = self.chat.input.read(cx);
        let label = if self.agent {
            "Message AmpleFile Agent".into()
        } else if self.chat.tab == PanelTab::Chat || self.reference_summary().0 > 0 {
            self.composer_hint()
        } else {
            "Message the Worker".into()
        };
        let description = Description::new("composer-entry", Role::TextInput, label)
            .focused_with(input.focus_handle(cx))
            .properties(|node| {
                node.set_value(input.value().to_string());
                if disabled {
                    node.set_disabled();
                }
            });
        let description = if disabled {
            description
        } else {
            description.actions(
                &[Action::SetValue],
                Rc::new(cx.listener(|view, request: &ActionRequest, w, cx| {
                    if view.agent_send_pending() {
                        return;
                    }
                    if let Some(ActionData::Value(value)) = &request.data {
                        view.chat.input.update(cx, |input, cx| {
                            input.set_value(value.to_string(), w, cx);
                            input.focus(w, cx);
                        });
                    }
                })),
            )
        };
        description.wrap(
            Input::new(&self.chat.input)
                .disabled(disabled)
                .w(width)
                .appearance(false)
                .when(!self.agent, |input| {
                    let m = crate::appearance::ui().metrics;
                    input
                        .with_size(m.message_entry())
                        .text_size(m.font(tokens::Text::Body))
                        .line_height(m.line(tokens::Text::Body))
                        .px_0()
                        .py_0()
                }),
        )
    }

    fn model_control(&self, cx: &Context<Self>) -> Div {
        let picker = &self.chat.models;
        let setup = picker.needs_setup();
        let caption_text = if self.agent && setup {
            "Choose Model".into()
        } else {
            picker.label()
        };
        let name = if setup {
            caption_text.clone()
        } else {
            let owner = if self.agent {
                "the AmpleFile Agent"
            } else {
                self.folder
                    .as_ref()
                    .map_or("the Worker", |folder| folder.name.as_str())
            };
            format!("Change the model saved for {owner}. Selected model: {caption_text}")
        };
        let expanded = picker.open;
        let info = !self.agent && self.chat.tab == PanelTab::Info;
        let label = if info {
            let ui = crate::appearance::ui();
            ui.metrics
                .text(row(), tokens::Text::Caption)
                // The kit's custom 20 px size supplies 4 px on each side.
                .px(if setup {
                    tokens::SPACE_5
                } else {
                    tokens::SPACE_2
                })
                .gap(tokens::SPACE_4)
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(ui.palette.muted)
                .child(div().min_w_0().truncate().child(caption_text))
                .when(!setup, |label| {
                    label.child(icon(
                        "chevron-down",
                        f32::from(tokens::COMPOSER_META_ICON),
                        MUTED,
                    ))
                })
                .into_any_element()
        } else {
            caption(caption_text).truncate().into_any_element()
        };
        let control = Button::new("harness-picker")
            .accessible_as(Role::Button, name)
            .accessible_properties(move |node| {
                if !setup {
                    node.set_has_popup(accesskit::HasPopup::Listbox);
                    node.set_expanded(expanded);
                    if expanded {
                        node.set_controls(vec![crate::accessibility::id("composer-model-list")]);
                    }
                }
            })
            .relative()
            .children(self.tour.mark(tour::Step::Model, cx))
            .compact()
            .ghost()
            .disabled(self.chat.running().is_some() || self.chat.busy)
            .when(info, |control| {
                control
                    .with_size(tokens::COMPOSER_META_HEIGHT)
                    .h(tokens::COMPOSER_META_HEIGHT)
            })
            .child(label);
        if picker.needs_setup() {
            return row().child(
                control
                    .when(self.agent, |button| {
                        button.child(icon("chevron-down", 12., MUTED))
                    })
                    .on_click(cx.listener(|v, _, w, cx| v.show_models(false, w, cx))),
            );
        }
        row()
            .child(
                crate::motion::MotionPopover::new(
                    "chat-models",
                    picker.open,
                    control
                        .when(!info, |control| {
                            control.child(icon("chevron-down", 12., MUTED))
                        })
                        .on_click(cx.listener(|v, event: &gpui::ClickEvent, w, cx| {
                            if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                                v.show_models(false, w, cx);
                            }
                        })),
                    cx.listener(|v, open, w, cx| {
                        if *open != v.chat.models.open {
                            v.show_models(false, w, cx);
                        }
                    }),
                )
                .composer(
                    picker.panel_bounds.get(),
                    self.agent,
                    px(if self.agent { 5. } else { 9. }),
                )
                .replaced_by_menu(picker.context_open)
                .track_focus(&picker.focus)
                .when(picker.open, |popover| {
                    popover.child(
                        self.model_picker(cx)
                            .w(amplefile_desktop::ui::PopoverSurface::MODEL_WIDTH
                                - tokens::SPACE_6 * 2.),
                    )
                }),
            )
            .when(
                !self.agent && self.chat.tab == PanelTab::Chat && picker.selected.is_some(),
                |row| row.justify_between().child(self.context_control(cx)),
            )
    }
}
