use super::*;
use gpui::{Corner, DismissEvent, Pixels, Point, Subscription, anchored, deferred};
use gpui_component::menu::PopupMenu;

#[derive(Default)]
pub(super) struct FileMenuPopup {
    popup: Option<(Point<Pixels>, Entity<PopupMenu>, Subscription)>,
    pub(super) pending: Option<gpui::Task<()>>,
}

impl FileMenuPopup {
    pub fn render(&self) -> Option<impl IntoElement + use<>> {
        self.popup.as_ref().map(|(position, menu, _)| {
            deferred(
                anchored()
                    .position(*position)
                    .anchor(Corner::TopLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu.clone()),
            )
            .with_priority(1)
        })
    }
    pub(super) fn show(
        &mut self,
        position: Point<Pixels>,
        menu: Entity<PopupMenu>,
        window: &mut Window,
        cx: &mut Context<FileManager>,
        slot: fn(&mut FileManager) -> &mut Self,
    ) {
        let dismiss = cx.subscribe(&menu, move |this, _, _: &DismissEvent, cx| {
            *slot(this) = Self::default();
            cx.notify();
        });
        menu.focus_handle(cx).focus(window);
        self.popup = Some((position, menu, dismiss));
        cx.notify();
    }

    pub(super) fn showing(&self, menu: &gpui::WeakEntity<PopupMenu>) -> bool {
        self.popup
            .as_ref()
            .is_some_and(|(_, current, _)| current.downgrade() == *menu)
    }
}
