//! Pointer feedback for app-drawn commands. Use the resolved surface and text
//! colors so selection, striping and folder accents survive hover and press.
mod button;
mod scrollbar;
pub(crate) use button::Button;
pub(crate) use scrollbar::scrollbar;

use crate::appearance;
use crate::appearance::theme::Color;
use gpui::{
    Div, ElementId, PressTransition, Rgba, SharedString, Stateful, StyleTransition, div,
    prelude::*, px, svg,
};
use gpui_component::tooltip::Tooltip;
use std::time::Duration;

pub(crate) trait ControlFeedback: StatefulInteractiveElement + Styled + Sized {
    fn control_feedback(self) -> Self {
        self.feedback_over(None)
    }

    fn filled_feedback(self, surface: Rgba) -> Self {
        self.feedback_over(Some(surface))
    }

    fn press_feedback(self) -> Self {
        self.transition_feedback(110, true)
    }

    fn transition_feedback(mut self, millis: u64, press: bool) -> Self {
        self.interactivity()
            .set_style_transition(transition(millis, press));
        self
    }

    fn feedback_over(self, surface: Option<Rgba>) -> Self {
        self.feedback_with_timing(surface, false)
    }

    fn feedback_with_timing(mut self, surface: Option<Rgba>, immediate: bool) -> Self {
        let mut style_transition = transition(110, false);
        style_transition.reduced |= immediate;
        self.interactivity().set_style_transition(style_transition);
        if let Some(surface) = surface {
            self = self.bg(surface);
        }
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

pub(super) fn transition(millis: u64, press: bool) -> StyleTransition {
    StyleTransition {
        duration: Duration::from_millis(millis),
        easing: crate::motion::ease_out,
        press: press.then_some(PressTransition {
            scale: 0.96,
            down: Duration::from_millis(70),
            up: Duration::from_millis(160),
            easing: crate::motion::smooth,
        }),
        reduced: appearance::reduce_motion(),
    }
}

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
                b.filled_feedback(surface).press_feedback()
            } else if enabled {
                b.control_feedback().press_feedback()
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
        .press_feedback()
        .border_1()
        .border_color(crate::appearance::rgb(Color::Border))
        .rounded(px(7.))
        .px(px(12.))
        .h(px(32.))
        .child(label.into())
}

pub(crate) fn toggle_switch(
    id: &'static str,
    checked: bool,
    disabled: bool,
    change: impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    ToggleSwitch {
        id,
        checked,
        disabled,
        change: Box::new(change),
    }
}

type ToggleChange = Box<dyn Fn(&bool, &mut gpui::Window, &mut gpui::App)>;

#[derive(IntoElement)]
struct ToggleSwitch {
    id: &'static str,
    checked: bool,
    disabled: bool,
    change: ToggleChange,
}

impl RenderOnce for ToggleSwitch {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        use gpui_component::ActiveTheme;
        let Self {
            id,
            checked,
            disabled,
            change,
        } = self;
        let motion = window.use_keyed_state(id, cx, |_, _| crate::motion::Track::default());
        let offset = motion.update(cx, |motion, _| motion.switch(checked, window));
        let theme = cx.theme();
        let mut track = div()
            .id(id)
            .relative()
            .w(px(34.))
            .h(px(20.))
            .rounded_full()
            .bg(if checked { theme.primary } else { theme.switch })
            .when(disabled, |track| track.opacity(0.6))
            .when(!disabled, |track| {
                track.on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    change(&!checked, w, cx);
                })
            })
            .child(
                div()
                    .absolute()
                    .left(px(2.))
                    .top(px(2.))
                    .size(px(16.))
                    .rounded_full()
                    .shadow_sm()
                    .bg(theme.switch_thumb)
                    .paint_transform(gpui::PaintTransform::new(
                        1.,
                        gpui::point(px(14. * offset), px(0.)),
                        gpui::point(0., 0.),
                    )),
            );
        track.interactivity().set_style_transition(StyleTransition {
            easing: crate::motion::ease,
            ..transition(200, false)
        });
        track
    }
}
