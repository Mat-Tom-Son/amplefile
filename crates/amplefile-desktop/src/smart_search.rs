use super::*;
use amplefile_core::{SmartSearchStatus, smart_search_status};
use amplefile_host::{FolderAct, HostClient, Surface};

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
                        Ok(s) => this.smart.status = Some(s),
                        Err(e) => this.smart.error = Some(e.to_string()),
                    }
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub fn update_smart_search(&mut self, enabled: Option<bool>, cx: &mut Context<Self>) {
        if self.smart.busy {
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.smart.version += 1;
        self.smart.busy = true;
        self.smart.error = None;
        let version = self.smart.version;
        let state = self.state.clone();
        let update = cx.background_executor().spawn(async move {
            let host = HostClient::launch(&state)?;
            let act = |a| host.act(Uuid::new_v4(), &folder.id, a, Surface::MainWindow);
            if let Some(value) = enabled {
                act(FolderAct::SmartSearchSet(value))?;
            }
            if enabled != Some(false) {
                act(FolderAct::SmartSearchRefresh)?;
            }
            smart_search_status(&state, &folder)
        });
        cx.spawn(async move |this, cx| {
            let result = update.await;
            let _ = this.update(cx, |this, cx| {
                if this.smart.version == version {
                    this.smart.busy = false;
                    match result {
                        Ok(s) => this.smart.status = Some(s),
                        Err(e) => {
                            this.smart.error = Some(e.to_string());
                        }
                    }
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify()
    }
}
