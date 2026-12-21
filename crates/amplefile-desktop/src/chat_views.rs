//! Shared Chat header and status presentation.
mod composer;
mod transcript;
use super::*;
use crate::appearance::theme::Color;
use crate::semantics::{self, Description};
use crate::{
    appearance::rgb,
    chat::{NoticeRetry, PanelTab},
    controls::{Button, ControlFeedback},
    views::{MUTED, caption, column, glyph, icon, row},
};
use accesskit::{Action, ActionData, ActionRequest, Live, Role};
use amplefile_desktop::ui::{
    ChatHeader, ComposerMenu, ComposerMeta, Field, FieldKind, IconButton, IconButtonSize,
    Transcript,
    tokens::{self, *},
};
use gpui::{Animation, AnimationExt, Div, FontWeight, SharedString, Stateful, div};
use gpui_component::{Sizable, input::Input};
use std::rc::Rc;

#[path = "chat_announcement.rs"]
pub(super) mod announcement;

pub(crate) fn harness_icon_asset(harness: amplefile_engine::Harness) -> &'static str {
    use amplefile_engine::Harness::*;
    match harness {
        ClaudeCode => "harness-claude",
        Codex => "harness-codex",
        Antigravity => "harness-antigravity",
        Copilot => "harness-copilot",
        Pi => "harness-pi",
    }
}

impl FileManager {
    pub(crate) fn active_chat_harness(&self) -> Option<amplefile_engine::Harness> {
        self.chat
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
            })
    }

    pub(crate) fn chat_harness_mark(&self) -> Option<impl IntoElement + use<>> {
        let harness = self.active_chat_harness()?;
        let asset = harness_icon_asset(harness);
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
        let error = self
            .chat
            .error
            .as_ref()
            .or(self.chat.refs.drop_error.as_ref())?;
        let retry = self
            .chat
            .retry_error
            .as_ref()
            .filter(|(message, retry)| {
                self.chat.error.is_some()
                    && message == error
                    && !self.chat.busy
                    && (matches!(retry, NoticeRetry::Read) || self.chat.has_message)
            })
            .map(|(_, retry)| *retry);
        let notice = row()
            .justify_between()
            .items_start()
            .gap(SPACE_8)
            .mx(SPACE_12)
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
                        if v.chat.error.take().is_some() {
                            v.chat.retry_error = None;
                        } else {
                            v.chat.refs.drop_error = None;
                        }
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
        let ui = crate::appearance::chat_ui();
        let header = ChatHeader::Worker
            .layout(ui)
            .id("worker-chat-header")
            .child(
                Description::new("back-from-chat", Role::Button, back_label).press(
                    IconButton::new(ui, "back-from-chat", back_label, "back").build(),
                    cx.listener(|v, _, w, cx| v.show_folder_panel(v.chat.return_to_history, w, cx)),
                ),
            )
            .child(crate::menus::Dropdown::chat_title(
                "worker-chat-title",
                title,
                move |mut menu, w, cx| {
                    let new_view = view.clone();
                    menu = menu.entry(crate::menus::PopupMenuItem::new("New Chat").on_click(
                        move |_, w, cx| {
                            let _ = new_view.update(cx, |v, cx| v.new_worker_message(w, cx));
                        },
                    ));
                    crate::child_chats::chat_menu(menu, view.clone(), w, cx)
                },
            ))
            .child(div().ml_auto().flex_shrink_0().child(
                Description::new("worker-new-chat", Role::Button, "New Chat").press(
                    IconButton::new(ui, "worker-new-chat", "New Chat", "agent-new-chat").build(),
                    cx.listener(|v, _, w, cx| v.new_worker_message(w, cx)),
                ),
            ));
        header.into_any_element()
    }
}
