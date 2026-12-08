//! Pointer feedback for app-drawn commands. Use the resolved surface and text
//! colors so selection, striping and folder accents survive hover and press.
mod button;
pub(crate) use button::Button;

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
        let ink = appearance::rgb(0xf1f1f3);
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
    let surface = appearance::rgb(if selected { 0x46464c } else { 0x2e2e33 });
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(30.))
        .rounded_full()
        .bg(surface)
        .map(|b| {
            if enabled {
                b.filled_feedback(surface)
            } else {
                b.opacity(0.45)
            }
        })
        .child(
            svg()
                .path(glyph)
                .size(px(16.))
                .flex_shrink_0()
                .text_color(appearance::rgb(0xf1f1f3)),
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
        .filled_feedback(appearance::rgb(0x2e2e33))
        .border_1()
        .border_color(appearance::rgb(0x37373c))
        .rounded(px(7.))
        .px(px(12.))
        .h(px(32.))
        .child(label.into())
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
            s.hover(|s| s.border_color(appearance::rgb(0xaaaab4)))
        })
        .child(
            Switch::new((id, state))
                .checked(checked)
                .disabled(disabled)
                .on_click(change),
        )
}
