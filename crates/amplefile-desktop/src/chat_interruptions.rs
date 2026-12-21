use super::*;
use crate::{controls::Button, semantics::Description, views::caption};
use amplefile_desktop::ui::tokens::*;
use amplefile_engine::{TurnRecord, TurnStatus};
use gpui::{Div, div};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Continue,
    Retry,
    Providers,
    Models,
}

#[derive(Debug, PartialEq, Eq)]
struct Recovery {
    heading: &'static str,
    detail: Option<&'static str>,
    action: Option<Action>,
}

impl Recovery {
    fn new(heading: &'static str, detail: Option<&'static str>, action: Action) -> Self {
        Self {
            heading,
            detail,
            action: Some(action),
        }
    }

    fn from_reason(reason: &str, message: &str, partial: bool) -> Self {
        use Action::*;
        let message = message.to_lowercase();
        let contains = |pieces: &[&str]| pieces.iter().any(|s| message.contains(s));
        if reason == "cancelled" {
            return Self {
                heading: "Response Stopped",
                detail: None,
                action: None,
            };
        }
        if reason == "app_interrupted" {
            return Self::new(
                "AmpleFile Closed During This Reply",
                Some("Check any file changes before continuing."),
                Continue,
            );
        }
        if reason == "setup_error" && message.starts_with("the amplefile engine ") {
            return Self::new(
                "The Engine Couldn’t Start",
                Some("If it happens again, quit and reopen AmpleFile."),
                Retry,
            );
        }
        if contains(&[
            "sign in",
            "sign-in",
            "signed in",
            "authentication",
            "authenticate",
            "http 401",
            "oauth session expired",
        ]) {
            return Self::new("Sign In Needed", None, Providers);
        }
        if contains(&[
            "http 403",
            "http 404",
            "does not exist",
            "account cannot use",
            "model not found",
            "model was not found",
        ]) {
            return Self::new(
                "Model Unavailable",
                Some("Choose a model your account can use."),
                Models,
            );
        }
        if reason == "setup_error" {
            return Self::new("AI Setup Needed", None, Providers);
        }
        if contains(&["reached its response length limit"]) {
            return Self::new("Reply Length Limit Reached", None, Continue);
        }
        if contains(&[
            "too long for this model",
            "context_length_exceeded",
            "history exceeds 8 mib",
        ]) {
            return Self::new(
                "Chat Too Long for This Model",
                Some("Choose a model with more room or start a new Chat."),
                Models,
            );
        }
        if contains(&["credit or billing limit", "insufficient_quota"]) {
            return Self::new(
                "Provider Credit Limit Reached",
                Some("Check your balance with the model provider."),
                Retry,
            );
        }
        if contains(&["limiting requests", "http 429", "rate limit"]) {
            return Self::new(
                "Provider Usage Limit Reached",
                Some("Wait a moment before trying again."),
                Retry,
            );
        }
        if contains(&["failed or could not be reached"]) {
            return Self::new("Provider Unavailable", None, Retry);
        }
        if contains(&["took too long to respond", "timed out"]) {
            return Self::new("Reply Timed Out", None, Retry);
        }
        if contains(&["rejected an image"]) {
            return Self::new(
                "Model Couldn’t Read the Image",
                Some("Choose a model that accepts images."),
                Models,
            );
        }
        if contains(&["rejected the request as invalid"]) {
            return Self::new(
                "Model Rejected the Message",
                Some("Shorten your message or choose another model."),
                Models,
            );
        }
        Self::new(
            if reason == "provider_error" {
                "Response Interrupted"
            } else {
                "Response Failed"
            },
            partial.then_some("Only part of the reply came through."),
            if partial { Continue } else { Retry },
        )
    }

    fn for_turn(turn: &TurnRecord) -> Self {
        let reason = match turn.status {
            TurnStatus::Stopped => "cancelled",
            TurnStatus::Interrupted => "app_interrupted",
            _ => "unknown_error",
        };
        Self::from_reason(
            reason,
            turn.error.as_deref().unwrap_or_default(),
            !turn.reply.trim().is_empty(),
        )
    }
}

impl FileManager {
    pub(super) fn interrupted_turn(
        &self,
        turn: &TurnRecord,
        latest: bool,
        cx: &Context<Self>,
    ) -> Div {
        self.recovery_card(
            Recovery::for_turn(turn),
            &turn.request.id.to_string(),
            latest,
            cx,
        )
    }

    pub(super) fn saved_interruption(
        &self,
        message: &amplefile_core::ChatMessage,
        latest: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let interruption = message.details.get("interruption")?.as_object()?;
        let reason = interruption
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let message_text = interruption
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let partial = interruption
            .get("partialResponse")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Some(self.recovery_card(
            Recovery::from_reason(reason, message_text, partial),
            &message.id,
            latest,
            cx,
        ))
    }

    fn recovery_card(
        &self,
        recovery: Recovery,
        message_id: &str,
        latest: bool,
        cx: &Context<Self>,
    ) -> Div {
        if recovery.action.is_none() {
            return caption(recovery.heading);
        }
        let heading = Description::new(
            gpui::SharedString::from(format!("recovery-heading-{message_id}")),
            accesskit::Role::Heading,
            recovery.heading,
        );
        let available = latest
            && !self.chat.busy
            && self.request_stop_task().is_none()
            && !self.chat_archived()
            && !self
                .chat
                .questions
                .work
                .as_ref()
                .is_some_and(|w| w.can_continue);
        let ui = crate::appearance::ui();
        div()
            .flex()
            .flex_col()
            .items_start()
            .mt(SPACE_10)
            .gap(SPACE_7)
            .p(SPACE_12)
            .rounded(RADIUS_SOFT)
            .bg(ui.palette.card)
            .border(BORDER)
            .border_color(ui.palette.card_border)
            .child(
                heading.wrap(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(recovery.heading),
                ),
            )
            .when_some(recovery.detail, |card, detail| {
                card.child(
                    Description::new(
                        gpui::SharedString::from(format!("recovery-detail-{message_id}")),
                        accesskit::Role::Label,
                        detail,
                    )
                    .wrap(caption(detail)),
                )
            })
            .when_some(recovery.action.filter(|_| available), |card, action| {
                let label = match action {
                    Action::Continue => "Continue",
                    Action::Retry => "Try Again",
                    Action::Providers => "Open AI Providers",
                    Action::Models => "Open AI Models",
                };
                card.child(
                    Button::new(gpui::SharedString::from(format!("recover-{message_id}")))
                        .design(amplefile_desktop::ui::ButtonSize::Compact)
                        .label(label)
                        .accessible()
                        .on_click(cx.listener(move |v, _, w, cx| match action {
                            Action::Continue | Action::Retry => v.send_recovery(w, cx),
                            Action::Providers | Action::Models => {
                                let page = if action == Action::Providers {
                                    crate::settings::Page::Providers
                                } else {
                                    crate::settings::Page::Models
                                };
                                crate::settings::open(
                                    v.state.clone(),
                                    v.nav.folder.clone(),
                                    page,
                                    cx,
                                );
                            }
                        })),
                )
            })
    }
}

pub(super) fn saved_reply_text(message: &amplefile_core::ChatMessage) -> &str {
    let Some(interruption) = message.details.get("interruption") else {
        return &message.content;
    };
    if interruption["partialResponse"] == true {
        return &message.content;
    }
    let trimmed = message.content.trim();
    if interruption["message"]
        .as_str()
        .is_some_and(|s| s.trim() == trimmed)
        || (interruption["reason"] == "cancelled"
            && trimmed == "The agent was stopped before it completed a response.")
    {
        ""
    } else {
        &message.content
    }
}
