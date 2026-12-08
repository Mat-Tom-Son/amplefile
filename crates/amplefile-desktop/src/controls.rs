//! Pointer feedback for app-drawn commands. Use the resolved surface and text
//! colors so selection, striping and folder accents survive hover and press.
mod button;
pub(crate) use button::Button;

use crate::appearance::theme::Color;
use crate::appearance;
use gpui::{Div, ElementId, Rgba, SharedString, Stateful, div, prelude::*, px, svg};
use gpui_component::tooltip::Tooltip;

pub(crate) trait ControlFeedback: StatefulInteractiveElement + Styled + Sized {
    fn control_feedback(self) -> Self {
        self.feedback_over(None)
    }

    fn filled_feedback(self, surface: Rgba) -> Self {
        self.bg(surface).feedback_over(Some(surface))
    }

    fn feedback_over(self, surface: Option<Rgba>) -> Self {
        let ink = crate::appearance::rgb(Color::Text);
        let tint = |a| {
            let overlay = Rgba { a, ..ink };
            surface.map_or(overlay, |base| base.blend(overlay))
        };
        self.cursor_default()
            .hover(|s| s.bg(tint(0.10)))
            .active(|s| s.bg(tint(0.19)))
    }
}
impl ControlFeedback for Stateful<Div> {}

pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    label: &'static str,
    glyph: &'static str,
    selected: bool,
    enabled: bool,
) -> Stateful<Div> {
    let surface = crate::appearance::rgb(Color::ButtonHover);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(30.))
        .rounded_full()
        .when(selected, |b| b.bg(surface))
        .map(|b| {
            if enabled && selected {
                b.filled_feedback(surface)
            } else if enabled {
                b.control_feedback()
            } else {
                b.opacity(0.45)
            }
        })
        .child(
            svg()
                .path(glyph)
                .size(px(16.))
                .flex_shrink_0()
                .text_color(crate::appearance::rgb(Color::Text)),
        )
        .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
}

pub(crate) fn text_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .filled_feedback(crate::appearance::rgb(Color::Button))
        .border_1()
        .border_color(crate::appearance::rgb(Color::Border))
        .rounded(px(7.))
        .px(px(12.))
        .h(px(32.))
        .child(label.into())
}

pub(crate) fn scrollbar(
    handle: &(impl gpui_component::scroll::ScrollbarHandle + Clone),
) -> gpui_component::scroll::Scrollbar {
    gpui_component::scroll::Scrollbar::vertical(handle)
        .scrollbar_show(gpui_component::scroll::ScrollbarShow::Hover)
}
/// The switch keeps the kit's activation behavior. Under Reduce Motion each
/// checked state has its own persistent thumb, so it is painted at rest.
pub(crate) fn toggle_switch(
    id: &'static str,
    checked: bool,
    disabled: bool,
    change: impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    use gpui_component::{Disableable, switch::Switch};
    let state = if appearance::reduce_motion() {
        1 + usize::from(checked)
    } else {
        0
    };
    div()
        .id(id)
        .rounded_full()
        .border_1()
        .border_color(gpui::transparent_black())
        .when(!disabled, |s| {
            s.hover(|s| s.border_color(crate::appearance::rgb(Color::TextMuted)))
        })
        .child(
            Switch::new((id, state))
                .checked(checked)
                .disabled(disabled)
                .on_click(change),
        )
}
