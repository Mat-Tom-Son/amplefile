use super::*;
use amplefile_platform::Drive;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Drives {
    pub rows: Vec<Drive>,
    pub pending: BTreeSet<String>,
    refreshed: Option<Instant>,
    reading: bool,
}
impl FileManager {
    pub fn refresh_drives(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.agent
            || self.drives.reading
            || (!force
                && self
                    .drives
                    .refreshed
                    .is_some_and(|start| start.elapsed() < Duration::from_secs(15)))
        {
            return;
        }
        self.drives.reading = true;
        let read = cx
            .background_executor()
            .spawn(async { amplefile_platform::drives() });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                this.drives.reading = false;
                this.drives.refreshed = Some(Instant::now());
                match result {
                    Ok(drives) => this.drives.rows = drives,
                    Err(e) => this.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub fn drive_action(&mut self, drive: Drive, eject: bool, w: &Window, cx: &mut Context<Self>) {
        if !self.drives.pending.insert(drive.id.clone()) {
            return;
        }
        let id = drive.id.clone();
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            if eject {
                amplefile_host::HostClient::launch(&state)?
                    .window_action(amplefile_host::WindowAction::EjectDrive { id })
                    .map(|_| None)
            } else {
                amplefile_platform::mount_drive(&id).map(Some)
            }
        });
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = this.update_in(w, |this, w, cx| {
                this.drives.pending.remove(&drive.id);
                match result {
                    Ok(Some(path)) => this.go(path, w, cx),
                    Ok(None) => {
                        if this.special.is_none()
                            && drive
                                .mount_point
                                .as_ref()
                                .is_some_and(|p| this.path.starts_with(p))
                            && let Some(home) = env::var_os("HOME")
                        {
                            this.go(home.into(), w, cx);
                        }
                    }
                    Err(e) => this.error = Some(e.to_string()),
                }
                this.refresh_drives(true, cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}
