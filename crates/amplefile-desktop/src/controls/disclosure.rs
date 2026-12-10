//! Disclosure moves the layout while its last painted contents leave inertly.
use super::ControlFeedback;
use crate::{
    appearance::{self, theme::Color},
    motion::{self, Track},
    semantics::{Click, Description},
};
use accesskit::Role;
use amplefile_desktop::ui::tokens::{
    DISCLOSURE_CHEVRON, DISCLOSURE_HEIGHT, RADIUS_COMPACT, SPACE_6, SPACE_8,
};
use gpui::{
    AnyElement, App, ElementId, PaintCapture, PaintSnapshot, Pixels, SharedString, Window, canvas,
    div, point, prelude::*, svg,
};
use std::{cell::Cell, rc::Rc};

#[derive(IntoElement)]
pub(crate) struct Chevron {
    id: ElementId,
    open: bool,
    glyph: &'static str,
    angle: f32,
    millis: u64,
    curve: fn(f32) -> f32,
}

impl Chevron {
    pub fn catalog(id: impl Into<ElementId>, open: bool) -> Self {
        Self {
            id: id.into(),
            open,
            glyph: "chevron",
            angle: std::f32::consts::PI,
            millis: 150,
            curve: motion::ease,
        }
    }

    pub fn setup(id: impl Into<ElementId>, open: bool) -> Self {
        Self {
            glyph: "forward",
            angle: std::f32::consts::FRAC_PI_2,
            ..Self::catalog(id, open)
        }
    }
}

impl RenderOnce for Chevron {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = w.use_keyed_state(self.id, cx, |_, _| Track::default());
        let progress = state.update(cx, |state, _| {
            state.control(self.open, self.millis, self.curve, w)
        });
        svg()
            .path(self.glyph)
            .size(DISCLOSURE_CHEVRON)
            .flex_shrink_0()
            .text_color(appearance::rgb(Color::TextMuted))
            .with_transformation(gpui::Transformation::rotate(gpui::Radians(
                self.angle * progress,
            )))
    }
}

#[derive(IntoElement)]
pub(crate) struct Disclosure {
    id: ElementId,
    label: SharedString,
    open: bool,
    click: Click,
    body: Option<AnyElement>,
}

#[derive(Default)]
struct BodyMotion {
    expanded: bool,
    height: Rc<Cell<Pixels>>,
    layout: Track,
    opacity: Track,
    capture: PaintCapture,
    outgoing: Option<(PaintSnapshot, f32)>,
    prior_opacity: f32,
}

impl Disclosure {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        open: bool,
        click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            open,
            click: Rc::new(click),
            body: None,
        }
    }

    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }
}

impl RenderOnce for Disclosure {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let open = self.open;
        let id = self.id;
        let group = SharedString::from(format!("disclosure-{id}"));
        let view = w.current_view();
        let state = w.use_keyed_state(id.clone(), cx, |_, _| BodyMotion::default());
        let (height, measure, alpha, capture, outgoing) = state.update(cx, |state, _| {
            let reduced = appearance::reduce_motion();
            if reduced || open {
                state.outgoing = None;
            } else if state.expanded {
                state.outgoing = state
                    .capture
                    .snapshot(w)
                    .map(|paint| (paint, state.prior_opacity));
            }
            let height = state.layout.control(open, 180, motion::smooth, w);
            let alpha = state.opacity.control(open, 180, motion::ease_out, w);
            if height == 0. && !open {
                state.outgoing = None;
            }
            state.prior_opacity = alpha;
            state.expanded = open;
            (
                height,
                state.height.clone(),
                alpha,
                state.capture.clone(),
                state.outgoing.clone(),
            )
        });
        let click = self.click;
        let toggle = div()
            .id(id.clone())
            .group(group.clone())
            .tab_index(0)
            .flex()
            .items_center()
            .gap(SPACE_6)
            .h(DISCLOSURE_HEIGHT)
            .px(SPACE_8)
            .rounded(RADIUS_COMPACT)
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_default()
            .hover(|s| s.bg(appearance::rgb(Color::ButtonHover)))
            .transition_feedback(120, None)
            .child(
                div()
                    .id("disclosure-caret")
                    .flex()
                    .opacity(0.7)
                    .group_hover(group, |s| s.opacity(1.))
                    .map(|mut d| {
                        d.interactivity()
                            .set_style_transition(gpui::StyleTransition {
                                easing: motion::ease,
                                ..super::transition(120, None)
                            });
                        d
                    })
                    .child(Chevron {
                        millis: 180,
                        curve: motion::smooth,
                        ..Chevron::setup("disclosure-chevron", open)
                    }),
            )
            .child(self.label.clone());
        let toggle = Description::new(id.clone(), Role::Button, self.label)
            .properties(|node| node.set_expanded(open))
            .press(toggle, move |e, w, cx| click(e, w, cx));
        let measure_body = measure.clone();
        let mut content = div().id("disclosure-body").relative().overflow_hidden();
        if height < 1. {
            content = content.h(measure.get() * height);
        }
        if let Some(body) = self.body.filter(|_| open) {
            let live = div()
                .relative()
                .w_full()
                .flex_shrink_0()
                .when(!appearance::reduce_motion(), |body| {
                    body.capture_paint(capture)
                })
                .child(body)
                .child(
                    canvas(
                        move |bounds, w, _| {
                            if measure_body.replace(bounds.size.height) != bounds.size.height
                                && height < 1.
                            {
                                w.on_next_frame(move |_, cx| cx.notify(view));
                            }
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
            content = content.opacity(alpha).child(live);
        } else if let Some((paint, prior_alpha)) = outgoing {
            content = content.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), w, _| {
                        let offset = bounds.origin - paint.bounds().origin;
                        let transform = gpui::PaintTransform::new(1., offset, point(0., 0.));
                        paint.replay(
                            w,
                            transform,
                            (alpha / prior_alpha.max(f32::EPSILON)).min(1.),
                        );
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        div()
            .id(id)
            .flex()
            .flex_col()
            .items_start()
            .child(toggle)
            .child(content.w_full())
    }
}
