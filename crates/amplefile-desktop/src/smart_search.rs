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
        let folder = self.nav.folder.clone();
        if self.search.smart.folder.as_deref() == folder.as_ref().map(|f| f.id.as_str())
            && self.search.smart.busy
        {
            return;
        }
        self.search.smart.version += 1;
        let version = self.search.smart.version;
        self.search.smart.busy = false;
        let new_id = folder.as_ref().map(|f| f.id.clone());
        if new_id != self.search.smart.folder {
            self.search.smart.status = None;
            self.search.smart.error = None;
            self.search.smart.activity = IndexActivity::default();
        }
        self.search.smart.folder = new_id;
        let Some(folder) = folder else { return };
        let state = self.state.clone();
        let read = cx
            .background_executor()
            .spawn(async move { read_folder(&state, &folder) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let interval = this.update(cx, |this, cx| {
                if this.search.smart.version != version {
                    return None;
                }
                match result {
                    Ok((status, activity)) => {
                        let changed = this.search.smart.status.as_ref() != Some(&status);
                        let previous_error = this.search.smart.error.take();
                        if changed
                            || this.search.smart.activity != activity
                            || previous_error.is_some()
                        {
                            this.search.smart.status = Some(status);
                            this.search.smart.activity = activity;
                            if changed {
                                this.read_related(cx);
                            }
                            cx.notify();
                        }
                    }
                    Err(error) => {
                        let message = error.to_string();
                        if this.search.smart.error.as_ref() != Some(&message) {
                            this.search.smart.error = Some(message);
                            cx.notify();
                        }
                    }
                }
                if this.search.smart.error.is_none()
                    && this.nav.front_tab
                    && this.inspector.visible
                    && this.chat.tab == crate::chat::PanelTab::Info
                {
                    this.search
                        .smart
                        .status
                        .as_ref()
                        .and_then(|s| poll_interval(s, &this.search.smart.activity))
                } else {
                    None
                }
            });
            if let Ok(Some(interval)) = interval {
                cx.background_executor().timer(interval).await;
                let _ = this.update(cx, |this, cx| {
                    if this.search.smart.version == version
                        && this.nav.front_tab
                        && this.inspector.visible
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
        if self.search.smart.busy {
            return;
        }
        let Some(folder) = self.nav.folder.clone().filter(|f| f.root == self.nav.path) else {
            return;
        };
        if self.search.smart.error.is_some()
            || self
                .search
                .smart
                .status
                .as_ref()
                .is_some_and(|status| status.master_enabled && status.enabled)
        {
            crate::customize::open_search(folder, self.state.clone(), cx);
            return;
        }
        if !self
            .search
            .smart
            .status
            .as_ref()
            .is_some_and(|status| status.master_enabled)
        {
            return;
        }
        self.search.smart.busy = true;
        self.search.smart.error = None;
        self.search.smart.version += 1;
        let version = self.search.smart.version;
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
                if this.search.smart.version == version {
                    this.search.smart.busy = false;
                    this.search.smart.error = result.as_ref().err().map(ToString::to_string);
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
