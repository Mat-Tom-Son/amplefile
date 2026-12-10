//! The interactive app holds a shared profile lock for the life of its process.
//! Unix releases it on crash. The Engine takes an exclusive lock to retire so
//! that a replacement desktop either reattaches to work or starts a fresh host.
use super::{Server, private_directory, state_directory};
use amplefile_core::RecoverPoison;
use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, Weak, atomic::Ordering},
    thread,
    time::Duration,
};

static DESKTOP: OnceLock<(PathBuf, File)> = OnceLock::new();

fn open_lock(root: &Path, create: bool) -> crate::HostResult<File> {
    let state = state_directory(root)?;
    if create {
        private_directory(&state)?;
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(state.join("desktop.lock"))
        .map_err(Into::into)
}

/// Acquired once by the primary interactive process, before its first window.
/// CLI and directly launched standalone Engines have independent lifetimes.
pub fn own_desktop_session(root: &Path) -> crate::HostResult<()> {
    let root = root.canonicalize()?;
    let file = open_lock(&root, true)?;
    file.lock_shared()?;
    DESKTOP
        .set((root, file))
        .map_err(|_| io::Error::other("The desktop session is already open."))
        .map_err(Into::into)
}

pub(super) fn owns(root: &Path) -> bool {
    DESKTOP.get().is_some_and(|(profile, _)| profile == root)
}

pub(super) fn monitor_lock(root: &Path) -> crate::HostResult<Arc<File>> {
    open_lock(root, false).map(Arc::new)
}

#[derive(Default)]
pub(super) struct Background {
    retained: Mutex<bool>,
    changed: Condvar,
}
impl Background {
    pub(super) fn retained(&self) -> bool {
        *self.retained.lock().recover_poison()
    }

    pub(super) fn set(&self, retained: bool) {
        *self.retained.lock().recover_poison() = retained;
        self.changed.notify_all();
    }
}

pub(super) fn watch(owner: Weak<Server>, lease: &File) -> crate::HostResult<()> {
    loop {
        match lease.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                let Some(server) = owner.upgrade() else {
                    return Ok(());
                };
                server.desktop_detached.store(false, Ordering::Release);
                drop(server);
                // No polling or wakeups while any interactive owner is alive.
                lease.lock()?;
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let Some(server) = owner.upgrade() else {
            return Ok(());
        };
        if server.quitting.load(Ordering::Acquire) {
            return Ok(());
        }
        if !server.desktop_detached.swap(true, Ordering::AcqRel) {
            // Suggestions serve live readers only. Worker results and title
            // generation remain owned by their accepted turn.
            if let Ok(mut suggestions) = server.suggestions.lock() {
                suggestions.close_readers();
            }
        }
        let background = Arc::clone(&server.desktop_background);
        let retained = background.retained.lock().recover_poison();
        if *retained {
            lease.unlock()?;
            drop(server);
            // A later desktop takes the shared lease and wakes us. The
            // background Engine itself needs no polling or extra process.
            let _retained = background
                .changed
                .wait_while(retained, |v| *v)
                .recover_poison();
            continue;
        }
        drop(retained);
        if server.engine.retire_if_idle() {
            server.request_quit();
            // The serve loop holds this same open file through teardown.
            return Ok(());
        }
        lease.unlock()?;
        drop(server);
        // Only a crashed desktop with outstanding work reaches this path.
        // Give a reopening desktop access while that work drains.
        thread::sleep(Duration::from_millis(150));
    }
}
