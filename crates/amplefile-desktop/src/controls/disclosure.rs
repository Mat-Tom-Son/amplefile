//! Disclosure moves the layout while its last painted contents leave inertly.
use super::ControlFeedback;
use crate::{
    appearance::{self, theme::Color},
    motion::{self, Track},
    semantics::{Click, Description},
};
use accesskit::Role;
use amplefile_desktop::ui::{
    motion::{DISCLOSURE_HOVER_MS, DISCLOSURE_MS},
    tokens::{DISCLOSURE_CHEVRON, DISCLOSURE_HEIGHT, RADIUS_COMPACT, SPACE_6, SPACE_8},
};
use gpui::{
    AnyElement, App, Div, ElementId, PaintCapture, PaintSnapshot, Pixels, SharedString, Stateful,
    Window, canvas, div, point, prelude::*, svg,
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

    pub fn chat_menu(id: impl Into<ElementId>, open: bool) -> Self {
        Self {
            glyph: "chevron-down",
            millis: DISCLOSURE_MS,
            curve: motion::smooth,
            ..Self::catalog(id, open)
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

/// The shared settings and Info caret takes its hover state from the heading.
pub(crate) fn disclosure_caret(group: SharedString, open: bool) -> Stateful<Div> {
    div()
        .id("disclosure-caret")
        .flex()
        .opacity(0.7)
        .group_hover(group, |style| style.opacity(1.))
        .transition_feedback_with(DISCLOSURE_HOVER_MS, None, motion::ease)
        .child(Chevron {
            millis: DISCLOSURE_MS,
            curve: motion::smooth,
            ..Chevron::setup("disclosure-chevron", open)
        })
}

#[derive(IntoElement)]
pub(crate) struct Disclosure {
    id: ElementId,
    label: SharedString,
    open: bool,
    click: Click,
    body: Option<AnyElement>,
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
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let open = self.open;
        let id = self.id;
        let group = SharedString::from(format!("disclosure-{id}"));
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
            .transition_feedback(DISCLOSURE_HOVER_MS, None)
            .child(disclosure_caret(group, open))
            .child(self.label.clone());
        let toggle = Description::new(id.clone(), Role::Button, self.label)
            .properties(|node| node.set_expanded(open))
            .press(toggle, move |e, w, cx| click(e, w, cx));
        div()
            .id(id.clone())
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .items_start()
            .child(toggle)
            .child(DisclosureBody::new(id, self.body.filter(|_| open)))
    }
}

/// A collapsible body measures its live contents and keeps the departing paint
/// clipped to the shrinking slot without retaining input or accessibility.
#[derive(IntoElement)]
pub(crate) struct DisclosureBody {
    id: ElementId,
    body: Option<AnyElement>,
}

impl DisclosureBody {
    pub(crate) fn new(id: impl Into<ElementId>, body: Option<AnyElement>) -> Self {
        Self {
            id: id.into(),
            body,
        }
    }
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

impl RenderOnce for DisclosureBody {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let open = self.body.is_some();
        let view = w.current_view();
        let state = w.use_keyed_state(id, cx, |_, _| BodyMotion::default());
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
            let height = state.layout.control(open, DISCLOSURE_MS, motion::smooth, w);
            let alpha = state
                .opacity
                .control(open, DISCLOSURE_MS, motion::ease_out, w);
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
        let measure_body = measure.clone();
        let mut content = div()
            .id("disclosure-slot")
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .relative()
            .overflow_hidden();
        if height < 1. {
            content = content.h(measure.get() * height);
        }
        if let Some(body) = self.body {
            let live = div()
                .flex()
                .flex_col()
                .relative()
                .w_full()
                .min_w_0()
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
        content
    }
}
