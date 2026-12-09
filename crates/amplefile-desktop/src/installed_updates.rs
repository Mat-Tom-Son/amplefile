use crate::dialog::FileDialog;
use amplefile_host::HostClient;
use gpui::{App, BorrowAppContext, Context, Window};
use gpui_component::button::ButtonVariant;
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) struct InstalledUpdate {
    status: Status,
    restart: Box<dyn Fn()>,
}
impl gpui::Global for InstalledUpdate {}

#[derive(PartialEq, Eq)]
pub(super) enum Status {
    Unavailable,
    Enrolled,
    Ready(String),
    Restarting,
}

impl InstalledUpdate {
    pub(super) fn watch(
        cx: &mut App,
        state: PathBuf,
        mut engine_needs_restart: bool,
        restart: impl Fn() + 'static,
    ) {
        let monitor = amplefile_platform::installed_update::Monitor::for_running_installation();
        let version = amplefile_core::identity::VERSION;
        cx.set_global(Self {
            status: if monitor.is_some() && engine_needs_restart {
                Status::Ready(version.to_owned())
            } else if monitor.as_ref().is_some_and(|monitor| monitor.enrolled()) {
                Status::Enrolled
            } else {
                Status::Unavailable
            },
            restart: Box::new(restart),
        });
        let Some(mut monitor) = monitor else {
            return;
        };
        cx.spawn(async move |cx| {
            let executor = cx.background_executor().clone();
            loop {
                executor.timer(Duration::from_secs(2)).await;
                let state = state.clone();
                let (next, status, outdated) = executor
                    .spawn(async move {
                        let outdated = engine_needs_restart
                            && HostClient::connect(&state)
                                .is_ok_and(|host| host.engine_needs_restart());
                        let status = if let Some(available) = monitor.poll() {
                            Status::Ready(available)
                        } else if outdated {
                            Status::Ready(version.to_owned())
                        } else if monitor.enrolled() {
                            Status::Enrolled
                        } else {
                            Status::Unavailable
                        };
                        (monitor, status, outdated)
                    })
                    .await;
                monitor = next;
                engine_needs_restart = outdated;
                if !cx
                    .update(|cx| {
                        let current = &cx.global::<Self>().status;
                        if *current == Status::Restarting {
                            return false;
                        }
                        if *current != status {
                            cx.update_global::<Self, _>(|current, _| current.status = status);
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn status(cx: &App) -> &Status {
        cx.try_global::<Self>()
            .map_or(&Status::Unavailable, |update| &update.status)
    }

    pub(super) fn restarting(cx: &mut App) {
        cx.update_global::<Self, _>(|update, _| update.status = Status::Restarting);
    }

    pub(super) fn observe<T: 'static>(cx: &mut Context<T>) {
        cx.observe_global::<Self>(|_, cx| cx.notify()).detach();
    }
}

struct RunningWork {
    chats: usize,
    folders: BTreeSet<String>,
    agent: bool,
}

impl RunningWork {
    fn read(state: &Path) -> io::Result<Self> {
        let host = HostClient::connect(state)?;
        let activity = host.worker_chat_activity()?;
        let registry = amplefile_core::Registry::load(state)?;
        let active = activity
            .iter()
            .filter(|chat| chat.running && chat.folder != crate::agent::SCOPE)
            .collect::<Vec<_>>();
        Ok(Self {
            chats: active.len(),
            folders: active
                .iter()
                .filter_map(|row| {
                    registry
                        .folders()
                        .iter()
                        .find(|folder| folder.id == row.folder)
                        .map(|folder| folder.name.clone())
                })
                .collect(),
            agent: activity
                .iter()
                // An active Agent compaction is a running turn in the Engine.
                .any(|row| row.running && row.folder == crate::agent::SCOPE),
        })
    }

    fn warning(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.chats > 0 {
            let mut chats = if self.chats == 1 {
                "1 Worker Chat is working".to_owned()
            } else {
                format!("{} Worker Chats are working", self.chats)
            };
            if !self.folders.is_empty() {
                chats.push_str(&format!(
                    " ({})",
                    self.folders.iter().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
            parts.push(chats);
        }
        if self.agent {
            parts.push(
                if parts.is_empty() {
                    "The AmpleFile Agent is working"
                } else {
                    "the AmpleFile Agent is working"
                }
                .into(),
            );
        }
        (!parts.is_empty()).then(|| format!("{}. Restarting stops this work, and it is not run again. Queued messages are dropped.", parts.join(", and ")))
    }
}

pub(super) fn confirm<T: 'static>(state: &Path, window: &mut Window, cx: &mut Context<T>) {
    let Status::Ready(version) = InstalledUpdate::status(cx) else {
        return;
    };
    let version = version.clone();
    let state = state.to_owned();
    let work = cx
        .background_executor()
        .spawn(async move { RunningWork::read(&state) });
    cx.spawn_in(window, async move |view, cx| {
        let work = work.await;
        let _ = view.update_in(cx, |_, window, cx| {
            if !matches!(InstalledUpdate::status(cx), Status::Ready(available) if available == &version) {
                return;
            }
            let warning = match work {
                Ok(work) => work.warning(),
                Err(_) => Some("AmpleFile could not check what is running. Any Worker Chat or AmpleFile Agent turn still running when it restarts is stopped and not run again, and queued messages are dropped.".into()),
            };
            let mut body = format!("Your system's software updates already installed version {version}. AmpleFile quits and opens again on its own to use it.");
            let tone = match warning {
                Some(warning) => {
                    body.push(' ');
                    body.push_str(&warning);
                    ButtonVariant::Danger
                }
                None => ButtonVariant::Primary,
            };
            FileDialog::message("Restart AmpleFile to Update?", body)
                .confirm("Restart", tone, move |_, cx| {
                    if let Some(update) = cx.try_global::<InstalledUpdate>()
                        && matches!(&update.status, Status::Ready(available) if available == &version)
                    {
                        (update.restart)();
                    }
                    true
                }).show(window, cx);
        });
    }).detach();
}
