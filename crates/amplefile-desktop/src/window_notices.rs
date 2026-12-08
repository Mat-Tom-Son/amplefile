//! File window messages share one card and the accessibility node that announces it.
use super::*;
use crate::appearance::{rgb, theme::Color};
use crate::controls::{icon_button, text_button};
use crate::semantics::Description;
use crate::views::{caption, column, icon, row};
use accesskit::{Live, Role};
use gpui::{Div, Task, div};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Error,
    Operation,
}

#[derive(Clone, PartialEq, Eq)]
struct Message {
    text: String,
    error: bool,
    source: Source,
}

#[derive(Default)]
pub(super) struct NoticeTimers {
    error: Option<(Message, Task<()>)>,
    operation: Option<(Message, Task<()>)>,
}

impl FileManager {
    pub(super) fn has_inline_folder_error(&self) -> bool {
        self.is_trash() && self.trash.list.is_none()
            || self.special.is_none() && self.folder_unavailable && !self.search.open
    }

    fn message(&self, source: Source) -> Option<Message> {
        let (text, error) = match source {
            Source::Error => (
                self.error
                    .as_ref()
                    .filter(|_| !self.has_inline_folder_error())?,
                true,
            ),
            Source::Operation => match self.operation_notice.as_ref()? {
                OperationNotice::Notice(text) => (text, false),
                OperationNotice::Error(text) => (text, true),
            },
        };
        Some(Message {
            text: text.clone(),
            error,
            source,
        })
    }

    fn dismiss_message(&mut self, message: &Message, cx: &mut Context<Self>) {
        if self.message(message.source).as_ref() != Some(message) {
            return;
        }
        match message.source {
            Source::Error => self.error = None,
            Source::Operation => {
                self.operation_notice = None;
                if self.is_trash() {
                    self.trash.restored = None;
                }
            }
        }
        cx.notify();
    }

    fn notice_timer(&mut self, source: Source, message: Option<&Message>, cx: &mut Context<Self>) {
        let timer = match source {
            Source::Error => &mut self.notice_timers.error,
            Source::Operation => &mut self.notice_timers.operation,
        };
        if timer.as_ref().map(|(message, _)| message) == message {
            return;
        }
        *timer = message.map(|message| {
            let expected = message.clone();
            let timeout = Duration::from_millis(if message.error { 9000 } else { 4500 });
            let task = cx.spawn(async move |view, cx| {
                cx.background_executor().timer(timeout).await;
                let _ = view.update(cx, |view, cx| view.dismiss_message(&expected, cx));
            });
            (message.clone(), task)
        });
    }

    pub(super) fn notice_cards(&mut self, cx: &mut Context<Self>) -> Div {
        let error = self.message(Source::Error);
        let operation = self.message(Source::Operation);
        self.notice_timer(Source::Error, error.as_ref(), cx);
        self.notice_timer(Source::Operation, operation.as_ref(), cx);
        column()
            .absolute()
            .right(px(20.))
            .bottom(px(if self.chat.history_toast.is_some() {
                76.
            } else {
                20.
            }))
            .max_w(px(380.))
            .items_end()
            .gap(px(10.))
            .children([operation, error].into_iter().flatten().map(|message| {
                let id = match message.source {
                    Source::Error => "window-error",
                    Source::Operation => "operation-notice",
                };
                let (role, live, color, glyph) = if message.error {
                    (Role::Alert, Live::Assertive, Color::DangerText, "circle-x")
                } else {
                    (Role::Status, Live::Polite, Color::AccentText, "info")
                };
                let close = icon_button((id, 0_u32), "Dismiss", "close", false, true)
                    .size(px(26.))
                    .flex_shrink_0();
                let show_restored = message.source == Source::Operation
                    && self.is_trash()
                    && self.trash.restored.is_some();
                Description::new(id, role, message.text.clone())
                    .properties(|node| node.set_live(live))
                    .wrap(
                        row()
                            .relative()
                            .min_h(px(42.))
                            .min_w_0()
                            .gap(px(10.))
                            .pl(px(11.))
                            .pr(px(8.))
                            .py(px(6.))
                            .border_1()
                            .border_color(rgb(Color::Border))
                            .bg(rgb(Color::Card))
                            .rounded(px(8.))
                            .shadow_lg()
                            .overflow_hidden()
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top_0()
                                    .bottom_0()
                                    .w(px(4.))
                                    .bg(rgb(color)),
                            )
                            .child(div().flex_shrink_0().child(icon(glyph, 16., color)))
                            .child(
                                caption(message.text.clone())
                                    .min_w_0()
                                    .text_color(rgb(Color::Text)),
                            )
                            .when(show_restored, |card| {
                                card.child(
                                    Description::new("show-put-back", Role::Button, "Show").press(
                                        text_button("show-put-back", "Show"),
                                        cx.listener(|view, _, w, cx| view.show_put_back(w, cx)),
                                    ),
                                )
                            })
                            .child(
                                Description::new((id, 1_u32), Role::Button, "Dismiss Notification")
                                    .press(
                                        close,
                                        cx.listener(move |view, _, _, cx| {
                                            view.dismiss_message(&message, cx);
                                        }),
                                    ),
                            ),
                    )
            }))
    }
}
