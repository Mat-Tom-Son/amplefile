use super::{Download, enrolled, on_read_only_volume};
use std::{
    ffi::{CString, c_char, c_void},
    os::unix::ffi::OsStrExt,
    ptr::NonNull,
};

unsafe extern "C" {
    fn af_update_prepare(path: *const c_char) -> *mut c_void;
    fn af_update_state(handle: *mut c_void) -> i32;
    fn af_update_relaunch(handle: *mut c_void) -> bool;
    fn af_update_release(handle: *mut c_void);
}

/// Main-thread ownership keeps AppKit calls serialized. The private files
/// live at least as long as Squirrel's asynchronous reads.
pub struct Installation {
    handle: NonNull<c_void>,
    download: Download,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InstallationState {
    Preparing,
    Ready,
    Failed,
    Relaunching,
}

impl Installation {
    pub fn prepare(download: Download) -> Option<Self> {
        if !enrolled() {
            return None;
        }
        // The volume may have changed since the offer. Fail before
        // creating the one-shot request or invoking the installer.
        let executable = std::env::current_exe().ok()?;
        if on_read_only_volume(&executable).ok()? {
            return None;
        }
        let request = download
            .prepare_request(amplefile_core::identity::VERSION)
            .ok()?;
        let path = CString::new(request.as_os_str().as_bytes()).ok()?;
        // SAFETY: The bridge copies the path synchronously and rejects all
        // calls off the main thread. A non-null handle transfers ownership.
        let handle = NonNull::new(unsafe { af_update_prepare(path.as_ptr()) })?;
        Some(Self { handle, download })
    }

    pub fn version(&self) -> &str {
        self.download.version()
    }

    pub fn state(&self) -> InstallationState {
        // SAFETY: This main-thread handle stays retained until Drop.
        match unsafe { af_update_state(self.handle.as_ptr()) } {
            0 => InstallationState::Preparing,
            1 => InstallationState::Ready,
            3 => InstallationState::Relaunching,
            _ => InstallationState::Failed,
        }
    }

    pub fn relaunch(&self) -> bool {
        // SAFETY: The bridge consumes the ready state once, not the handle.
        unsafe { af_update_relaunch(self.handle.as_ptr()) }
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        // SAFETY: Exactly balances the retained handle from af_update_prepare.
        unsafe { af_update_release(self.handle.as_ptr()) }
    }
}
