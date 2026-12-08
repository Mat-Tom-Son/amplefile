use super::*;
use crate::appearance::theme::Color;
use crate::{appearance::rgb, controls::Button, views::caption};
use amplefile_engine::{WorkFile, WorkPlacement};
use amplefile_host::HostClient;
use gpui::{Div, Stateful, div};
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

    pub(super) fn work_progress(&self, cx: &Context<Self>) -> Option<Stateful<Div>> {
        let work = self.chat.questions.work.as_ref()?;
        let summary = work.summary.as_ref().filter(|summary| {
            !self
                .chat
                .messages
                .iter()
                .any(|m| m.role == "assistant" && m.content.trim() == summary.trim())
                && !self
                    .chat
                    .turns
                    .iter()
                    .any(|t| t.request.id == work.task_id && t.reply.trim() == summary.trim())
        });
        let stoppable = work.can_stop && self.chat.running().is_none();
        if !stoppable
            && !work.can_continue
            && work.detail.is_none()
            && work.checklist.is_empty()
            && work.children.is_empty()
            && work.files.is_empty()
            && work.placements.is_empty()
            && summary.is_none()
        {
            return None;
        }
        let mut card = div()
            .id("work-progress")
            .flex()
            .flex_col()
            .gap(px(6.))
            .max_h(px(180.))
            .flex_shrink_0()
            .overflow_y_scroll()
            .mx(px(12.))
            .mb(px(6.))
            .p(px(9.))
            .rounded(px(8.))
            .bg(rgb(Color::Stripe))
            .children(
                self.agent
                    .then(|| agent_placement_labels(work))
                    .into_iter()
                    .flatten()
                    .map(caption),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(caption(work.label.clone()))
                    .when(stoppable, |line| {
                        line.child(
                            Button::new("stop-request")
                                .compact()
                                .label("Stop")
                                .disabled(self.chat.stopping)
                                .on_click(cx.listener(|v, _, w, cx| v.stop(w, cx))),
                        )
                    }),
            )
            .when_some(work.detail.clone(), |card, detail| {
                card.child(caption(detail))
            })
            .when(work.can_continue, |card| {
                card.child(
                    Button::new("continue-work")
                        .compact()
                        .label("Continue with Saved Results")
                        .disabled(
                            self.chat.busy
                                || self.chat_lifecycle() != amplefile_core::ChatLifecycle::Active,
                        )
                        .on_click(cx.listener(|v, _, w, cx| v.continue_work(w, cx))),
                )
            })
            .children(work.checklist.iter().map(|item| {
                let mark = match item.status.as_str() {
                    "done" => "✓",
                    "doing" => "•",
                    _ => "○",
                };
                caption(format!("{mark}  {}", item.text))
            }));
        if !work.children.is_empty() {
            if self.agent {
                card = card.child(caption("Delegated Work"));
            } else {
                let label = if work.children.len() == 1 {
                    "Work Across Another Worker".into()
                } else {
                    format!("Work Across {} Workers", work.children.len())
                };
                card = card.child(
                    Button::new("cross-worker-details")
                        .compact()
                        .ghost()
                        .label(label)
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.chat.questions.show_children = !v.chat.questions.show_children;
                            cx.notify();
                        })),
                );
            }
            if self.agent || self.chat.questions.show_children {
                card = card.children(
                    work.children
                        .iter()
                        .map(|child| caption(format!("{} · {}", child.title, child.label))),
                );
            }
        }
        if let Some(summary) = summary {
            card = card.child(div().child(summary.clone()));
        }
        card = card.children(work.files.iter().cloned().enumerate().map(|(index, file)| {
            let name = Path::new(&file.path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&file.path);
            Button::new(("work-result-file", index))
                .compact()
                .label(name.to_owned())
                .tooltip(format!("{} · {}", file.connected_folder_name, file.path))
                .on_click(cx.listener(move |v, _, _, cx| v.open_work_file(file.clone(), cx)))
        }));
        Some(card)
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

    fn continue_work(&mut self, _window: &Window, cx: &mut Context<Self>) {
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
                if let Err(error) = result {
                    v.chat.error = Some(error.to_string());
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
