use super::*;
use crate::appearance::theme::Color;
use crate::semantics::{self, Description};
use crate::{
    appearance::rgb,
    controls::Button,
    views::{caption, column, row},
};
use accesskit::Role;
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
        questions.work.is_some() || !questions.rows.is_empty() || questions.notice.is_some()
    }

    pub(super) fn request_progress(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let description = Description::new("work-progress", Role::Group, "Work Progress");
        let questions = self.question_cards(cx);
        let Some(work) = self.chat.questions.work.as_ref() else {
            return questions.map(|questions| description.wrap(questions));
        };
        let summary = work.summary.as_ref().filter(|summary| {
            !(summary.as_str() == "Files from the completed work." && !work.files.is_empty())
                && !self.chat.turns.iter().any(|turn| {
                    work.task_id == turn.request.id && turn.reply.trim() == summary.trim()
                })
                && !self.chat.messages.iter().rev().any(|message| {
                    message.role == "assistant"
                        && message
                            .details
                            .get("turnId")
                            .and_then(|id| id.as_str())
                            .and_then(|id| id.parse::<Uuid>().ok())
                            == Some(work.task_id)
                        && message.content.trim() == summary.trim()
                })
        });
        let idle = self.chat.running().is_none();
        let show_status = idle
            && (work.label != "Finished"
                || !work.children.is_empty()
                || !work.files.is_empty()
                || !work.checklist.is_empty()
                || summary.is_some()
                || questions.is_some());
        let show_stop = idle && work.can_stop;
        if !show_status
            && !show_stop
            && !work.can_continue
            && work.detail.is_none()
            && work.checklist.is_empty()
            && work.children.is_empty()
            && work.files.is_empty()
            && work.placements.is_empty()
            && summary.is_none()
            && questions.is_none()
        {
            return None;
        }
        let mut progress = column()
            .gap(px(8.))
            .py(px(5.))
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
                            let color = if !self.chat.questions.rows.is_empty() {
                                Color::WarningText
                            } else if work.can_stop {
                                Color::AccentText
                            } else {
                                Color::TextMuted
                            };
                            line.child(
                                row()
                                    .gap(px(8.))
                                    .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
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
            .when_some(work.detail.clone(), |progress, detail| {
                progress.child(semantics::text(
                    "work-detail",
                    detail.clone(),
                    caption(detail),
                ))
            })
            .when(work.can_continue && !self.agent, |progress| {
                progress.child(
                    row().child(
                        Button::new("continue-work")
                            .primary()
                            .compact()
                            .label("Continue with Saved Results")
                            .accessible()
                            .disabled(
                                !idle
                                    || self.chat.busy
                                    || self.chat_lifecycle()
                                        != amplefile_core::ChatLifecycle::Active,
                            )
                            .on_click(cx.listener(|v, _, _, cx| v.continue_work(cx))),
                    ),
                )
            })
            .children(work.checklist.iter().enumerate().map(|(i, item)| {
                let (mark, ink, background, border, status) = match item.status.as_str() {
                    "done" => (
                        "✓",
                        Color::Panel,
                        Color::AccentText,
                        Color::AccentText,
                        "Done",
                    ),
                    "doing" => (
                        "•",
                        Color::AccentText,
                        Color::Panel,
                        Color::AccentText,
                        "In Progress",
                    ),
                    _ => ("", Color::TextMuted, Color::Panel, Color::Border, "Pending"),
                };
                let line = row()
                    .items_start()
                    .gap(px(7.))
                    .text_size(px(13.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .mt(px(2.))
                            .size(px(14.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(border))
                            .bg(rgb(background))
                            .text_size(px(10.))
                            .text_color(rgb(ink))
                            .child(mark),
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
            .children(questions);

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
                    let line = row()
                        .items_start()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(12.))
                                .child(child.title.clone()),
                        )
                        .child(caption(child.label.clone()));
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
                div().text_size(px(13.)).child(summary.clone()),
            ));
        }
        Some(description.wrap(
            progress.children(work.files.iter().cloned().enumerate().map(|(index, file)| {
                let name = Path::new(&file.path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&file.path);
                Button::new(("work-result-file", index))
                    .compact()
                    .ghost()
                    .w_full()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.))
                            .min_w_0()
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .child(
                        caption(format!("{} · Open File", file.connected_folder_name))
                            .flex_shrink_0(),
                    )
                    .tooltip(format!("{} · {}", file.connected_folder_name, file.path))
                    .accessible_as(Role::Button, name.to_owned())
                    .accessible_properties({
                        let folder = file.connected_folder_name.clone();
                        move |node| node.set_description(folder)
                    })
                    .on_click(cx.listener(move |v, _, _, cx| v.open_work_file(file.clone(), cx)))
            })),
        ))
    }

    pub(super) fn open_work_file(&mut self, file: WorkFile, cx: &mut Context<Self>) {
        let Some(folder) = self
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
            let paths = amplefile_core::resolve_chat_file_links(
                &state,
                &folder,
                std::slice::from_ref(&file.path),
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            // Result paths are exact. Do not open a substitute with the same basename.
            paths
                .get(&file.path)
                .filter(|path| **path == folder.root.join(&file.path))
                .cloned()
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
        if self.chat.busy
            || self.chat.running().is_some()
            || self.chat_lifecycle() != amplefile_core::ChatLifecycle::Active
        {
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
        let Some(folder) = self.folder.as_ref().map(|f| f.id.clone()) else {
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
