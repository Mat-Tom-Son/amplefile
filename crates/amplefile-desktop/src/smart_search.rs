use super::*;
use amplefile_core::{SmartSearchStatus, smart_search_status};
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
        self.smart.error = None;
        self.smart.busy = false;
        let new_id = folder.as_ref().map(|f| f.id.clone());
        if new_id != self.smart.folder {
            self.smart.status = None;
        }
        self.smart.folder = new_id;
        let Some(folder) = folder else { return };
        let state = self.state.clone();
        let read = cx
            .background_executor()
            .spawn(async move { smart_search_status(&state, &folder) });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.version == version {
                    match result {
                        Ok(s) => {this.smart.status = Some(s);this.read_related(cx);},
                        Err(e) => this.smart.error = Some(e.to_string()),
                    }
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub fn open_smart_search(&mut self, cx: &mut Context<Self>) {
        let Some(status) = self.smart.status.as_ref().filter(|s| s.master_enabled) else {
            return;
        };
        if self.smart.busy {
            return;
        }
        let Some(folder) = self.folder.clone().filter(|f| f.root == self.path) else {
            return;
        };
        if status.enabled {
            crate::customize::open_search(folder, self.state.clone(), cx);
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
