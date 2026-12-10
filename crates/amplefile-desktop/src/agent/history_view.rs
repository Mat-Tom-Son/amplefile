use super::{history::Edit, history_model::HistoryRow, *};
use crate::{
    appearance::{rgb, theme::Color},
    controls::Button,
    semantics::{self, Description},
    views::{BLUE, CONTROL, caption, column, icon, row},
};
use accesskit::Role;
use amplefile_desktop::ui::tokens::*;
use amplefile_desktop::ui::{icons, tokens};
use gpui::{Animation, AnimationExt, AnyElement, Div, FontWeight, SharedString, div};
use gpui_component::{Disableable, input::Input};

impl FileManager {
    fn agent_chat_row(
        &self,
        entry: &HistoryRow,
        now: std::time::Instant,
        fades: &mut crate::motion::chat::RowFades,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let id = entry.chat.id.clone();
        let status = entry.status;
        let label = entry.chat.title.clone();
        let detail = entry.detail.clone();
        let selected = self.chat.id == id && self.chat.child.is_none();
        let hovered = self
            .chat
            .agent_history
            .as_ref()
            .and_then(|history| history.hovered_chat.as_ref())
            == Some(&id);
        let branch = self.branch_toggle(SCOPE, &id, &label, now, cx);
        let trigger = id.clone();
        let mut line = column().w_full().p(SPACE_3).child(
            row().id(SharedString::from(format!("agent-history-row-{id}")))
                .rounded(RADIUS_SMALL)
                .when(selected || hovered, |row| row.bg(rgb(Color::RowHover)))
                .map(|mut row| {
                    row.interactivity().set_style_transition(crate::controls::transition(110, None));
                    row
                })
                .min_h(AGENT_HISTORY_ROW_HEIGHT)
                .gap(SPACE_5)
                .children(branch)
                .child(
                    Button::new(SharedString::from(format!("agent-chat-{id}")))
                        .command_variant(gpui_component::button::ButtonVariant::Custom(
                            gpui_component::button::ButtonCustomVariant::new(cx),
                        ))
                        .on_hover(cx.listener({
                            let id = id.clone();
                            move |this, hovered, _, cx| {
                                let Some(history) = &mut this.chat.agent_history else { return };
                                if *hovered {
                                    if history.hovered_chat.as_ref() == Some(&id) {
                                        return;
                                    }
                                    history.hovered_chat = Some(id.clone());
                                } else if history.hovered_chat.as_ref() == Some(&id) {
                                    history.hovered_chat = None;
                                } else {
                                    return;
                                }
                                cx.notify();
                            }
                        }))
                        .flex_1()
                        .min_w_0()
                        .tooltip(label.clone())
                        .accessible_as(Role::Button, status.map_or_else(|| label.clone(), |status| format!("{label} · {status}")))
                        .accessible_properties({
                            let detail = detail.clone();
                            move |node| { node.set_selected(selected); node.set_description(detail); }
                        })
                        .child(
                            row()
                                .w_full()
                                .gap(SPACE_7)
                                .child(
                                    column()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().text_color(rgb(Color::Text)).truncate().child(label.clone()))
                                        .child(caption(detail)),
                                )
                                .child(attention_dot((gpui::ElementId::from("agent-working-dot"), id.clone()).into(), status)),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.select_agent_chat(trigger.clone(), w, cx)
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("agent-actions-{id}")))
                        .ghost()
                        .compact()
                        .child(icons::glyph("more", tokens::SMALL_ICON))
                        .tooltip(format!("Actions for {label}"))
                        .accessible_as(Role::Button, format!("Actions for {label}"))
                        .accessible_properties({
                            let open = matches!(self.chat.agent_history.as_ref().and_then(|h| h.editing.as_ref()), Some(Edit::Menu(open)) if open == &id);
                            move |node| node.set_expanded(open)
                        })
                        .disabled(
                            status == Some("Working")
                                || self.chat.agent_history.as_ref().is_some_and(|h| h.busy),
                        )
                        .on_click(cx.listener({
                            let id = id.clone();
                            move |this, _, _, cx| this.toggle_agent_chat_actions(id.clone(), cx)
                        })),
                ),
        );
        if let Some(history) = &self.chat.agent_history {
            match &history.editing {
                Some(Edit::Menu(open)) if open == &id => {
                    let rename = id.clone();
                    let delete = id.clone();
                    line = line.child(
                        row()
                            .gap(SPACE_5)
                            .px(SPACE_6)
                            .child(
                                Button::new("agent-rename")
                                    .compact()
                                    .label("Rename")
                                    .accessible()
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.begin_agent_rename(rename.clone(), w, cx)
                                    })),
                            )
                            .child(
                                Button::new("agent-delete")
                                    .compact()
                                    .label("Delete Chat")
                                    .accessible()
                                    .disabled(
                                        history.busy
                                            || matches!(
                                                status,
                                                Some("Question" | "Needs Your Answer")
                                            ),
                                    )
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
                            .gap(SPACE_5)
                            .px(SPACE_6)
                            .child(div().flex_1().child(semantics::input(
                                "agent-chat-title-entry",
                                "Chat Title",
                                &history.rename,
                                cx,
                                Input::new(&history.rename),
                            )))
                            .child(
                                Button::new("agent-save-title")
                                    .compact()
                                    .label("Save")
                                    .accessible()
                                    .disabled(
                                        history.busy
                                            || history.rename.read(cx).value().trim().is_empty(),
                                    )
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.submit_agent_rename(rename.clone(), w, cx)
                                    })),
                            )
                            .child(
                                Button::new("agent-cancel-title")
                                    .compact()
                                    .label("Cancel")
                                    .accessible()
                                    .disabled(history.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(history) = &mut this.chat.agent_history {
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
        let mut rows = Vec::new();
        if self
            .chat
            .branches
            .expanded
            .contains(&(SCOPE.into(), id.clone()))
        {
            for (depth, child) in self.chat.branches.visible(SCOPE, &id) {
                let child_id = child.chat.clone();
                let row = row()
                    .ml(ICON_GUTTER * depth as f32)
                    .gap(SPACE_5)
                    .children(self.branch_toggle(SCOPE, &child.chat, &child.title, now, cx))
                    .child(
                        Button::new(SharedString::from(format!("agent-child-{}", child.chat)))
                            .ghost()
                            .compact()
                            .label(format!("{} · {}", child.title, self.child_meta(child)))
                            .accessible()
                            .accessible_properties({
                                let current = self
                                    .chat
                                    .child
                                    .as_ref()
                                    .is_some_and(|open| open.chat == child.chat);
                                move |node| node.set_selected(current)
                            })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.select_agent_chat(child_id.clone(), w, cx)
                            })),
                    );
                rows.push((child.chat.clone(), row));
            }
        }
        line.children(fades.rows(&id, rows, window))
    }

    pub(crate) fn agent_history_contents(
        &self,
        now: std::time::Instant,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let history = self.chat.agent_history.as_ref()?;
        if !history.open {
            *history.child_fades.borrow_mut() = Default::default();
            return None;
        }
        let mut fades = history.child_fades.borrow_mut();
        let parents = history
            .projection
            .groups
            .iter()
            .flat_map(|group| group.rows.iter().map(|entry| entry.chat.id.as_str()))
            .collect();
        fades.retain(&parents);
        let groups = &history.projection.groups;
        let show_draft = history.projection.show_draft;
        let mut body = column()
            .id("agent-history")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(SPACE_12)
            .gap(SPACE_8)
            .child(semantics::input(
                "search-agent-chats",
                "Search Chats",
                &history.query,
                cx,
                Input::new(&history.query).prefix(icon("search", 14., BLUE)),
            ));
        if let Some(error) = &history.error {
            body = body.child(
                row()
                    .gap(SPACE_7)
                    .child(
                        Description::new("agent-history-error", Role::Alert, error.clone())
                            .wrap(caption(error.clone())),
                    )
                    .child(
                        Button::new("retry-agent-chats")
                            .ghost()
                            .compact()
                            .label("Try Again")
                            .accessible()
                            .on_click(cx.listener(|this, _, _, cx| this.read_agent_chat_list(cx))),
                    ),
            );
        } else if groups.is_empty() && !show_draft {
            body = body.child(caption(if history.last_query.trim().is_empty() {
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
                    .accessible()
                    .on_click(cx.listener(|this, _, w, cx| this.new_agent_chat(w, cx))),
            );
        }
        for group in groups {
            body = body
                .child(
                    div()
                        .px(SPACE_3)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(group.title),
                )
                .child(
                    column().rounded(RADIUS_SOFT).bg(rgb(CONTROL)).children(
                        group
                            .rows
                            .iter()
                            .map(|row| self.agent_chat_row(row, now, &mut fades, window, cx)),
                    ),
                );
        }
        Some(column().flex_1().min_h_0().child(body))
    }

    pub(crate) fn agent_background_work(&self, cx: &Context<Self>) -> Option<Button> {
        let background = self
            .chat
            .agent_history
            .as_ref()?
            .projection
            .background
            .as_ref()?;
        let count = background.count;
        let id = background.id.clone();
        Some(
            Button::new("agent-background-work")
                .accessible_as(Role::Button, background.label.clone())
                .ghost()
                .disabled(self.agent_send_pending())
                .child(
                    row()
                        .gap(SPACE_7)
                        .child(attention_dot(
                            "agent-background-working-dot".into(),
                            Some("Working"),
                        ))
                        .child(background.label.clone())
                        .child(icon("forward", 14., crate::views::MUTED)),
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

fn attention_dot(id: gpui::ElementId, status: Option<&str>) -> AnyElement {
    let color = match status {
        Some("Question" | "Needs Your Answer") => Color::SuccessText,
        _ => BLUE,
    };
    let dot = div()
        .size(SPACE_7)
        .rounded(RADIUS_CAPSULE)
        .flex_shrink_0()
        .when(
            matches!(status, Some("Working" | "Question" | "Needs Your Answer")),
            |dot| dot.bg(rgb(color)),
        );
    if status == Some("Working") && !crate::appearance::reduce_motion() {
        dot.with_animation(
            id,
            Animation::new(std::time::Duration::from_millis(1200)).repeat(),
            |dot, progress| {
                let (scale, opacity) = crate::motion::agent_activity_pulse(progress);
                dot.paint_transform(gpui::PaintTransform::new(
                    scale,
                    gpui::Point::default(),
                    gpui::point(0.5, 0.5),
                ))
                .opacity(opacity)
            },
        )
        .into_any_element()
    } else {
        dot.into_any_element()
    }
}
