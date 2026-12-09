//! Controlled model and Context popovers share placement and paint lifetime.
use super::{MenuEntrance, OutgoingOverlay, OverlayExit, appearance};
use crate::controls::Button;
use gpui::{
    AnyElement, App, Bounds, Corner, ElementId, FocusHandle, PaintCapture, Pixels, Window, canvas,
    deferred, div, point, prelude::*, px,
};
use gpui_component::{StyledExt, popover::Popover};
use std::{cell::Cell, rc::Rc};

type OpenChange = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct MotionPopover {
    id: ElementId,
    open: bool,
    trigger: Button,
    focus: Option<FocusHandle>,
    change: OpenChange,
    content: Option<AnyElement>,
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
            panel: None,
            right: false,
            gap: px(6.),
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
                popover.child(
                    div()
                        .id("motion-popover-surface")
                        .popover_style(cx)
                        .p_3()
                        .max_h((available - gap - px(8.)).max(px(36.)))
                        .overflow_y_scroll()
                        .paint_transform(transform)
                        .opacity(opacity)
                        .when(!reduced, |surface| surface.capture_paint(capture))
                        .child(content),
                )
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
