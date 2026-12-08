use super::{
    history::{Edit, groups},
    *,
};
use crate::{
    appearance::rgb,
    controls::Button,
    views::{ACTIVE, BLUE, CONTROL, caption, column, icon, row},
};
use amplefile_core::ChatSummary;
use chrono::{DateTime, Datelike, Local, NaiveDate};
use gpui::{Animation, AnimationExt, AnyElement, Div, FontWeight, SharedString, Stateful, div};
use gpui_component::{Disableable, input::Input};

fn chat_date_label(updated: &str, today: NaiveDate) -> String {
    let Ok(updated) = DateTime::parse_from_rfc3339(updated) else {
        return String::new();
    };
    let updated = updated.with_timezone(&Local);
    let days = today.signed_duration_since(updated.date_naive()).num_days();
    let pattern = if (0..=1).contains(&days) {
        "%-I:%M %p"
    } else if updated.year() == today.year() {
        "%b %-d"
    } else {
        "%b %-d, %Y"
    };
    updated.format(pattern).to_string()
}

impl FileManager {
    fn agent_chat_row(&self, chat: &ChatSummary, today: NaiveDate, cx: &Context<Self>) -> Div {
        let id = chat.id.clone();
        let status = self.agent_chat_status(&id);
        let label = chat.title.clone();
        let lifecycle = match chat.lifecycle(chrono::Utc::now()) {
            amplefile_core::ChatLifecycle::Archived => Some("Archived"),
            amplefile_core::ChatLifecycle::Snoozed => Some("Snoozed"),
            amplefile_core::ChatLifecycle::Active => None,
        };
        let date = chat_date_label(&chat.updated_at, today);
        let detail = status.or(lifecycle).map_or(date.clone(), |status| {
            if date.is_empty() {
                status.into()
            } else {
                format!("{date} · {status}")
            }
        });
        let selected = self.chat.id == id && self.chat.child.is_none();
        let branch = self.branch_toggle(SCOPE, &id, &label, std::time::Instant::now(), cx);
        let trigger = id.clone();
        let mut line = column().w_full().p(px(3.)).child(
            row()
                .min_h(px(39.))
                .gap(px(5.))
                .children(branch)
                .child(
                    Button::new(SharedString::from(format!("agent-chat-{id}")))
                        .ghost()
                        .flex_1()
                        .min_w_0()
                        .when(selected, |b| b.bg(rgb(ACTIVE)))
                        .tooltip(label.clone())
                        .child(
                            row()
                                .w_full()
                                .gap(px(7.))
                                .child(
                                    column()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().truncate().child(label.clone()))
                                        .child(caption(detail)),
                                )
                                .child(attention_dot(status)),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.select_agent_chat(trigger.clone(), w, cx)
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("agent-actions-{id}")))
                        .ghost()
                        .compact()
                        .label("⋯")
                        .tooltip(format!("Actions for {label}"))
                        .disabled(
                            status == Some("Working")
                                || self.agent_history.as_ref().is_some_and(|h| h.busy),
                        )
                        .on_click(cx.listener({
                            let id = id.clone();
                            move |this, _, _, cx| this.toggle_agent_chat_actions(id.clone(), cx)
                        })),
                ),
        );
        if let Some(history) = &self.agent_history {
            match &history.editing {
                Some(Edit::Menu(open)) if open == &id => {
                    let rename = id.clone();
                    let delete = id.clone();
                    line = line.child(
                        row()
                            .gap(px(5.))
                            .px(px(6.))
                            .child(
                                Button::new("agent-rename")
                                    .compact()
                                    .label("Rename")
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.begin_agent_rename(rename.clone(), w, cx)
                                    })),
                            )
                            .child(
                                Button::new("agent-delete")
                                    .compact()
                                    .label("Delete Chat")
                                    .disabled(history.busy || status == Some("Question"))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.delete_agent_chat(delete.clone(), w, cx);
                                    })),
                            ),
                    );
                }
                Some(Edit::Rename(open)) if open == &id => {
                    let rename = id.clone();
                    line = line.child(
                        row()
                            .gap(px(5.))
                            .px(px(6.))
                            .child(div().flex_1().child(Input::new(&history.rename)))
                            .child(
                                Button::new("agent-save-title")
                                    .compact()
                                    .label("Save")
                                    .disabled(history.busy)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.submit_agent_rename(rename.clone(), w, cx)
                                    })),
                            )
                            .child(
                                Button::new("agent-cancel-title")
                                    .compact()
                                    .label("Cancel")
                                    .disabled(history.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(history) = &mut this.agent_history {
                                            history.editing = None;
                                            cx.notify();
                                        }
                                    })),
                            ),
                    );
                }
                _ => {}
            }
        }
        if self
            .extras
            .branches
            .expanded
            .contains(&(SCOPE.into(), id.clone()))
        {
            for (depth, child) in self.extras.branches.visible(SCOPE, &id) {
                let child_id = child.chat.clone();
                line = line.child(
                    row()
                        .ml(px(18. * depth as f32))
                        .gap(px(5.))
                        .children(self.branch_toggle(
                            SCOPE,
                            &child.chat,
                            &child.title,
                            std::time::Instant::now(),
                            cx,
                        ))
                        .child(
                            Button::new(SharedString::from(format!("agent-child-{}", child.chat)))
                                .ghost()
                                .compact()
                                .label(format!("{} · {}", child.title, self.child_meta(child)))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.select_agent_chat(child_id.clone(), w, cx)
                                })),
                        ),
                );
            }
        }
        line
    }

    pub(crate) fn agent_history_contents(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let history = self.agent_history.as_ref().filter(|history| history.open)?;
        let query = history.query.read(cx).value();
        let today = Local::now().date_naive();
        let groups = groups(&self.chat.chats, &query, today);
        let show_draft =
            "new chat".contains(&query.trim().to_lowercase()) && self.agent_has_unsaved_draft();
        let mut body = column()
            .id("agent-history")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(12.))
            .gap(px(8.))
            .child(Input::new(&history.query).prefix(icon("search", 14., BLUE)));
        if let Some(error) = &history.error {
            body = body.child(
                row().gap(px(7.)).child(caption(error.clone())).child(
                    Button::new("retry-agent-chats")
                        .ghost()
                        .compact()
                        .label("Try Again")
                        .on_click(cx.listener(|this, _, _, cx| this.read_agent_chat_list(cx))),
                ),
            );
        } else if groups.is_empty() && !show_draft {
            body = body.child(caption(if query.trim().is_empty() {
                "Send a message to start your first Chat."
            } else {
                "No matching Chats. Try another name."
            }));
        }
        if show_draft {
            body = body.child(
                Button::new("agent-resume-draft")
                    .ghost()
                    .label("New Chat · Draft")
                    .on_click(cx.listener(|this, _, w, cx| this.new_agent_chat(w, cx))),
            );
        }
        for group in groups {
            body = body
                .child(
                    div()
                        .px(px(3.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(group.title),
                )
                .child(
                    column().rounded(px(8.)).bg(rgb(CONTROL)).children(
                        group
                            .chats
                            .into_iter()
                            .map(|chat| self.agent_chat_row(chat, today, cx)),
                    ),
                );
        }
        Some(body)
    }

    pub(crate) fn agent_background_work(&self, cx: &Context<Self>) -> Option<Button> {
        let history = self.agent_history.as_ref()?;
        let mut active: Vec<_> = history
            .activity
            .values()
            .filter(|activity| {
                activity.chat != self.chat.id && (activity.working || activity.question)
            })
            .filter_map(|activity| self.chat.chats.iter().find(|chat| chat.id == activity.chat))
            .collect();
        active.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let mut chats = active.into_iter();
        let first = chats.next()?;
        let mut question = self.agent_chat_status(&first.id) == Some("Question");
        let count = 1 + chats
            .map(|chat| {
                question |= self.agent_chat_status(&chat.id) == Some("Question");
            })
            .count();
        let name = if count == 1 {
            first.title.clone()
        } else {
            format!("{count} chats")
        };
        let status = if question { "Question" } else { "Working" };
        let id = first.id.clone();
        Some(
            Button::new("agent-background-work")
                .ghost()
                .child(
                    row()
                        .gap(px(7.))
                        .child(attention_dot(Some(status)))
                        .child(format!("{name} · {status}")),
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    if count == 1 {
                        this.select_agent_chat(id.clone(), w, cx);
                    } else {
                        this.toggle_agent_chats(w, cx);
                    }
                })),
        )
    }
}

fn attention_dot(status: Option<&str>) -> AnyElement {
    let color = match status {
        Some("Question") => 0x69ce90,
        Some("New Reply") => 0x82b8ff,
        _ => BLUE,
    };
    let dot = div()
        .size(px(6.))
        .rounded_full()
        .flex_shrink_0()
        .when(status.is_some(), |dot| dot.bg(rgb(color)));
    if status == Some("Working") && !crate::appearance::reduce_motion() {
        dot.with_animation(
            "agent-working-dot",
            Animation::new(std::time::Duration::from_millis(1600)).repeat(),
            |dot, progress| dot.opacity(1. - (2. * progress - 1.).abs() * 0.5),
        )
        .into_any_element()
    } else {
        dot.into_any_element()
    }
}
