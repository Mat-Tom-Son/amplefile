use super::{MENU_ENTRANCE, OutgoingOverlay, OverlayExit, appearance, menu_paint};
use gpui::{
    AnyElement, App, Div, PaintCapture, Window, canvas, deferred, div, point, prelude::*, px,
};
use gpui_component::StyledExt;
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

#[derive(Default)]
struct MenuExit {
    visible: bool,
    outgoing: Option<OutgoingOverlay>,
}

#[derive(Default)]
pub(crate) struct ComposerMotion {
    pub model: PaintCapture,
    pub context: PaintCapture,
    pub mentions: PaintCapture,
    exits: RefCell<[MenuExit; 3]>,
    field_focus: RefCell<super::Track>,
}

impl ComposerMotion {
    pub fn field_ring(
        &self,
        focused: bool,
        accent: gpui::Rgba,
        window: &Window,
    ) -> Option<AnyElement> {
        let mut track = self.field_focus.borrow_mut();
        let amount = track.sample(
            focused,
            Duration::from_millis(180),
            Instant::now(),
            !appearance::reduce_motion(),
        );
        if track.travel.is_some() {
            window.request_animation_frame();
        }
        (amount > 0.).then(|| {
            let spread = px(3. * amount);
            let ink = gpui::Rgba {
                a: 0.14 * amount,
                ..accent
            };
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    window.paint_quad(gpui::quad(
                        bounds.dilate(spread),
                        px(17.) + spread,
                        gpui::transparent_black(),
                        spread,
                        ink,
                        gpui::BorderStyle::Solid,
                    ));
                },
            )
            .absolute()
            .inset_0()
            .into_any_element()
        })
    }

    pub fn exits(&self, visible: [bool; 3], agent: bool, window: &Window) -> Vec<AnyElement> {
        let captures = [
            (&self.model, agent),
            (&self.context, true),
            (&self.mentions, false),
        ];
        let reduced = appearance::reduce_motion();
        let mut result = Vec::new();
        for ((exit, visible), (capture, right)) in self
            .exits
            .borrow_mut()
            .iter_mut()
            .zip(visible)
            .zip(captures)
        {
            let was_visible = std::mem::replace(&mut exit.visible, visible);
            if reduced || visible {
                exit.outgoing = None;
                continue;
            }
            if was_visible {
                let origin = point(if right { 1. } else { 0. }, 1.);
                exit.outgoing = capture
                    .snapshot(window)
                    .map(|paint| OutgoingOverlay::new(paint, OverlayExit::Menu { origin }));
            }
            if let Some(paint) = exit
                .outgoing
                .as_mut()
                .and_then(|effect| effect.paint(window))
            {
                result.push(deferred(paint).with_priority(1).into_any_element());
            } else {
                exit.outgoing = None;
            }
        }
        result
    }
}

pub(crate) fn composer_menu(
    surface: Div,
    capture: PaintCapture,
    right: bool,
    cx: &App,
) -> AnyElement {
    use gpui::AnimationExt;
    let surface = div().popover_style(cx).p_3().child(surface);
    if appearance::reduce_motion() {
        return surface.into_any_element();
    }
    surface
        .capture_paint(capture)
        .with_animation(
            "composer-menu-rise",
            gpui::Animation::new(MENU_ENTRANCE),
            move |surface, t| {
                let (mut transform, opacity) = menu_paint(t, true);
                if right {
                    transform.origin.x = 1.;
                }
                surface.paint_transform(transform).opacity(opacity)
            },
        )
        .into_any_element()
}

#[derive(Default)]
pub struct SendMotion {
    pub hovered: bool,
    pub pressed: bool,
    lift: super::Track,
    compress: super::Track,
    shadow: super::Track,
}

impl SendMotion {
    pub fn paint(
        &mut self,
        button: AnyElement,
        enabled: bool,
        focused: bool,
        window: &Window,
    ) -> AnyElement {
        use gpui::{BoxShadow, PaintTransform, Point, px};
        use std::time::{Duration, Instant};

        if !enabled || !window.is_window_active() {
            self.hovered = false;
            self.pressed = false;
        }
        let animate = !appearance::reduce_motion();
        let now = Instant::now();
        let duration = Duration::from_millis(160);
        let hovered = enabled && (self.hovered || focused) && !self.pressed;
        let rise = self.lift.sample(hovered, duration, now, animate);
        let scale = self.compress.sample(self.pressed, duration, now, animate);
        let shadow = self.shadow.sample(enabled, duration, now, animate);
        if self.lift.travel.is_some()
            || self.compress.travel.is_some()
            || self.shadow.travel.is_some()
        {
            window.request_animation_frame();
        }
        let button = div()
            .flex_shrink_0()
            .rounded_full()
            .opacity(0.45 + 0.55 * shadow)
            .when(
                !appearance::system_reduce_motion() && (rise != 0. || scale != 0.),
                |button| {
                    button.paint_transform(PaintTransform::new(
                        1. - 0.02 * scale,
                        point(px(0.), px(-rise)),
                        point(0.5, 0.5),
                    ))
                },
            )
            .child(button);
        if shadow == 0. {
            button.into_any_element()
        } else {
            button
                .shadow(vec![BoxShadow {
                    color: gpui::black().opacity(0.05 * shadow),
                    offset: Point {
                        x: px(0.),
                        y: px(shadow),
                    },
                    blur_radius: px(2. * shadow),
                    spread_radius: px(0.),
                }])
                .into_any_element()
        }
    }
}
