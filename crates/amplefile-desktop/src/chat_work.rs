use super::*;
use crate::appearance::theme::Color;
use crate::semantics::{self, Description};
use crate::{
    appearance::rgb,
    controls::Button,
    views::{caption, column, row},
};
use accesskit::Role;
use amplefile_desktop::ui::tokens::*;
use amplefile_engine::{WorkFile, WorkPlacement};
use amplefile_host::HostClient;
use gpui::{FontWeight, div};
use gpui_component::Disableable;

impl FileManager {
    pub(super) fn request_stop_task(&self) -> Option<Uuid> {
        self.chat.running().or_else(|| {
            self.chat
                .questions
                .work
                .as_ref()
                .filter(|work| work.can_stop)
                .map(|work| work.task_id)
        })
    }

    pub(super) fn blocks_new_message(&self) -> bool {
        self.chat.running().is_some()
            || self
                .chat
                .questions
                .work
                .as_ref()
                .is_some_and(|work| work.can_stop && !work.can_reply)
    }

    pub(super) fn has_request_progress(&self) -> bool {
        let questions = &self.chat.questions;
        questions.work.is_some()
            || !questions.rows.is_empty()
            || questions.notice.is_some()
            || questions.sent.is_some()
            || self.has_root_interaction()
    }

    pub(super) fn request_progress(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let description = Description::new("work-progress", Role::Group, "Work Progress");
        let interaction = self
            .interaction_form(self.chat.transcript.focus_scroll(), window, cx)
            .map(|card| card.body);
        let questions = self.question_cards(cx);
        let request_margin = if self.agent { SPACE_5 } else { SPACE_12 };
        let Some(work) = self.chat.questions.work.as_ref() else {
            return (interaction.is_some() || questions.is_some()).then(|| {
                description.wrap(
                    column()
                        .when(!self.agent, |section| section.py(request_margin))
                        .children(interaction)
                        .children(questions),
                )
            });
        };
        let replies = || {
            self.chat
                .transcript
                .replies_for_turn(work.task_id, &self.chat.messages)
        };
        let same_outcome = matches!(work.label.as_str(), "Couldn’t Finish" | "Stopped")
            && (self.chat.turns.iter().any(|turn| {
                turn.request.id == work.task_id
                    && matches!(
                        turn.status,
                        amplefile_engine::TurnStatus::Failed
                            | amplefile_engine::TurnStatus::Interrupted
                            | amplefile_engine::TurnStatus::Stopped
                    )
            }) || replies().any(|message| {
                message
                    .details
                    .get("interruption")
                    .is_some_and(|value| value.is_object())
            }));
        let detail = work.detail.as_ref().filter(|detail| {
            !same_outcome
                || work.can_continue
                || [
                    "This request reached",
                    "A background job",
                    "The selected result",
                    "The follow-up",
                ]
                .iter()
                .any(|prefix| detail.starts_with(prefix))
        });
        let summary = work.summary.as_ref().filter(|summary| {
            !(summary.as_str() == "Files from the completed work." && !work.files.is_empty())
                && !self.chat.turns.iter().any(|turn| {
                    work.task_id == turn.request.id && turn.reply.trim() == summary.trim()
                })
                && !replies().any(|message| message.content.trim() == summary.trim())
        });
        let idle = self.chat.running().is_none();
        let show_status = idle
            && !same_outcome
            && (work.label != "Finished"
                || work.had_questions
                || !work.children.is_empty()
                || !work.files.is_empty()
                || !work.checklist.is_empty()
                || summary.is_some()
                || questions.is_some());
        let show_stop = idle && work.can_stop;
        if !show_status
            && !show_stop
            && !work.can_continue
            && detail.is_none()
            && work.checklist.is_empty()
            && work.children.is_empty()
            && work.files.is_empty()
            && work.placements.is_empty()
            && summary.is_none()
            && questions.is_none()
            && interaction.is_none()
        {
            return None;
        }
        let mut progress = column()
            .gap(SPACE_8)
            .py(request_margin)
            .children(
                self.agent
                    .then(|| agent_placement_labels(work))
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, label)| {
                        semantics::text(("work-placement", i), label.clone(), caption(label))
                    }),
            )
            .when(show_status || show_stop, |progress| {
                progress.child(
                    row()
                        .justify_between()
                        .when(show_status, |line| {
                            let color = if !self.chat.questions.rows.is_empty()
                                || matches!(
                                    work.label.as_str(),
                                    "Waiting for a Worker"
                                        | "Needs Your Answer"
                                        | "Ready to Continue"
                                ) {
                                Color::WarningText
                            } else if work.can_stop {
                                Color::AccentText
                            } else {
                                Color::TextMuted
                            };
                            line.child(
                                row()
                                    .gap(SPACE_8)
                                    .child(
                                        div().size(SPACE_6).rounded(RADIUS_CAPSULE).bg(rgb(color)),
                                    )
                                    .child(
                                        Description::new(
                                            "work-status",
                                            Role::Status,
                                            work.label.clone(),
                                        )
                                        .wrap(caption(work.label.clone())),
                                    ),
                            )
                        })
                        .when(show_stop, |line| {
                            line.child(
                                Button::new("stop-request")
                                    .compact()
                                    .ghost()
                                    .label("Stop")
                                    .accessible()
                                    .disabled(self.chat.stopping)
                                    .on_click(cx.listener(|v, _, w, cx| v.stop(w, cx))),
                            )
                        }),
                )
            })
            .when_some(detail.cloned(), |progress, detail| {
                progress.child(semantics::text(
                    "work-detail",
                    detail.clone(),
                    caption(detail),
                ))
            })
            .when(work.can_continue, |progress| {
                progress.child(
                    row().child(
                        Button::new("continue-work")
                            .primary()
                            .compact()
                            .label("Continue with Saved Results")
                            .accessible()
                            .disabled(!idle || self.chat.busy || self.chat_archived())
                            .on_click(cx.listener(|v, _, _, cx| v.continue_work(cx))),
                    ),
                )
            })
            .children(work.checklist.iter().enumerate().map(|(i, item)| {
                use amplefile_desktop::ui::{icons, tokens};
                let (background, border, status, mark) = match item.status.as_str() {
                    "done" => (
                        Color::AccentText,
                        Color::AccentText,
                        "Done",
                        Some(
                            icons::glyph("check", tokens::SPACE_12)
                                .text_color(rgb(Color::Panel))
                                .into_any_element(),
                        ),
                    ),
                    "doing" => (
                        Color::Panel,
                        Color::AccentText,
                        "In Progress",
                        Some(
                            div()
                                .size(tokens::SPACE_4)
                                .rounded(RADIUS_CAPSULE)
                                .bg(rgb(Color::AccentText))
                                .into_any_element(),
                        ),
                    ),
                    _ => (Color::Panel, Color::Border, "Pending", None),
                };
                let line = row()
                    .items_start()
                    .gap(SPACE_7)
                    .text_size(crate::appearance::ui().metrics.font(Text::Body))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .mt(SPACE_2)
                            .size(SPACE_14)
                            .rounded(RADIUS_TIGHT)
                            .border_1()
                            .border_color(rgb(border))
                            .bg(rgb(background))
                            .children(mark),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .child(item.text.clone())
                            .when(item.status == "done", |text| {
                                text.text_color(rgb(Color::TextMuted))
                            })
                            .when(item.status == "doing", |text| {
                                text.font_weight(FontWeight::MEDIUM)
                            }),
                    );
                semantics::text(
                    ("work-checklist-step", i),
                    format!("{}, {status}", item.text),
                    line,
                )
            }))
            .children(interaction)
            .children(questions)
            .when(
                work.question_count > self.chat.questions.rows.len(),
                |progress| {
                    let count = work.question_count - self.chat.questions.rows.len();
                    let detail = format!("{count} more questions follow these answers.");
                    progress.child(semantics::text(
                        "work-more-questions",
                        detail.clone(),
                        caption(detail),
                    ))
                },
            );

        if !work.children.is_empty() {
            let expanded = self.agent || self.chat.questions.show_children;
            if self.agent {
                progress = progress.child(caption("Delegated Work"));
            } else {
                let label = if work.children.len() == 1 {
                    "Work Across Another Worker".into()
                } else {
                    format!("Work Across {} Workers", work.children.len())
                };
                progress = progress.child(
                    row().child(
                        Button::new("cross-worker-details")
                            .compact()
                            .ghost()
                            .child(crate::motion::disclosure_chevron(if expanded {
                                1.
                            } else {
                                0.
                            }))
                            .label(label)
                            .accessible()
                            .accessible_properties(move |node| node.set_expanded(expanded))
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.chat.questions.show_children = !v.chat.questions.show_children;
                                cx.notify();
                            })),
                    ),
                );
            }
            if expanded {
                progress = progress.children(work.children.iter().enumerate().map(|(i, child)| {
                    let ui = crate::appearance::ui();
                    let line = row()
                        .w_full()
                        .min_w_0()
                        .gap(SPACE_8)
                        .child(ui.hinted_label(
                            ("delegated-title", i),
                            child.title.clone(),
                            Text::Compact,
                        ))
                        .child(caption(child.label.clone()).flex_shrink_0());
                    semantics::text(
                        ("delegated-work-row", i),
                        format!("{}, {}", child.title, child.label),
                        line,
                    )
                }));
            }
        }
        if let Some(summary) = summary {
            progress = progress.child(semantics::text(
                "work-summary",
                summary.clone(),
                div()
                    .text_size(crate::appearance::ui().metrics.font(Text::Body))
                    .child(summary.clone()),
            ));
        }
        Some(description.wrap(
            progress.children(work.files.iter().cloned().enumerate().map(|(index, file)| {
                self.work_file_button(("work-result-file", index), file, None, cx)
            })),
        ))
    }

    /// Worker replies and delegated results share a control. Keep the
    /// filename and its location on independent lines, with Open visible
    /// even when both labels are long.
    pub(super) fn work_file_button(
        &self,
        id: impl Into<gpui::ElementId>,
        file: WorkFile,
        action: Option<(&'static str, gpui::Pixels)>,
        cx: &Context<Self>,
    ) -> semantics::Press {
        let ui = crate::appearance::ui();
        let id = id.into();
        let path = Path::new(&file.path);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&file.path);
        let folder = &file.connected_folder_name;
        let parent = path
            .parent()
            .and_then(Path::file_name)
            .and_then(|p| p.to_str())
            .unwrap_or(folder);
        let (title, detail, label) = if let Some((verb, available)) = action {
            let label = format!("{verb} {name}, {folder}");
            // At narrow reading measures let the filename have the first
            // line. Keep the adjacent folder visible alongside the verb.
            if available < ui.metrics.font(Text::Body) * 19. {
                (name.to_owned(), format!("{verb} · {parent}"), label)
            } else {
                (format!("{verb} {name}"), parent.to_owned(), label)
            }
        } else {
            (name.to_owned(), folder.clone(), name.to_owned())
        };
        let hint = self
            .nav
            .folder
            .as_ref()
            .filter(|scope| scope.id == file.connected_folder_id)
            .map_or_else(
                || format!("{folder} · {}", file.path),
                |scope| scope.root.join(path).display().to_string(),
            );
        let description = Description::new(id.clone(), Role::Button, label)
            .properties(|node| {
                node.set_description(format!("Open File · {folder} · {}", file.path))
            })
            .reveal_in(&self.chat.transcript.focus_scroll());
        let row = row()
            .id(id)
            .w_full()
            .min_w_0()
            .px(SPACE_10)
            .py(SPACE_7)
            .gap(SPACE_9)
            .rounded(RADIUS_SOFT)
            .bg(ui.palette.card)
            .border(BORDER)
            .border_color(ui.palette.card_border)
            .hover(move |style| style.bg(ui.palette.hover))
            .tooltip(move |_, cx| crate::controls::tooltip(hint.clone(), cx))
            .child(crate::views::file_glyph(path, false, 22.).flex_shrink_0())
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(SPACE_2)
                    .child(
                        ui.file_label(title, Text::Body, false)
                            .font_weight(FontWeight::MEDIUM)
                            .w_full(),
                    )
                    .child(
                        ui.ellipsis(detail, Text::Caption)
                            .text_color(ui.palette.muted)
                            .w_full(),
                    ),
            )
            .child(
                ui.metrics
                    .text(div(), Text::Compact)
                    .flex_shrink_0()
                    .text_color(ui.palette.link)
                    .child("Open"),
            );

        description
            .press(
                row,
                cx.listener(move |view, _, _, cx| view.open_work_file(file.clone(), cx)),
            )
            .inset_focus()
    }

    pub(super) fn open_work_file(&mut self, file: WorkFile, cx: &mut Context<Self>) {
        let Some(folder) = self
            .sidebar
            .folders
            .iter()
            .find(|f| f.id == file.connected_folder_id)
            .cloned()
        else {
            self.chat.error = Some("The result’s Connected Folder is unavailable.".into());
            cx.notify();
            return;
        };
        let state = self.state.clone();
        let check = cx.background_executor().spawn(async move {
            let paths = amplefile_core::exact_chat_files(
                &state,
                &folder,
                std::slice::from_ref(&file.path),
            )?;
            paths
                .contains(&file.path)
                .then(|| folder.root.join(&file.path))
                .ok_or_else(|| std::io::Error::other("Could not open this file."))
        });
        let generation = self.chat.generation;
        cx.spawn(async move |view, cx| {
            let result = check.await;
            let _ = view.update(cx, |v, cx| {
                if v.chat.generation != generation {
                    return;
                }
                match result {
                    Ok(path) => cx.open_with_system(&path),
                    Err(error) => v.chat.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn continue_work(&mut self, cx: &mut Context<Self>) {
        if self.chat.busy || self.chat.running().is_some() || self.chat_archived() {
            return;
        }
        let Some(work) = self
            .chat
            .questions
            .work
            .as_ref()
            .filter(|work| work.can_continue)
        else {
            return;
        };
        let Some((_, folder)) = self.chat_context() else {
            return;
        };
        let state = self.state.clone();
        let request = work.request_id.clone();
        let chat = self.chat.id.clone();
        let generation = self.chat.generation;
        self.chat.busy = true;
        let work = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?.continue_chat_work(folder, chat, request)
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |v, cx| {
                if v.chat.generation != generation {
                    return;
                }
                v.chat.busy = false;
                match result {
                    Ok(turn) => v.merge_turns(vec![turn], cx),
                    Err(error) => v.chat.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// The popover shows placements before the durable work details and result files.
pub(super) fn agent_placement_labels(work: &amplefile_engine::ChatWork) -> Vec<String> {
    if work.placements.is_empty() {
        return Vec::new();
    }
    std::iter::once("Files and Connected Folders".to_owned())
        .chain(work.placements.iter().map(|item| match item {
            WorkPlacement::Copied { name, destination } => {
                format!("Copied {name} to {destination}")
            }
            WorkPlacement::Connected {
                name: Some(name),
                destination,
            } => {
                format!("Connected {name} as {destination}")
            }
            WorkPlacement::Connected {
                name: None,
                destination,
            } => format!("Connected {destination}"),
            WorkPlacement::Created(name) => format!("Created {name}"),
            WorkPlacement::Unrecorded(name) => format!("{name} · No recorded placement"),
        }))
        .collect()
}
