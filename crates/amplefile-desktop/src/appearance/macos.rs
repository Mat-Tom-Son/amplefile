//! Sample AppKit before the first paint. Notifications may arrive during an
//! AppKit callback, so coalesce them and let GPUI refresh on its next turn.
use super::Device;
use crate::mac_notifications::observe;
use gpui::App;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSColor, NSColorSpace, NSSystemColorsDidChangeNotification, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::NSNotificationCenter;

pub(super) fn current() -> Device {
    let Some(_main) = MainThreadMarker::new() else {
        return Device::default();
    };
    let workspace = NSWorkspace::sharedWorkspace();
    let accent = NSColor::controlAccentColor()
        .colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
        .map(|color| {
            let byte = |value: f64| (value.clamp(0., 1.) * 255.).round() as u32;
            byte(color.redComponent()) << 16
                | byte(color.greenComponent()) << 8
                | byte(color.blueComponent())
        });
    Device {
        accent,
        contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
        motion: workspace.accessibilityDisplayShouldReduceMotion(),
        opaque: workspace.accessibilityDisplayShouldReduceTransparency(),
        // GPUI reports the appearance of the active window.
        prefers_light: None,
    }
}

pub(super) fn watch(cx: &mut App) {
    let (send, receive) = async_channel::bounded(1);
    // SAFETY: AppKit exports these immutable names on every supported Mac.
    let (display, colors) = unsafe {
        (
            NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            NSSystemColorsDidChangeNotification,
        )
    };
    let mut observers = Some([
        observe(
            NSWorkspace::sharedWorkspace().notificationCenter(),
            display,
            send.clone(),
        ),
        observe(NSNotificationCenter::defaultCenter(), colors, send),
    ]);
    cx.on_app_quit(move |_| {
        drop(observers.take());
        std::future::ready(())
    })
    .detach();
    cx.spawn(async move |cx| {
        while receive.recv().await.is_ok() {
            if cx.update(super::refresh_device).is_err() {
                break;
            }
        }
    })
    .detach();
}
