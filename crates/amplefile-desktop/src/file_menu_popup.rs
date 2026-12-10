use super::*;
use crate::menus::PopupMenu;
use amplefile_desktop::ui::MenuSurface;
use gpui::{Corner, DismissEvent, Pixels, Point, Subscription, anchored, deferred};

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
                    .snap_to_window_with_margin(MenuSurface::WINDOW_INSET)
                    .child(menu.clone()),
            )
            .with_priority(1)
        })
    }
    pub(super) fn show<T: 'static>(
        &mut self,
        position: Point<Pixels>,
        menu: Entity<PopupMenu>,
        window: &mut Window,
        cx: &mut Context<T>,
        slot: fn(&mut T) -> &mut Self,
    ) {
        let dismiss = cx.subscribe(&menu, move |this, _, _: &DismissEvent, cx| {
            *slot(this) = Self::default();
            cx.notify();
        });
        menu.read(cx).anchor_position().set(Some(position));
        menu.read(cx).focus_first(window);
        self.popup = Some((position, menu, dismiss));
        cx.notify();
    }

    pub(super) fn showing(&self, menu: &gpui::WeakEntity<PopupMenu>) -> bool {
        self.popup
            .as_ref()
            .is_some_and(|(_, current, _)| current.downgrade() == *menu)
    }
}
