//! AppKit pauses the display link while another window completely covers
//! this one. An accessibility client can still ask for its contents. Give
//! that client the same semantic tree without raising the window.
use super::*;
use objc2_app_kit::{NSView, NSWindowOcclusionState};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, time::Duration};

fn covered(window: &Window) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::AppKit(view) = handle.as_raw() else {
        return false;
    };
    // SAFETY: GPUI owns the view while we borrow the window on the main thread.
    let view = unsafe { view.ns_view.cast::<NSView>().as_ref() };
    view.window().is_some_and(|window| {
        window.isVisible()
            && !window
                .occlusionState()
                .contains(NSWindowOcclusionState::Visible)
    })
}

impl Accessibility {
    pub(crate) fn observe_covered_window(
        &self,
        window: &mut Window,
        cx: &mut Context<FileManager>,
    ) {
        let shared = Rc::downgrade(&self.0);
        let pending = Rc::new(Cell::new(false));
        window
            .observe(&cx.entity(), cx, move |view, w, cx| {
                if w.is_window_active() || pending.get() {
                    return;
                }
                let Some(state) = shared.upgrade() else {
                    return;
                };
                let active = {
                    let state = state.borrow();
                    state.listening
                        && state
                            .target
                            .as_ref()
                            .is_some_and(|v| v.entity_id() == view.entity_id())
                };
                if !active || !covered(w) {
                    return;
                }
                // Several changes can arrive together during a restore. Coalesce
                // them and let the normal frame clock take over if revealed.
                pending.set(true);
                let pending = pending.clone();
                w.spawn(cx, async move |cx| {
                    gpui::Timer::after(Duration::from_millis(50)).await;
                    pending.set(false);
                    let _ = cx.update(|w, cx| {
                        if covered(w)
                            && window_accessibility(w).is_some_and(|s| s.borrow().listening)
                        {
                            // draw constructs the scene and publishes accessibility.
                            // Presentation still belongs to the next visible frame.
                            w.draw(cx).clear();
                        }
                    });
                })
                .detach();
            })
            .detach();
    }
}
