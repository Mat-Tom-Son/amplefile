// Modified by AmpleFile. See PATCHES.md.
use crate::platform::PlatformFrameClock;
use cocoa::base::id;
use core_foundation_sys::runloop::kCFRunLoopCommonModes;
use objc::{class, msg_send, rc::StrongPtr, runtime::BOOL, sel, sel_impl};
use std::cell::Cell;

/// The view supplies a main-thread CADisplayLink on macOS 14 and later.
/// It follows the view across displays. A hidden window or a synchronous
/// AppKit repaint can suspend the clock even when GPUI has pending work.
pub(crate) struct DisplayLink {
    link: StrongPtr,
    visible: Cell<bool>,
    running: Cell<bool>,
}

impl DisplayLink {
    /// The view must be a live GPUIView attached to its window, on the main thread.
    pub(super) unsafe fn new(view: id) -> Self {
        unsafe {
            let link: id =
                msg_send![view, displayLinkWithTarget: view selector: sel!(gpuiDisplayTick:)];
            let link = StrongPtr::retain(link);
            let run_loop: id = msg_send![class!(NSRunLoop), mainRunLoop];
            let _: () = msg_send![*link, setPaused: true as BOOL];
            let _: () =
                msg_send![*link, addToRunLoop: run_loop forMode: kCFRunLoopCommonModes as id];
            Self {
                link,
                visible: Cell::new(false),
                running: Cell::new(false),
            }
        }
    }

    pub(super) fn set_visible(&self, visible: bool) {
        self.visible.set(visible);
        // Always give a revealed window a frame for work queued while hidden.
        self.set_running(visible);
    }

    fn set_running(&self, running: bool) {
        if self.running.replace(running) != running {
            unsafe {
                let _: () = msg_send![*self.link, setPaused: !running as BOOL];
            }
        }
    }
}

impl PlatformFrameClock for DisplayLink {
    fn request_frame(&self) {
        self.set_running(self.visible.get());
    }

    fn pause(&self) {
        self.set_running(false);
    }
}

impl Drop for DisplayLink {
    fn drop(&mut self) {
        // Detach the link from all run loop modes and release its view target.
        unsafe {
            let _: () = msg_send![*self.link, invalidate];
        }
    }
}
