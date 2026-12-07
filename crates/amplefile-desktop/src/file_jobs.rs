use super::*;
use crate::appearance::rgb;
use amplefile_core::FileOperationStatus;
use amplefile_host::{HostClient, WindowAction};
use gpui::Task;
use gpui_component::{Disableable, button::Button};
use serde_json::Value;
use std::io;
use std::time::Duration;

struct Progress {
    title: &'static str,
    status: Option<FileOperationStatus>,
}

pub struct FileJobs {
    pub(super) undo: crate::file_undo::Stacks,
    state: PathBuf,
    running: std::collections::BTreeMap<Uuid, Progress>,
    error: Option<String>,
}
impl FileJobs {
    pub fn new(state: PathBuf) -> Self {
        Self {
            state,
            running: Default::default(),
            undo: Default::default(),
            error: None,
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
            },
        );
        let profile = self.state.clone();
        let work = cx
            .background_executor()
            .spawn(async move { HostClient::launch(&profile)?.window_action_with_id(id, action) });
        let profile = self.state.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if !this
                    .update(cx, |s, _| s.running.contains_key(&id))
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = gpui::div().flex().flex_col().flex_shrink_0();
        for (&id, job) in &self.running {
            let title = match &job.status {
                Some(s) if s.stopping => format!("Stopping {}", job.title.to_lowercase()),
                Some(s) => {
                    let count = match s.total_items {
                        Some(total) => format!("{} of {total} items", s.items_done),
                        None => format!("{} items", s.items_done),
                    };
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
                None => job.title.into(),
            };
            list = list.child(
                gpui::div()
                    .flex()
                    .items_center()
                    .px(px(12.))
                    .gap(px(6.))
                    .py(px(3.))
                    .bg(rgb(0x27272a))
                    .text_color(rgb(0xf1f1f3))
                    .child(gpui::div().flex_1().truncate().child(title))
                    .child(
                        Button::new(gpui::SharedString::from(format!("stop-{id}")))
                            .label("Stop")
                            .compact()
                            .disabled(
                                job.status
                                    .as_ref()
                                    .is_none_or(|s| s.stopping || s.stage == "finishing"),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.stop(id, cx))),
                    ),
            );
        }
        if let Some(e) = &self.error {
            list = list.child(
                gpui::div()
                    .px(px(12.))
                    .text_color(rgb(0xffa39f))
                    .child(e.clone()),
            )
        }
        list
    }
}
