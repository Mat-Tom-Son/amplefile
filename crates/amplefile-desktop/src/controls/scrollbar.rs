//! Scrollable panes share a vertical overlay scrollbar. Its track
//! handles pointer input while the scroll handle keeps ownership of scrolling.
use crate::appearance::{self, theme};
use amplefile_desktop::ui::tokens::{
    SCROLLBAR_INSET, SCROLLBAR_MIN_THUMB, SCROLLBAR_NEAR, SCROLLBAR_WIDTH, SPACE_1,
};
use gpui::prelude::*;
use gpui::{
    Bounds, FocusHandle, HitboxBehavior, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, ScrollWheelEvent, canvas, fill, point, size,
};
use gpui_component::scroll::ScrollbarHandle;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const ACTIVE: Duration = Duration::from_millis(900);

#[derive(Clone, Copy, Default)]
struct State {
    drag: Option<Pixels>,
    last_position: Pixels,
    last_scroll: Option<Instant>,
    hide_scheduled: bool,
}

/// Keep the overflow cues outside the scroller so they stay at the viewport
/// edges and don't change the measured height of its contents.
pub(crate) fn scroll_pane(
    id: &'static str,
    content: gpui::Stateful<gpui::Div>,
    scroll: &gpui::ScrollHandle,
    focus: FocusHandle,
    surface: gpui::Rgba,
) -> gpui::Div {
    crate::views::column()
        .relative()
        .flex_1()
        .min_h_0()
        .child(content.track_scroll(scroll))
        .child(scroll_edges(scroll.clone(), surface))
        .child(scrollbar(id, scroll, focus))
}

/// Paint over the ends that have more content, without intercepting input.
/// Sample the current layout during paint, including while a disclosure moves.
pub(crate) fn scroll_edges(scroll: gpui::ScrollHandle, panel: gpui::Rgba) -> impl IntoElement {
    use amplefile_desktop::ui::tokens;
    use gpui::{linear_color_stop, linear_gradient};
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            // Match the focus margin. At the bottom, finish the fade
            // before the edge so the next row's first line cannot peek
            // through the space between the revealed row and the footer.
            let height = tokens::SPACE_12.min(bounds.size.height / 4.);
            let top = -scroll.offset().y;
            let bottom = scroll.max_offset().height - top;
            for (distance, y, angle, stop) in [
                (top, bounds.top(), 0., 1.),
                (bottom, bounds.bottom() - height, 180., 0.5),
            ] {
                if distance <= Pixels::ZERO || height <= Pixels::ZERO {
                    continue;
                }
                let opacity = (distance / tokens::SPACE_12).min(1.);
                let gradient = linear_gradient(
                    angle,
                    linear_color_stop(panel, 0.).opacity(0.),
                    linear_color_stop(panel, stop).opacity(opacity),
                );
                let strip = Bounds::new(point(bounds.left(), y), size(bounds.size.width, height));
                w.paint_quad(fill(strip, gradient));
            }
        },
    )
    .absolute()
    .inset_0()
}

