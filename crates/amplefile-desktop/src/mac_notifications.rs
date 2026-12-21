//! Subscribe on the app thread. Deliver only a coalesced signal to GPUI.
use async_channel::Sender;
use block2::RcBlock;
use gpui::Subscription;
use objc2::rc::Retained;
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};
use std::ptr::NonNull;

pub(crate) fn observe(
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

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::ns_string;

    #[test]
    fn notifications_are_coalesced_and_stop_after_unsubscribe() {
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
