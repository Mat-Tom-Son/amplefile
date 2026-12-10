//! Controlled model and Context popovers share placement and paint lifetime.
use super::{MenuEntrance, OutgoingOverlay, OverlayExit, appearance};
use crate::controls::Button;
use crate::semantics::Description;
use amplefile_desktop::ui::{PopoverSurface, tokens::SPACE_6};
use gpui::{
    AnyElement, App, Bounds, Corner, ElementId, FocusHandle, PaintCapture, Pixels, Window, canvas,
    deferred, div, point, prelude::*, px,
};
use gpui_component::popover::Popover;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

type OpenChange = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct MotionPopover {
    id: ElementId,
    open: bool,
    trigger: Button,
    focus: Option<FocusHandle>,
    change: OpenChange,
    content: Option<AnyElement>,
    description: Option<Description>,
    panel: Option<Bounds<Pixels>>,
    right: bool,
    gap: Pixels,
    replaced: bool,
}

#[derive(Default)]
struct State {
    trigger: Rc<Cell<Bounds<Pixels>>>,
    entrance: Option<MenuEntrance>,
    paint: PaintCapture,
    outgoing: Option<OutgoingOverlay>,
    origin: gpui::Point<f32>,
}

impl MotionPopover {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        open: bool,
        trigger: Button,
        change: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            open,
            trigger,
            focus: None,
            change: Rc::new(change),
            content: None,
            description: None,
            panel: None,
            right: false,
            gap: SPACE_6,
            replaced: false,
        }
    }

    pub(crate) fn composer(mut self, panel: Bounds<Pixels>, right: bool, gap: Pixels) -> Self {
        self.panel = Some(panel);
        self.right = right;
        self.gap = gap;
        self
    }

    pub(crate) fn align_right(mut self) -> Self {
        self.right = true;
        self
    }

    pub(crate) fn replaced_by_menu(mut self, replaced: bool) -> Self {
        self.replaced = replaced;
        self
    }

    pub(crate) fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub(crate) fn child(mut self, child: impl IntoElement) -> Self {
        self.content = Some(child.into_any_element());
        self
    }

    pub(crate) fn describe(mut self, description: Description) -> Self {
        self.description = Some(description);
        self
    }
}

