//! Pointer feedback for app-drawn commands. Use the resolved surface and text
//! colors so selection, striping and folder accents survive hover and press.
mod button;
mod disclosure;
mod scrollbar;
pub(crate) use button::Button;
pub(crate) use disclosure::{Chevron, Disclosure, DisclosureBody, disclosure_caret};
pub(crate) use scrollbar::scrollbar;

use crate::appearance;
use crate::appearance::theme::Color;
use amplefile_desktop::ui::motion::control_transition;
pub(crate) use amplefile_desktop::ui::motion::{CONTROL_PRESS_SCALE, FILE_MANAGER_PRESS_SCALE};
use amplefile_desktop::ui::{
    Toggle, Ui,
    tokens::{RADIUS_CONTROL, SPACE_12, TOOL_GROUP_HEIGHT},
};
use gpui::{
    Div, ElementId, Pixels, Rgba, SharedString, Stateful, StyleTransition, div, prelude::*, svg,
};
use std::time::Duration;

pub(crate) fn tooltip(label: impl Into<SharedString>, cx: &mut gpui::App) -> gpui::AnyView {
    amplefile_desktop::ui::Tooltip::view(appearance::ui(), label, cx)
}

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
        self.pointer_tint(surface).transition_feedback(110, None)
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

pub(super) fn transition(millis: u64, press: Option<f32>) -> StyleTransition {
    control_transition(appearance::reduce_motion(), millis, press)
}

pub(crate) fn focus_ring(color: impl Into<gpui::Hsla>, spread: f32) -> gpui::BoxShadow {
    gpui::BoxShadow {
        color: color.into(),
        offset: gpui::point(Pixels::ZERO, Pixels::ZERO),
        blur_radius: Pixels::ZERO,
        spread_radius: spread.into(),
    }
}

pub(crate) fn spinner(id: impl Into<ElementId>, size: f32) -> gpui::AnyElement {
    use gpui::AnimationExt;
    let glyph = svg()
        .path("spinner")
        .size(Pixels::from(size))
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

pub(crate) fn agent_composer_button(
    label: &'static str,
    running: bool,
    enabled: bool,
) -> Stateful<Div> {
    amplefile_desktop::ui::ComposerMeta::agent_command(
        appearance::ui(),
        label,
        appearance::rgb(Color::ControlSelected),
        running,
        enabled,
    )
    .transition_feedback(110, enabled.then_some(CONTROL_PRESS_SCALE))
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
        .rounded(RADIUS_CONTROL)
        .px(SPACE_12)
        .h(TOOL_GROUP_HEIGHT)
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
        let progress = switch_progress(id.into(), checked, window, cx);
        let theme = cx.theme();
        Toggle::track(
            theme.switch.into(),
            theme.primary.into(),
            theme.switch_thumb.into(),
            progress,
        )
        .id(id)
        .when(disabled, |track| track.opacity(0.6))
        .when(!disabled, |track| {
            track.on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                cx.stop_propagation();
                change(&!checked, w, cx);
            })
        })
    }
}

/// The Info switch is painted inside the row that handles activation.
#[derive(IntoElement)]
pub(crate) struct AutomationSwitch {
    pub ui: Ui,
    pub checked: bool,
}

impl RenderOnce for AutomationSwitch {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let progress = switch_progress("automation-switch".into(), self.checked, window, cx);
        let p = self.ui.palette;
        Toggle::track(p.selected, p.switch_on, p.switch_thumb, progress)
    }
}

fn switch_progress(
    id: ElementId,
    checked: bool,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> f32 {
    let motion = window.use_keyed_state(id, cx, |_, _| crate::motion::Track::default());
    motion.update(cx, |motion, _| motion.switch(checked, window))
}
