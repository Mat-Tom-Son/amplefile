use super::{history::Edit, history_model::HistoryRow, *};
use crate::{
    appearance::{rgb, theme::Color},
    controls::Button,
    semantics::{self, Description},
    views::{BLUE, caption, column, icon, row},
};
use accesskit::Role;
use amplefile_desktop::ui::tokens::*;
use amplefile_desktop::ui::{icons, tokens};
use gpui::Focusable;
use gpui::{Animation, AnimationExt, AnyElement, Div, FontWeight, SharedString, div};
use gpui_component::{Disableable, input::Input};

impl FileManager {
    fn agent_chat_row(
        &self,
        history: &history::History,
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
        let ui = crate::appearance::ui();
        let branch = self.branch_toggle(SCOPE, &id, &label, now, cx);
        let trigger = id.clone();
        let actions_open = matches!(&history.editing, Some(Edit::Menu(open)) if open == &id);
        let editing = matches!(&history.editing, Some(Edit::Rename(open)) if open == &id);
        let name = status.map_or_else(|| label.clone(), |status| format!("{label} · {status}"));
        let row_id = SharedString::from(format!("agent-chat-{id}"));
        let focus = entry.focus.clone();
        let contents = row()
            .id(row_id.clone())
            .flex_1()
            .min_w_0()
            .min_h(ui.metrics.chat_row())
            .gap(SPACE_7)
            .px(SPACE_10)
            .rounded(RADIUS_SMALL)
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(
                        ui.hinted_label("title", entry.chat.title.clone(), Text::Body)
                            .w_full(),
                    )
                    .child(
                        ui.ellipsis(detail.clone(), Text::Caption)
                            .text_color(ui.palette.muted)
                            .w_full(),
                    ),
            )
            .when(
                matches!(status, Some("Working" | "Question" | "Needs Your Answer")),
                |r| {
                    r.child(attention_dot(
                        (gpui::ElementId::from("agent-working-dot"), id.clone()).into(),
                        status,
                    ))
                },
            );
        let scroll = semantics::FocusScroll::Pane(history.scroll.clone());
        let open = Description::new(row_id, Role::Button, name)
            .reveal_in(&scroll)
            .focused_with(focus)
            .properties(move |node| {
                node.set_selected(selected);
                node.set_description(detail);
            })
            .press(
                contents,
                cx.listener(move |this, _, w, cx| this.select_agent_chat(trigger.clone(), w, cx)),
            )
            .inset_focus();
        let mut line = column().w_full().min_w_0().flex_shrink_0().child(
            row()
                .id(SharedString::from(format!("agent-history-row-{id}")))
                .w_full()
                .min_w_0()
                .pr(SPACE_4)
                .when(selected, |r| r.bg(ui.palette.hover))
                .hover(move |style| style.bg(ui.palette.hover))
                .map(|mut row| {
                    row.interactivity()
                        .set_style_transition(crate::controls::transition(110, None));
                    row
                })
                .children(branch)
                .child(open)
                .child(
                    Button::new(SharedString::from(format!("agent-actions-{id}")))
                        .ghost()
                        .compact()
                        .child(icons::glyph("more", tokens::SMALL_ICON))
                        .when(!actions_open && !editing, |button| {
                            button.tooltip(format!("Actions for {label}"))
                        })
                        .accessible_as(Role::Button, format!("Actions for {label}"))
                        .accessible_properties(move |node| node.set_expanded(actions_open))
                        .disabled(status == Some("Working") || history.busy)
                        .on_click(cx.listener({
                            let id = id.clone();
                            move |this, _, _, cx| this.toggle_agent_chat_actions(id.clone(), cx)
                        })),
                ),
        );
        match &history.editing {
            Some(Edit::Menu(open)) if open == &id => {
                let rename = id.clone();
                let delete = id.clone();
                line = line.child(
                    row()
                        .gap(SPACE_5)
                        .px(SPACE_6)
                        .pb(SPACE_6)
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
                                        || matches!(status, Some("Question" | "Needs Your Answer")),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.delete_agent_chat(delete.clone(), w, cx);
                                })),
                        ),
                );
            }
            Some(Edit::Rename(open)) if open == &id => {
                let rename = id.clone();
                // Select only on the first frame of a new edit. A restored
                // rename retains the writer's insertion point.
                if history.select_title.replace(false) {
                    let handle = history.rename.read(cx).focus_handle(cx);
                    window.on_next_frame(move |w, cx| {
                        if handle.is_focused(w) {
                            handle.dispatch_action(&gpui_component::input::SelectAll, w, cx);
                        }
                    });
                }
                let length = history.title(cx).encode_utf16().count();
                let limit = History::TITLE_LIMIT;
                let valid = (1..=limit).contains(&length);
                let actions = row()
                    .gap(SPACE_6)
                    .child(div().flex_1().when(length + 10 >= limit, |counter| {
                        let label = format!("{length} / {limit}");
                        counter.child(
                            Description::new(
                                "agent-title-length",
                                if length > limit {
                                    Role::Alert
                                } else {
                                    Role::Label
                                },
                                if length > limit {
                                    format!("Shorten the title to save. {label}")
                                } else {
                                    label.clone()
                                },
                            )
                            .wrap(
                                caption(label).when(length > limit, |text| {
                                    text.text_color(rgb(Color::DangerText))
                                }),
                            ),
                        )
                    }))
                    .child(
                        Button::new("agent-cancel-title")
                            .compact()
                            .label("Cancel")
                            .accessible()
                            .disabled(history.busy)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.agent_history_escape(w, cx)),
                            ),
                    )
                    .child(
                        Button::new("agent-save-title")
                            .compact()
                            .primary()
                            .label("Save")
                            .accessible()
                            .disabled(history.busy || !valid)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.submit_agent_rename(rename.clone(), w, cx)
                            })),
                    );
                line = line.child(
                    column()
                        .w_full()
                        .min_w_0()
                        .gap(SPACE_6)
                        .px(SPACE_8)
                        .pb(SPACE_8)
                        .child(semantics::input(
                            "agent-chat-title-entry",
                            "Chat Title",
                            &history.rename,
                            cx,
                            Input::new(&history.rename),
                        ))
                        .child(actions),
                );
            }
            _ => {}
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
                let selected = self
                    .chat
                    .child
                    .as_ref()
                    .is_some_and(|open| open.chat == child.chat);
                let key = SharedString::from(format!("agent-child-{}", child.chat));
                let detail = self.child_meta(child);
                let mut description =
                    Description::new(key.clone(), Role::Button, child.title.clone())
                        .reveal_in(&scroll);
                if let Some(focus) = history.projection.child_focus.get(&child.chat) {
                    description = description.focused_with(focus.clone());
                }
                let row = row()
                    .ml(ICON_GUTTER * depth.min(6) as f32)
                    .min_w_0()
                    .gap(SPACE_5)
                    // Reserve the disclosure slot for leaves as well. A
                    // grandchild must always sit to the right of its parent.
                    .child(row().w(SPACE_20).flex_none().children(self.branch_toggle(
                        SCOPE,
                        &child.chat,
                        &child.title,
                        now,
                        cx,
                    )))
                    .child(
                        description
                            .properties(|node| {
                                node.set_selected(selected);
                                node.set_description(detail.clone());
                            })
                            .press(
                                column()
                                    .id(key)
                                    .flex_1()
                                    .min_w_0()
                                    .py(SPACE_4)
                                    .px(SPACE_8)
                                    .rounded(RADIUS_SMALL)
                                    .when(selected, |r| r.bg(ui.palette.hover))
                                    .hover(move |style| style.bg(ui.palette.hover))
                                    .child(
                                        ui.hinted_label("title", child.title.clone(), Text::Body)
                                            .w_full(),
                                    )
                                    .child(
                                        ui.ellipsis(detail, Text::Caption)
                                            .text_color(ui.palette.muted)
                                            .w_full(),
                                    ),
                                cx.listener(move |this, _, w, cx| {
                                    this.select_agent_chat(child_id.clone(), w, cx)
                                }),
                            )
                            .inset_focus(),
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
        // GPUI learns the overflow axes during the first prepaint. Requests
        // made earlier cannot scroll a freshly restored rename into view.
        if history.scroll.bounds().size.height == gpui::Pixels::ZERO && history.editing.is_some() {
            let view = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = view.update(cx, |view, cx| {
                    if let Some(history) = &view.chat.agent_history
                        && history.open
                    {
                        history.reveal_edit();
                        cx.notify();
                    }
                });
            });
        }
        if history.resume.is_some() && !history.dirty {
            let view = cx.weak_entity();
            window.on_next_frame(move |w, cx| {
                let _ = view.update(cx, |view, cx| view.resume_agent_history(w, cx));
            });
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
        let ui = crate::appearance::ui();
        let search = div()
            .px(SPACE_12)
            .py(SPACE_10)
            .flex_shrink_0()
            .child(semantics::input(
                "search-agent-chats",
                "Search Chats",
                &history.query,
                cx,
                Input::new(&history.query).prefix(icon("search", 14., BLUE)),
            ));
        let mut body = column()
            .id("agent-history")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&history.scroll)
            .px(SPACE_12)
            .pb(SPACE_12);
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
                Description::new("agent-resume-draft", Role::Button, "New Chat · Draft")
                    .focused_with(history.draft_focus.clone())
                    .reveal_in(&semantics::FocusScroll::Pane(history.scroll.clone()))
                    .press(
                        row()
                            .id("agent-resume-draft")
                            .w_full()
                            .flex_none()
                            .px(SPACE_10)
                            .gap(SPACE_8)
                            .mb(SPACE_8)
                            .min_h(ui.metrics.chat_row())
                            .rounded(RADIUS_SOFT)
                            .bg(ui.palette.card)
                            .hover(move |style| style.bg(ui.palette.hover))
                            .child(
                                icons::glyph("agent-new-chat", tokens::SMALL_ICON)
                                    .text_color(ui.palette.link),
                            )
                            .child(
                                ui.metrics
                                    .text(div(), Text::Body)
                                    .flex_1()
                                    .child("New Chat"),
                            )
                            .child(caption("Draft")),
                        cx.listener(|this, _, w, cx| this.new_agent_chat(w, cx)),
                    )
                    .inset_focus(),
            );
        }
        // Put titles and rows directly in the scroll view. Their indices are
        // shared by arrow-key traversal and inline row actions.
        for (i, group) in groups.iter().enumerate() {
            body = body.child(
                ui.metrics
                    .text(div(), Text::Compact)
                    .flex_shrink_0()
                    .px(SPACE_4)
                    .when(i > 0, |title| title.mt(SPACE_14))
                    .mb(SPACE_6)
                    .text_color(ui.palette.muted)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(group.title),
            );
            for (j, entry) in group.rows.iter().enumerate() {
                body = body.child(
                    self.agent_chat_row(history, entry, now, &mut fades, window, cx)
                        .bg(ui.palette.card)
                        .overflow_hidden()
                        .when(j == 0, |r| r.rounded_t(RADIUS_SOFT))
                        .when(j + 1 == group.rows.len(), |r| r.rounded_b(RADIUS_SOFT))
                        .when(j + 1 < group.rows.len(), |r| {
                            r.border_b(HAIRLINE).border_color(ui.palette.card_border)
                        }),
                );
            }
        }
        Some(
            column()
                .flex_1()
                .min_h_0()
                .capture_key_down(cx.listener(Self::navigate_agent_history))
                .child(search)
                .child(column().relative().flex_1().min_h_0().child(body).child(
                    crate::controls::scrollbar(
                        "agent-history-scroll",
                        &history.scroll,
                        history.query.read(cx).focus_handle(cx),
                    ),
                )),
        )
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
                            Some(background.status),
                        ))
                        .min_w_0()
                        .max_w_full()
                        .child(crate::appearance::ui().hinted_label(
                            "agent-background-title",
                            background.label.clone(),
                            Text::Compact,
                        ))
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
