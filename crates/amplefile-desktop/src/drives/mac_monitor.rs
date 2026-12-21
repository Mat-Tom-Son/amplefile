//! One workspace subscription per event for all windows. AppKit tells us
//! when to refresh. The existing inventory still resolves actual volumes.
use crate::mac_notifications::observe;
use async_channel::Sender;
use gpui::{App, Subscription};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidMountNotification, NSWorkspaceDidRenameVolumeNotification,
    NSWorkspaceDidUnmountNotification, NSWorkspaceDidWakeNotification,
};
use objc2_foundation::NSNotificationCenter;

pub(super) struct Monitors {
    _observers: [Subscription; 4],
}

impl Monitors {
    pub(super) fn start(refresh: Sender<()>, _cx: &mut App) -> Self {
        Self::subscribe(NSWorkspace::sharedWorkspace().notificationCenter(), refresh)
    }

    fn subscribe(center: Retained<NSNotificationCenter>, refresh: Sender<()>) -> Self {
        // SAFETY: AppKit exports these immutable names on every supported Mac.
        let names = unsafe {
            [
                NSWorkspaceDidMountNotification,
                NSWorkspaceDidUnmountNotification,
                NSWorkspaceDidRenameVolumeNotification,
                NSWorkspaceDidWakeNotification,
            ]
        };
        Self {
            _observers: names.map(|name| observe(center.clone(), name, refresh.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_rename_unmount_and_wake_use_the_same_refresh_queue() {
        let center = NSNotificationCenter::new();
        let (send, receive) = async_channel::bounded(1);
        let monitors = Monitors::subscribe(center.clone(), send);
        // SAFETY: Use AppKit's immutable names on a private notification
        // center. The callbacks don't read the payload or contact real disks.
        unsafe {
            for name in [
                NSWorkspaceDidMountNotification,
                NSWorkspaceDidRenameVolumeNotification,
                NSWorkspaceDidUnmountNotification,
                NSWorkspaceDidWakeNotification,
            ] {
                center.postNotificationName_object(name, None);
                center.postNotificationName_object(name, None);
                assert_eq!(receive.try_recv(), Ok(()));
                assert_eq!(receive.try_recv(), Err(async_channel::TryRecvError::Empty));
            }
        }
        drop(monitors);
        assert!(receive.is_closed());
    }
}
