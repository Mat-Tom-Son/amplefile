//! Pointer feedback for app-drawn commands. Use the resolved surface and text
//! colors so selection, striping and folder accents survive hover and press.
mod button;
mod disclosure;
mod scrollbar;
pub(crate) use button::Button;
pub(crate) use disclosure::{Chevron, Disclosure};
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

    fn file_manager_feedback(self, surface: Option<Rgba>) -> Self {
        self.pointer_tint(surface)
            .transition_feedback(110, Some(FILE_MANAGER_PRESS_SCALE))
    }

    fn transition_feedback(self, millis: u64, press: Option<f32>) -> Self {
        self.transition_feedback_with(millis, press, crate::motion::ease_out)
    }

    fn transition_feedback_with(
        mut self,
        millis: u64,
        press: Option<f32>,
        easing: fn(f32) -> f32,
    ) -> Self {
        self.interactivity().set_style_transition(StyleTransition {
            easing,
            ..transition(millis, press)
        });
        self
    }

    fn feedback_over(self, surface: Option<Rgba>) -> Self {
        self.feedback_with_timing(surface, false)
    }

    fn feedback_with_timing(mut self, surface: Option<Rgba>, immediate: bool) -> Self {
        let mut style_transition = transition(110, None);
        style_transition.reduced |= immediate;
        self.interactivity().set_style_transition(style_transition);
        self.pointer_tint(surface)
    }

    fn pointer_tint(mut self, surface: Option<Rgba>) -> Self {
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

pub(crate) const FILE_MANAGER_PRESS_SCALE: f32 = 0.95;
pub(crate) const CONTROL_PRESS_SCALE: f32 = 0.96;

pub(super) fn transition(millis: u64, press: Option<f32>) -> StyleTransition {
    StyleTransition {
        duration: Duration::from_millis(millis),
        easing: crate::motion::ease_out,
        press: press.map(|scale| PressTransition {
            scale,
            down: Duration::from_millis(70),
            up: Duration::from_millis(160),
            easing: crate::motion::smooth,
        }),
        reduced: appearance::reduce_motion(),
    }
}

pub(crate) fn focus_ring(color: impl Into<gpui::Hsla>, spread: f32) -> gpui::BoxShadow {
    gpui::BoxShadow {
        color: color.into(),
        offset: gpui::point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
    }
}

pub(crate) fn spinner(id: impl Into<ElementId>, size: f32) -> gpui::AnyElement {
    use gpui::AnimationExt;
    let glyph = svg()
        .path("refresh")
        .size(px(size))
        .flex_shrink_0()
        .text_color(appearance::rgb(Color::TextMuted));
    if appearance::reduce_motion() {
        glyph.into_any_element()
    } else {
        glyph
            .with_animation(
                id,
                gpui::Animation::new(Duration::from_millis(900)).repeat(),
                |glyph, fraction| {
                    glyph.with_transformation(gpui::Transformation::rotate(gpui::Radians(
                        std::f32::consts::TAU * fraction,
                    )))
                },
            )
            .into_any_element()
    }
}

pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    label: &'static str,
    glyph: &'static str,
    selected: bool,
    enabled: bool,
    press: Option<f32>,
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
            if enabled {
                b.pointer_tint(selected.then_some(surface))
            } else {
                b.opacity(0.45)
            }
        })
        .transition_feedback(110, press.filter(|_| enabled))
        .child(
            svg()
                .path(glyph)
                .size(px(16.))
                .flex_shrink_0()
                .text_color(crate::appearance::rgb(Color::Text)),
        )
        .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
}

pub(crate) fn agent_composer_button(
    label: &'static str,
    running: bool,
    enabled: bool,
) -> Stateful<Div> {
    let accent = appearance::accent_roles();
    div()
        .id("send-stop")
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_full()
        .text_color(if enabled {
            gpui::rgb(accent.on_solid)
        } else {
            appearance::rgb(Color::TextMuted)
        })
        .bg(if enabled {
            gpui::rgb(accent.solid)
        } else {
            appearance::rgb(Color::ControlSelected)
        })
        .when(enabled, |button| {
            button
                .cursor_default()
                .hover(move |mut style| {
                    style.paint_brightness = Some(if running { 1.08 } else { 1.06 });
                    style
                })
                .when(!running, |button| {
                    button.active(|mut style| {
                        style.paint_brightness = Some(0.92);
                        style
                    })
                })
        })
        .transition_feedback(110, enabled.then_some(CONTROL_PRESS_SCALE))
        .child(
            svg()
                .path(if running { "stop" } else { "send" })
                .size(px(if running { 10. } else { 14. })),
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
        .file_manager_feedback(Some(crate::appearance::rgb(Color::Button)))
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
            ..transition(200, None)
        });
        track
    }
}
