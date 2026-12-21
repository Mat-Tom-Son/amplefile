//! Sample AppKit before the first paint. Notifications may arrive during an
//! AppKit callback, so coalesce them and let GPUI refresh on its next turn.
use super::Device;
use async_channel::Sender;
use block2::RcBlock;
use gpui::{App, Subscription};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSColor, NSColorSpace, NSSystemColorsDidChangeNotification, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};
use std::ptr::NonNull;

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

fn observe(
    center: Retained<NSNotificationCenter>,
    name: &NSNotificationName,
    changed: Sender<()>,
) -> Subscription {
    let notify = RcBlock::new(move |_: NonNull<NSNotification>| {
        let _ = changed.try_send(());
    });
    // SAFETY: The callback captures only a thread-safe sender and touches
    // neither the notification object nor AppKit on the posting thread.
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &notify)
    };
    Subscription::new(move || {
        // SAFETY: This is the token returned by this center, removed once.
        unsafe { center.removeObserver((*token).as_ref()) }
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::ns_string;

    #[test]
    fn display_notifications_are_coalesced_and_stop_after_unsubscribe() {
        let center = NSNotificationCenter::new();
        let name = ns_string!("AmpleFileDisplayTest");
        let (send, receive) = async_channel::bounded(1);
        let observer = observe(center.clone(), name, send);
        // SAFETY: Private test center, static notification name, no payload.
        let post = || unsafe { center.postNotificationName_object(name, None) };
        post();
        post();
        assert_eq!(receive.try_recv(), Ok(()));
        assert_eq!(receive.try_recv(), Err(async_channel::TryRecvError::Empty));
        post();
        assert_eq!(receive.try_recv(), Ok(()));
        drop(observer);
        post();
        assert!(receive.try_recv().is_err());
    }
}
