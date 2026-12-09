use super::*;
use crate::panel_search::{poll_interval, read_folder};
use amplefile_core::{IndexActivity, SmartSearchStatus};
use amplefile_host::{FolderAct, HostClient, Surface};

#[derive(Default)]
pub(super) struct SearchPreferencesChanged;
impl gpui::Global for SearchPreferencesChanged {}

pub fn changed(cx: &mut App) {
    cx.set_global(SearchPreferencesChanged);
}

pub fn observe(cx: &mut Context<FileManager>) {
    cx.observe_global::<SearchPreferencesChanged>(|v, cx| v.read_smart_search(cx))
        .detach();
}

#[derive(Default)]
pub struct SmartSearch {
    pub status: Option<SmartSearchStatus>,
    pub activity: IndexActivity,
    pub busy: bool,
    pub error: Option<String>,
    folder: Option<String>,
    version: u64,
}
impl FileManager {
    pub fn read_smart_search(&mut self, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        if self.smart.folder.as_deref() == folder.as_ref().map(|f| f.id.as_str()) && self.smart.busy
        {
            return;
        }
        self.smart.version += 1;
        let version = self.smart.version;
        self.smart.busy = false;
        let new_id = folder.as_ref().map(|f| f.id.clone());
        if new_id != self.smart.folder {
            self.smart.status = None;
            self.smart.error = None;
            self.smart.activity = IndexActivity::default();
        }
        self.smart.folder = new_id;
        let Some(folder) = folder else { return };
        let state = self.state.clone();
        let read = cx
            .background_executor()
            .spawn(async move { read_folder(&state, &folder) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let interval = this.update(cx, |this, cx| {
                if this.smart.version != version {
                    return None;
                }
                match result {
                    Ok((status, activity)) => {
                        let changed = this.smart.status.as_ref() != Some(&status);
                        let previous_error = this.smart.error.take();
                        if changed || this.smart.activity != activity || previous_error.is_some() {
                            this.smart.status = Some(status);
                            this.smart.activity = activity;
                            if changed {
                                this.read_related(cx);
                            }
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        let message = error.to_string();
                        if this.smart.error.as_ref() != Some(&message) {
                            this.smart.error = Some(message);
                            cx.notify();
                        }
                    }
                }
                if this.smart.error.is_none()
                    && this.front_tab
                    && this.panel
                    && this.chat.tab == crate::chat::PanelTab::Info
                {
                    this.smart
                        .status
                        .as_ref()
                        .and_then(|s| poll_interval(s, &this.smart.activity))
                } else {
                    None
                }
            });
            if let Ok(Some(interval)) = interval {
                cx.background_executor().timer(interval).await;
                let _ = this.update(cx, |this, cx| {
                    if this.smart.version == version
                        && this.front_tab
                        && this.panel
                        && this.chat.tab == crate::chat::PanelTab::Info
                    {
                        this.read_smart_search(cx);
                    }
                });
            }
        })
        .detach()
    }
    pub fn open_smart_search(&mut self, cx: &mut Context<Self>) {
        if self.smart.busy {
            return;
        }
        let Some(folder) = self.folder.clone().filter(|f| f.root == self.path) else {
            return;
        };
        if self.smart.error.is_some()
            || self
                .smart
                .status
                .as_ref()
                .is_some_and(|status| status.master_enabled && status.enabled)
        {
            crate::customize::open_search(folder, self.state.clone(), cx);
            return;
        }
        if !self
            .smart
            .status
            .as_ref()
            .is_some_and(|status| status.master_enabled)
        {
            return;
        }
        self.smart.busy = true;
        self.smart.error = None;
        self.smart.version += 1;
        let version = self.smart.version;
        let state = self.state.clone();
        let update = cx.background_executor().spawn(async move {
            HostClient::launch(&state)?.act(
                Uuid::new_v4(),
                &folder.id,
                FolderAct::SmartSearchSet(true),
                Surface::MainWindow,
            )
        });
        cx.spawn(async move |this, cx| {
            let result = update.await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.version == version {
                    this.smart.busy = false;
                    this.smart.error = result.as_ref().err().map(ToString::to_string);
                    cx.notify();
                }
                if result.is_ok() {
                    changed(cx);
                }
            });
        })
        .detach();
        cx.notify()
    }
}