impl RenderOnce for MotionPopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = window.use_keyed_state(self.id.clone(), cx, |_, _| State::default());
        let view = window.current_view();
        let reduced = appearance::reduce_motion();
        let limits = self
            .panel
            .filter(|bounds| bounds.size.height > px(0.))
            .unwrap_or(Bounds {
                origin: point(px(0.), px(0.)),
                size: window.viewport_size(),
            });
        let (anchor, above, bounds, transform, opacity, capture, exit, trigger) =
            motion.update(cx, |s, _| {
                let bounds = s.trigger.get();
                let above = self.panel.is_some()
                    && bounds.top() - limits.top() >= limits.bottom() - bounds.bottom();
                let anchor = match (self.right, above) {
                    (false, false) => Corner::TopLeft,
                    (true, false) => Corner::TopRight,
                    (false, true) => Corner::BottomLeft,
                    (true, true) => Corner::BottomRight,
                };
                let origin = point(f32::from(self.right), f32::from(above));
                let (transform, opacity) = if self.open {
                    if s.entrance.is_none() {
                        s.paint = PaintCapture::default();
                        s.entrance = Some(MenuEntrance::new());
                    }
                    s.outgoing = None;
                    s.origin = origin;
                    s.entrance
                        .get_or_insert_with(MenuEntrance::new)
                        .sample_at(window, origin)
                } else {
                    if self.replaced {
                        s.outgoing = None;
                    }
                    if s.entrance.take().is_some() && !reduced && !self.replaced {
                        s.outgoing = s.paint.snapshot(window).map(|paint| {
                            OutgoingOverlay::new(paint, OverlayExit::Menu { origin: s.origin })
                        });
                    }
                    (
                        gpui::PaintTransform::new(1., Default::default(), origin),
                        1.,
                    )
                };
                let exit = s.outgoing.as_mut().and_then(|exit| exit.paint(window));
                if exit.is_none() {
                    s.outgoing = None;
                }
                (
                    anchor,
                    above,
                    bounds,
                    transform,
                    opacity,
                    s.paint.clone(),
                    exit,
                    s.trigger.clone(),
                )
            });
        let available = if above {
            bounds.top() - limits.top()
        } else {
            limits.bottom() - bounds.bottom()
        };
        let gap = self.gap;
        let change = self.change;
        let open = self.open;
        let popover = Popover::new(self.id)
            .anchor(anchor)
            .open(self.open)
            .trigger(self.trigger)
            .appearance(false)
            .map(|popover| {
                // Bottom anchoring places the panel beside the trigger's
                // upper edge. Top anchoring needs the trigger height before
                // adding the gap to its lower edge.
                if above {
                    popover.bottom(gap)
                } else {
                    popover.top(bounds.size.height + gap)
                }
            })
            .on_open_change(move |open, w, cx| change(open, w, cx))
            .when_some(self.focus, |popover, focus| popover.track_focus(&focus))
            .when_some(self.content, |popover, content| {
                let surface = PopoverSurface::frame(div(), appearance::ui(), available - gap)
                    .id("motion-popover-surface")
                    .overflow_y_scroll()
                    .paint_transform(transform)
                    .opacity(opacity)
                    .when(!reduced, |surface| surface.capture_paint(capture))
                    .child(content);
                popover.child(match self.description {
                    Some(description) => description.wrap(surface).into_any_element(),
                    None => surface.into_any_element(),
                })
            });
        div()
            .relative()
            .child(popover)
            .child(
                canvas(
                    move |bounds, w, _| {
                        if trigger.replace(bounds) != bounds && open {
                            w.on_next_frame(move |_, cx| cx.notify(view));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .children(exit.map(|exit| deferred(exit).with_priority(1)))
    }
}

/// The Tour and Customize keep their catalogs within the enclosing card.
#[derive(IntoElement)]
pub(crate) struct InlineCatalog {
    id: &'static str,
    contents: Option<gpui::Div>,
}

impl InlineCatalog {
    pub(crate) fn new(id: &'static str, contents: Option<gpui::Div>) -> Self {
        Self { id, contents }
    }
}

impl RenderOnce for InlineCatalog {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = window.use_keyed_state(self.id, cx, |_, _| State::default());
        let reduced = appearance::reduce_motion();
        let open = self.contents.is_some();
        let content = motion.update(cx, |state, _| {
            if let Some(surface) = self.contents {
                state.outgoing = None;
                let (transform, opacity) = state
                    .entrance
                    .get_or_insert_with(MenuEntrance::new)
                    .sample(window);
                return Some(
                    surface
                        .paint_transform(transform)
                        .opacity(opacity)
                        .when(!reduced, |surface| {
                            surface.capture_paint(state.paint.clone())
                        })
                        .into_any_element(),
                );
            }
            if state.entrance.take().is_some() && !reduced {
                state.outgoing = state.paint.snapshot(window).map(|paint| {
                    OutgoingOverlay::new(
                        paint,
                        OverlayExit::Menu {
                            origin: point(0., 0.),
                        },
                    )
                });
            }
            let exit = state.outgoing.as_mut().and_then(|exit| exit.paint(window));
            if exit.is_none() {
                state.outgoing = None;
            }
            exit.map(|paint| deferred(paint).with_priority(1).into_any_element())
        });
        div()
            .relative()
            .when(!open, |host| host.absolute().inset_0())
            .children(content)
    }
}

#[derive(Default)]
struct MentionExit {
    visible: bool,
    outgoing: Option<OutgoingOverlay>,
}

#[derive(Default)]
pub(crate) struct ComposerMotion {
    pub mentions: PaintCapture,
    mention: RefCell<MentionExit>,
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

    pub fn mention_exit(&self, visible: bool, window: &Window) -> Option<AnyElement> {
        let mut exit = self.mention.borrow_mut();
        let was_visible = std::mem::replace(&mut exit.visible, visible);
        if appearance::reduce_motion() || visible {
            exit.outgoing = None;
            return None;
        }
        if was_visible {
            exit.outgoing = self.mentions.snapshot(window).map(|paint| {
                OutgoingOverlay::new(
                    paint,
                    OverlayExit::Menu {
                        origin: point(0., 1.),
                    },
                )
            });
        }
        let painted = exit
            .outgoing
            .as_mut()
            .and_then(|effect| effect.paint(window));
        if painted.is_none() {
            exit.outgoing = None;
        }
        painted.map(|paint| deferred(paint).with_priority(1).into_any_element())
    }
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