pub(crate) fn scrollbar<H: ScrollbarHandle + Clone>(
    id: &'static str,
    handle: &H,
    focus: FocusHandle,
) -> impl IntoElement {
    let handle = handle.clone();
    canvas(
        move |viewport, w, cx| {
            let content_height = handle.content_size().height;
            let travel = content_height - viewport.size.height;
            // Fractional row heights can round the contents and the viewport
            // to adjacent device pixels even when every row fits exactly.
            if travel < SPACE_1 || viewport.size.height <= SCROLLBAR_MIN_THUMB {
                return None;
            }
            let track = Bounds::new(
                viewport.top_right() - point(SCROLLBAR_WIDTH, gpui::Pixels::ZERO),
                size(SCROLLBAR_WIDTH, viewport.size.height),
            );
            let thumb_height =
                (track.size.height * (track.size.height / content_height)).max(SCROLLBAR_MIN_THUMB);
            let thumb_travel = track.size.height - thumb_height;
            let offset = handle.offset().y;
            let thumb_top = track.top() + thumb_travel * (-offset / travel);
            let thumb = Bounds::new(
                point(track.left(), thumb_top),
                size(track.size.width, thumb_height),
            );
            let hitbox = w.insert_hitbox(track, HitboxBehavior::Normal);
            let state = w.use_keyed_state(id, cx, |_, _| Rc::new(Cell::new(State::default())));
            let state = state.read(cx).clone();
            if state.get().last_position != offset {
                state.set(State {
                    last_position: offset,
                    last_scroll: Some(Instant::now()),
                    ..state.get()
                });
            }
            Some((handle, state, hitbox, thumb, thumb_travel, travel))
        },
        move |viewport, data, w, cx| {
            let Some((handle, state, hitbox, thumb, thumb_travel, travel)) = data else {
                return;
            };
            let near = move |position: Point<Pixels>| {
                viewport.contains(&position) && position.x >= viewport.right() - SCROLLBAR_NEAR
            };
            let pointer = w.mouse_position();
            let hovered = hitbox.is_hovered(w) && near(pointer);
            let near_viewport = near(pointer);
            let strong = (hovered && thumb.contains(&pointer)) || state.get().drag.is_some();
            let activity = state
                .get()
                .last_scroll
                .map(|time| ACTIVE.saturating_sub(time.elapsed()))
                .filter(|remaining| !remaining.is_zero());
            let view = w.current_view();
            if let Some(delay) = activity
                && !state.get().hide_scheduled
            {
                state.set(State {
                    hide_scheduled: true,
                    ..state.get()
                });
                let state = state.clone();
                w.spawn(cx, async move |cx| {
                    gpui::Timer::after(delay).await;
                    state.set(State {
                        hide_scheduled: false,
                        ..state.get()
                    });
                    let _ = cx.update(|_, cx| cx.notify(view));
                })
                .detach();
            }
            if near_viewport || strong || activity.is_some() || focus.contains_focused(w, cx) {
                // Raw quads don't clamp the radius the way a styled div does.
                let ink = thumb.inset(SCROLLBAR_INSET);
                w.paint_quad(
                    fill(ink, theme::scrollbar_thumb(appearance::is_light(), strong))
                        .corner_radii(ink.size.width / 2.),
                );
            }
            let track = hitbox.bounds;
            let set_offset = move |handle: &H, pointer_y: Pixels, grab: Pixels| {
                let fraction = ((pointer_y - track.top() - grab) / thumb_travel).clamp(0., 1.);
                handle.set_offset(point(handle.offset().x, -travel * fraction));
            };
            w.on_mouse_event({
                let state = state.clone();
                let handle = handle.clone();
                move |event: &MouseDownEvent, phase, w, cx| {
                    if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(w) {
                        let grab = if thumb.contains(&event.position) {
                            event.position.y - thumb.top()
                        } else {
                            thumb.size.height / 2.
                        };
                        handle.start_drag();
                        state.set(State {
                            drag: Some(grab),
                            ..state.get()
                        });
                        set_offset(&handle, event.position.y, grab);
                        cx.stop_propagation();
                        cx.notify(view);
                    }
                }
            });
            w.on_mouse_event({
                let state = state.clone();
                let handle = handle.clone();
                move |event: &MouseMoveEvent, phase, _, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    if let Some(grab) = state.get().drag
                        && event.pressed_button == Some(MouseButton::Left)
                    {
                        set_offset(&handle, event.position.y, grab);
                        cx.stop_propagation();
                        cx.notify(view);
                    } else if near(event.position) != near_viewport
                        || thumb.contains(&event.position) != strong
                    {
                        cx.notify(view);
                    }
                }
            });
            w.on_mouse_event({
                let state = state.clone();
                move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.bubble()
                        && event.button == MouseButton::Left
                        && state.get().drag.is_some()
                    {
                        handle.end_drag();
                        state.set(State {
                            drag: None,
                            ..state.get()
                        });
                        cx.notify(view);
                    }
                }
            });
            w.on_mouse_event(move |event: &ScrollWheelEvent, phase, _, cx| {
                if phase.capture() && viewport.contains(&event.position) {
                    state.set(State {
                        last_scroll: Some(Instant::now()),
                        ..state.get()
                    });
                    cx.notify(view);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}
