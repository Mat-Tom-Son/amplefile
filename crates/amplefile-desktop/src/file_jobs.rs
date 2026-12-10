use super::*;
use crate::appearance::rgb;
use crate::appearance::theme::Color;
use crate::controls::Button;
use crate::semantics::Description;
use accesskit::Role;
use amplefile_core::FileOperationStatus;
use amplefile_desktop::ui::tokens::{
    FILE_JOB_PROGRESS_HEIGHT, FILE_JOB_PROGRESS_WIDTH, SPACE_3, SPACE_6, SPACE_12,
};
use amplefile_host::{HostClient, WindowAction};
use gpui::Task;
use gpui_component::Disableable;
use serde_json::Value;
use std::io;
use std::time::Duration;

struct Progress {
    title: &'static str,
    status: Option<FileOperationStatus>,
    shown: bool,
    width: Option<crate::motion::ScalarTransition>,
}

const SHOW_AFTER: Duration = Duration::from_millis(600);

pub struct FileJobs {
    pub(super) undo: crate::file_undo::Stacks,
    queue: std::collections::VecDeque<(bool, async_channel::Sender<io::Result<Value>>)>,
    state: PathBuf,
    running: std::collections::BTreeMap<Uuid, Progress>,
    error: Option<String>,
}
impl FileJobs {
    pub fn new(state: PathBuf) -> Self {
        Self {
            state,
            queue: Default::default(),
            running: Default::default(),
            undo: Default::default(),
            error: None,
        }
    }
    pub fn reverse(&mut self, redo: bool, cx: &mut Context<Self>) -> Task<io::Result<Value>> {
        let (send, receive) = async_channel::bounded(1);
        if self.queue.len() < 50 {
            self.queue.push_back((redo, send));
        } else {
            let _ = send.try_send(Err(io::Error::other("The file Undo queue is full.")));
        }
        self.next_reversal(cx);
        cx.background_executor().spawn(async move {
            receive
                .recv()
                .await
                .map_err(|_| io::Error::other("The file window closed."))?
        })
    }
    pub fn next_reversal(&mut self, cx: &mut Context<Self>) {
        if !self.undo.idle() {
            return;
        }
        while let Some((redo, reply)) = self.queue.pop_front() {
            let (token, label) = match self.undo.take(redo) {
                Ok(change) => change,
                Err(reason) => {
                    let _ = reply.try_send(Err(io::Error::other(reason)));
                    continue;
                }
            };
            let state = self.state.clone();
            let work = cx.background_executor().spawn(async move {
                HostClient::launch(&state)?.window_action(WindowAction::ReverseFileChange { token })
            });
            cx.spawn(async move |jobs, cx| {
                let mut outcome = work.await;
                if let Ok(result) = &mut outcome {
                    result["performedLabel"] = Value::String(label);
                }
                let _ = jobs.update(cx, |jobs, cx| {
                    jobs.undo.reversed(redo, outcome.as_ref().ok());
                    let _ = reply.try_send(outcome);
                    jobs.next_reversal(cx);
                });
            })
            .detach();
            break;
        }
    }
    pub fn run(
        &mut self,
        title: &'static str,
        action: WindowAction,
        cx: &mut Context<Self>,
    ) -> Task<io::Result<Value>> {
        let id = Uuid::new_v4();
        self.error = None;
        self.running.insert(
            id,
            Progress {
                title,
                status: None,
                shown: false,
                width: None,
            },
        );
        let profile = self.state.clone();
        let work = cx
            .background_executor()
            .spawn(async move { HostClient::launch(&profile)?.window_action_with_id(id, action) });
        let profile = self.state.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOW_AFTER).await;
            loop {
                if !this
                    .update(cx, |s, cx| {
                        let Some(progress) = s.running.get_mut(&id) else {
                            return false;
                        };
                        if !progress.shown {
                            progress.shown = true;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                let profile = profile.clone();
                let state = cx
                    .background_executor()
                    .spawn(async move { HostClient::connect(&profile)?.file_operation_status(id) })
                    .await;
                if let Ok(Some(status)) = state {
                    let _ = this.update(cx, |s, cx| {
                        if let Some(progress) = s.running.get_mut(&id) {
                            progress.status = Some(status);
                            cx.notify();
                        }
                    });
                }
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
            }
        })
        .detach();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = work.await;
            let _ = this.update(cx, |s, cx| {
                s.running.remove(&id);
                cx.notify()
            });
            outcome
        })
    }
    fn stop(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            HostClient::connect(&state)?
                .window_action(WindowAction::StopOperation { operation: id })
        });
        cx.spawn(async move |this, cx| {
            if let Err(e) = work.await {
                let _ = this.update(cx, |s, cx| {
                    s.error = Some(e.to_string());
                    cx.notify()
                });
            }
        })
        .detach()
    }
}
impl Render for FileJobs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = gpui::div().flex().flex_col().flex_shrink_0();
        let mut shown = false;
        for (&id, job) in self.running.iter_mut().filter(|(_, job)| job.shown) {
            shown = true;
            let mut title = match &job.status {
                Some(s) if s.stopping => format!("Stopping {}", job.title.to_lowercase()),
                Some(s) => {
                    let count = match s.total_items {
                        Some(total) => {
                            format!("{} of {}", s.items_done, places::item_count(total as usize))
                        }
                        None => places::item_count(s.items_done as usize),
                    };
                    if s.stage == "removing" {
                        format!("{} · {count}", job.title)
                    } else {
                        let size = match s.total_bytes {
                            Some(bytes) => format!(
                                "{} of {}",
                                places::bytes(s.bytes_done),
                                places::bytes(bytes)
                            ),
                            None => places::bytes(s.bytes_done),
                        };
                        format!("{} · {count} · {size}", job.title)
                    }
                }
                None => job.title.into(),
            };
            if let Some(current) = job.status.as_ref().and_then(|s| s.current.as_deref()) {
                title.push_str(" — ");
                title.push_str(current);
            }
            let amount = job.status.as_ref().and_then(|status| {
                status
                    .total_bytes
                    .filter(|&total| total > 0)
                    .map(|total| (status.bytes_done, total))
                    .or_else(|| {
                        status
                            .total_items
                            .filter(|&total| total > 0)
                            .map(|total| (status.items_done, total))
                    })
            });
            let fill_id = gpui::SharedString::from(format!("file-operation-sweep-{id}"));
            let reduced = crate::appearance::reduce_motion();
            let target_width = amount.map_or(if reduced { 1. } else { 0.3 }, |(done, total)| {
                done.min(total) as f32 / total as f32
            });
            let width =
                crate::motion::ScalarTransition::sample(&mut job.width, target_width, window);
            let fill = gpui::div()
                .absolute()
                .left_0()
                .h_full()
                .w(gpui::relative(width))
                .rounded_full()
                .bg(rgb(Color::AccentText));
            let fill = if amount.is_none() && !reduced {
                use gpui::AnimationExt;
                fill.with_animation(
                    fill_id,
                    gpui::Animation::new(Duration::from_millis(1200)).repeat(),
                    |fill, t| fill.left(gpui::relative(crate::motion::operation_sweep(t))),
                )
                .into_any_element()
            } else {
                fill.when(amount.is_none(), |fill| fill.opacity(0.35))
                    .into_any_element()
            };
            list = list.child(crate::motion::operation_entry(
                gpui::div()
                    .flex()
                    .items_center()
                    .px(SPACE_12)
                    .gap(SPACE_6)
                    .py(SPACE_3)
                    .bg(rgb(Color::Sidebar))
                    .text_color(rgb(Color::Text))
                    .child(
                        Description::new(
                            gpui::SharedString::from(format!("file-progress-{id}")),
                            Role::ProgressIndicator,
                            job.title,
                        )
                        .properties(|node| {
                            // The Unix adapter exports the numeric range but
                            // does not map AccessKit's value text for progress.
                            node.set_value(title.clone());
                            node.set_description(title.clone());
                            node.set_live(accesskit::Live::Polite);
                            if let Some((done, total)) = amount {
                                node.set_min_numeric_value(0.);
                                node.set_max_numeric_value(total as f64);
                                node.set_numeric_value(done.min(total) as f64);
                            }
                        })
                        .wrap(gpui::div().flex_1().truncate().child(title)),
                    )
                    .child(
                        gpui::div()
                            .relative()
                            .w(FILE_JOB_PROGRESS_WIDTH)
                            .h(FILE_JOB_PROGRESS_HEIGHT)
                            .rounded_full()
                            .overflow_hidden()
                            .bg(rgb(Color::Border))
                            .child(fill),
                    )
                    .child(
                        Button::new(gpui::SharedString::from(format!("stop-{id}")))
                            .label("Stop")
                            .accessible_as(accesskit::Role::Button, format!("Stop: {}", job.title))
                            .compact()
                            .disabled(
                                job.status
                                    .as_ref()
                                    .is_none_or(|s| s.stopping || s.stage == "finishing"),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.stop(id, cx))),
                    ),
                gpui::SharedString::from(format!("file-operation-entry-{id}")).into(),
            ));
        }
        if let Some(e) = &self.error {
            list = list.child(
                gpui::div()
                    .px(SPACE_12)
                    .text_color(rgb(Color::DangerText))
                    .child(e.clone()),
            )
        }
        if shown {
            Description::new("file-operations", Role::Region, "File operations")
                .wrap(list)
                .into_any_element()
        } else {
            list.into_any_element()
        }
    }
}
