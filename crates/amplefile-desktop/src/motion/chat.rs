//! Paint-only Chat entrances and inert copies for Chat changes and disclosures.

use super::{FrameStart, appearance, ease, ease_out, smooth};
use gpui::{
    Animation, AnimationExt, AnyElement, Div, ElementId, PaintCapture, PaintSnapshot,
    PaintTransform, Pixels, Window, canvas, div, point, prelude::*, px,
};
use std::{cell::Cell, rc::Rc, time::Duration};

mod shimmer;
pub use shimmer::Shimmer;

fn milliseconds(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn progress(elapsed: Duration, duration: u64) -> f32 {
    (elapsed.as_secs_f32() * 1000. / duration as f32).min(1.)
}

fn translate(y: f32) -> PaintTransform {
    PaintTransform::new(1., point(px(0.), px(y)), point(0., 0.))
}

#[derive(Default)]
pub(crate) struct ChatSwap {
    shown: Option<u64>,
    capture: PaintCapture,
    exit: Option<(FrameStart, PaintSnapshot)>,
}

impl ChatSwap {
    pub fn apply(
        &mut self,
        generation: Option<u64>,
        container: impl FnOnce() -> Div,
        view: Div,
        window: &Window,
    ) -> Div {
        let previous = std::mem::replace(&mut self.shown, generation);
        if appearance::reduce_motion() {
            self.exit = None;
            return view;
        }
        if previous != generation {
            self.exit = previous
                .and_then(|_| self.capture.snapshot(window))
                .map(|paint| (FrameStart::default(), paint));
            self.capture = PaintCapture::default();
        }
        if generation.is_none() && self.exit.is_none() {
            return view;
        }
        let view = container()
            .relative()
            .child(view.when(generation.is_some(), |view| {
                view.capture_paint(self.capture.clone())
            }));
        let Some((clock, paint)) = &mut self.exit else {
            return view;
        };
        let t = progress(clock.elapsed(window), 180);
        if t == 1. {
            self.exit = None;
            return view;
        }
        window.request_animation_frame();
        view.child(replay(paint.clone(), 1. - smooth(t), false))
    }
}

fn replay(paint: PaintSnapshot, opacity: f32, align: bool) -> Div {
    div().absolute().inset_0().child(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let translation = if align {
                    bounds.origin - paint.bounds().origin
                } else {
                    gpui::Point::default()
                };
                paint.replay(
                    window,
                    PaintTransform::new(1., translation, point(0., 0.)),
                    opacity,
                );
            },
        )
        .size_full(),
    )
}

pub fn child_row_entry(row: Div, id: impl Into<ElementId>) -> AnyElement {
    if appearance::reduce_motion() {
        return row.into_any_element();
    }
    row.with_animation(
        id,
        Animation::new(milliseconds(180)).with_easing(ease_out),
        |row, t| row.opacity(t),
    )
    .into_any_element()
}

/// A row identity lives in the transcript rather than the virtual list's
/// element cache, which can discard a row on scroll.
#[derive(Default)]
pub struct Entrance {
    id: Option<String>,
    start: Option<FrameStart>,
}

impl Entrance {
    pub fn show(&mut self, id: Option<&str>, animate: bool) {
        if self.id.as_deref() != id {
            self.id = id.map(str::to_owned);
            self.start = (animate && id.is_some()).then(FrameStart::default);
        }
        if !animate {
            self.start = None;
        }
    }

    pub fn sample(&mut self, id: &str, y: f32, window: &Window) -> Option<(PaintTransform, f32)> {
        if self.id.as_deref() != Some(id) {
            return None;
        }
        let clock = self.start.as_mut()?;
        let time = progress(clock.elapsed(window), 240);
        if time == 1. {
            self.start = None;
            return None;
        }
        window.request_animation_frame();
        let visible = smooth(time);
        Some((translate(y * (1. - visible)), visible))
    }
}

#[derive(IntoElement)]
pub struct Landing {
    pub id: ElementId,
    pub card: Div,
}

#[derive(Default)]
struct LandingClock {
    start: FrameStart,
    delay: Option<gpui::Task<()>>,
    done: bool,
}

impl RenderOnce for Landing {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let clock = window.use_keyed_state(self.id, cx, |_, _| LandingClock::default());
        clock.update(cx, |clock, cx| {
            if clock.done || appearance::system_reduce_motion() {
                clock.done = true;
                clock.delay = None;
                return self.card;
            }
            let elapsed = clock.start.elapsed(window);
            let delay = milliseconds(100);
            if elapsed < delay {
                if clock.delay.is_none() {
                    // The backwards fill holds constant during the delay.
                    // Wake the view once when interpolation can begin.
                    clock.delay = Some(cx.spawn_in(window, async move |clock, cx| {
                        cx.background_executor().timer(delay - elapsed).await;
                        let _ = clock.update_in(cx, |clock, window, _| {
                            clock.delay = None;
                            window.refresh();
                        });
                    }));
                }
                return self.card.opacity(0.).paint_transform(translate(5.));
            }
            let t = progress(elapsed - delay, 320);
            if t == 1. || appearance::reduce_motion() {
                clock.done = true;
                clock.delay = None;
                return self.card;
            }
            window.request_animation_frame();
            let visible = smooth(t);
            self.card
                .opacity(visible)
                .paint_transform(translate(5. * (1. - visible)))
        })
    }
}

/// The visible height is measured from the live contents. During close only
/// the captured paint survives, so controls in a closed fold leave immediately.
#[derive(IntoElement)]
pub struct BlockFold {
    pub id: ElementId,
    pub rows: Option<AnyElement>,
    pub kind: FoldKind,
}

#[derive(Clone, Copy)]
pub enum FoldKind {
    WorkSteps,
    Receipt,
    ChildBranch,
}

impl FoldKind {
    fn frame(self, elapsed: Duration, opening: bool) -> (f32, f32) {
        match (self, opening) {
            (Self::WorkSteps, _) => (smooth(progress(elapsed, 320)), ease(progress(elapsed, 250))),
            (Self::Receipt, true) => (1., 1.),
            (Self::Receipt | Self::ChildBranch, false) => (
                smooth(progress(elapsed, 180)),
                ease_out(progress(elapsed, 180)),
            ),
            (Self::ChildBranch, true) => {
                let t = smooth(progress(elapsed, 180));
                (t, t)
            }
        }
    }
}

#[derive(Default)]
struct FoldState {
    open: Option<bool>,
    height: Rc<Cell<Pixels>>,
    capture: PaintCapture,
    flight: Option<FoldFlight>,
}

struct FoldFlight {
    start: FrameStart,
    from: (f32, f32),
    painted: Option<PaintSnapshot>,
}

impl FoldFlight {
    fn sample(&mut self, opening: bool, kind: FoldKind, window: &Window) -> (f32, f32) {
        let (height, opacity) = kind.frame(self.start.elapsed(window), opening);
        let to = u8::from(opening) as f32;
        let height = self.from.0 + (to - self.from.0) * height;
        let opacity = self.from.1 + (to - self.from.1) * opacity;
        (height, opacity)
    }
}

impl RenderOnce for BlockFold {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let motion = window.use_keyed_state(self.id, cx, |_, _| FoldState::default());
        motion.update(cx, |state, _| {
            let open = self.rows.is_some();
            let target = u8::from(open) as f32;
            let reduced = appearance::reduce_motion();
            if reduced {
                state.flight = None;
            } else if let Some(was_open) = state.open
                && was_open != open
            {
                let from = state
                    .flight
                    .as_mut()
                    .map_or((1. - target, 1. - target), |flight| {
                        flight.sample(was_open, self.kind, window)
                    });
                let painted = (!open).then(|| state.capture.snapshot(window)).flatten();
                state.flight = Some(FoldFlight {
                    start: FrameStart::default(),
                    from,
                    painted,
                });
            }
            state.open = Some(open);
            let (height, opacity) = state.flight.as_mut().map_or((target, target), |flight| {
                flight.sample(open, self.kind, window)
            });
            if (height, opacity) == (target, target) {
                state.flight = None;
            }
            let slot = div()
                .relative()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .overflow_hidden();
            if let Some(rows) = self.rows {
                if reduced {
                    return slot.child(rows);
                }
                let measured = state.height.clone();
                let rows = div().relative().flex_shrink_0().child(rows).child(
                    canvas(
                        move |bounds, _, _| measured.set(bounds.size.height),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                );
                let slot = slot.child(rows.capture_paint(state.capture.clone()));
                if state.flight.is_none() {
                    return slot;
                }
                window.request_animation_frame();
                slot.opacity(opacity).h(state.height.get() * height)
            } else if let Some(paint) = state
                .flight
                .as_ref()
                .and_then(|flight| flight.painted.clone())
            {
                window.request_animation_frame();
                slot.h(state.height.get() * height)
                    .child(replay(paint, opacity, true))
            } else if matches!(self.kind, FoldKind::WorkSteps) {
                // The settled Work Steps margin remains when the CSS grid is at 0fr.
                slot.h(px(0.))
            } else {
                slot.hidden()
            }
        })
    }
}

#[derive(IntoElement)]
pub struct StepChevron {
    pub id: ElementId,
    pub open: bool,
    pub duration: u64,
}

impl RenderOnce for StepChevron {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let motion = window.use_keyed_state(self.id, cx, |_, _| super::Track::default());
        let rotation = motion.update(cx, |motion, _| {
            let fraction = motion.sample(
                self.open,
                milliseconds(self.duration),
                std::time::Instant::now(),
                !appearance::reduce_motion(),
            );
            if motion.travel.is_some() {
                window.request_animation_frame();
            }
            fraction
        });
        super::disclosure_chevron(rotation)
    }
}

/// A focus ring grows from the transparent zero-width shadow used by CSS.
#[derive(IntoElement)]
pub struct QuestionField {
    pub id: ElementId,
    pub focus: gpui::FocusHandle,
    pub input: AnyElement,
}

pub fn question_choice(
    button: crate::controls::Button,
    selected: bool,
    cx: &gpui::App,
) -> crate::controls::Button {
    use crate::appearance::{rgb, theme::Color};
    use gpui_component::button::{ButtonCustomVariant, ButtonVariant};

    let accent = gpui::rgb(appearance::accent_roles().focus);
    let fill = |a| gpui::Rgba { a, ..accent }.into();
    let tint = ButtonCustomVariant::new(cx)
        .color(fill(0.08))
        .foreground(rgb(Color::Text).into())
        .hover(fill(0.16))
        .active(fill(0.16))
        .border(fill(if selected { 1. } else { 0.55 }));
    button
        .command_variant(ButtonVariant::Custom(tint))
        .relative()
        .rounded_md()
        .when(selected, |button| {
            button.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        window.paint_quad(gpui::quad(
                            bounds.dilate(px(-1.)),
                            px(6.),
                            gpui::transparent_black(),
                            px(1.),
                            accent,
                            gpui::BorderStyle::Solid,
                        ));
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
}

impl RenderOnce for QuestionField {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        use crate::appearance::{rgb, theme::Color};
        let accent = gpui::rgb(appearance::accent_roles().focus);
        let mut field = div()
            .id(self.id.clone())
            .w_full()
            .border_1()
            .rounded(px(12.))
            .bg(rgb(Color::Field))
            .border_color(rgb(Color::FieldBorder))
            .child(self.input);
        let focused = self.focus.is_focused(window);
        if focused {
            field = field.border_color(accent);
        }
        field
            .interactivity()
            .set_style_transition(crate::controls::transition(110, None));
        let state = window.use_keyed_state(self.id, cx, |_, _| super::Track::default());
        let amount = state.update(cx, |track, _| {
            let value = track.sample_with(
                focused,
                milliseconds(110),
                std::time::Instant::now(),
                !appearance::reduce_motion(),
                ease_out,
            );
            if track.travel.is_some() {
                window.request_animation_frame();
            }
            value
        });
        div()
            .relative()
            .w_full()
            .child(field)
            .when(amount > 0., |field| {
                let spread = px(3. * amount);
                let ink = gpui::Rgba {
                    a: 0.14 * amount,
                    ..accent
                };
                field.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            window.paint_quad(gpui::quad(
                                bounds.dilate(spread),
                                px(12.) + spread,
                                gpui::transparent_black(),
                                spread,
                                ink,
                                gpui::BorderStyle::Solid,
                            ));
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

#[derive(Default)]
pub struct RowFades {
    parents: std::collections::HashMap<String, Vec<TrackedRow>>,
}

struct TrackedRow {
    key: String,
    capture: PaintCapture,
    leaving: Option<(FrameStart, PaintSnapshot)>,
}

impl RowFades {
    pub fn rows(
        &mut self,
        parent: &str,
        current: Vec<(String, Div)>,
        window: &Window,
    ) -> Vec<AnyElement> {
        if appearance::reduce_motion() {
            self.parents.remove(parent);
            return current
                .into_iter()
                .map(|(_, row)| row.into_any_element())
                .collect();
        }
        let previous = self.parents.entry(parent.to_owned()).or_default();
        let mut rows = Vec::with_capacity(current.len());
        let mut tracked = Vec::with_capacity(current.len());
        for (key, row) in current {
            let capture = previous
                .iter()
                .find(|row| row.key == key)
                .map_or_else(PaintCapture::default, |row| row.capture.clone());
            let row = row.capture_paint(capture.clone());
            let entrance = gpui::SharedString::from(format!("agent-child-enter-{key}"));
            rows.push(child_row_entry(row, entrance));
            tracked.push(TrackedRow {
                key,
                capture,
                leaving: None,
            });
        }
        for (index, mut removed) in previous.drain(..).enumerate() {
            if tracked.iter().any(|row| row.key == removed.key) {
                continue;
            }
            let Some((clock, paint)) = removed.leaving.take().or_else(|| {
                removed
                    .capture
                    .snapshot(window)
                    .map(|paint| (FrameStart::default(), paint))
            }) else {
                continue;
            };
            let mut clock = clock;
            let t = progress(clock.elapsed(window), 110);
            if t == 1. {
                continue;
            }
            window.request_animation_frame();
            let slot = div()
                .relative()
                .flex_shrink_0()
                .h(paint.bounds().size.height)
                .child(replay(paint.clone(), 1. - ease_out(t), true))
                .into_any_element();
            removed.leaving = Some((clock, paint));
            let at = index.min(rows.len());
            rows.insert(at, slot);
            tracked.insert(at, removed);
        }
        *previous = tracked;
        rows
    }

    pub fn retain(&mut self, visible: &std::collections::HashSet<&str>) {
        self.parents
            .retain(|parent, _| visible.contains(parent.as_str()));
    }
}

pub fn child_highlight(mut row: gpui::Stateful<Div>, breadcrumb: bool) -> gpui::Stateful<Div> {
    use crate::appearance::{rgb, theme::Color};
    row.interactivity()
        .set_style_transition(crate::controls::transition(110, None));
    row.border_1()
        .border_color(gpui::transparent_black())
        .hover(|style| {
            let style = style.bg(rgb(Color::RowHover));
            if breadcrumb {
                style.text_color(rgb(Color::Text))
            } else {
                style
            }
        })
        .in_focus(|style| style.bg(rgb(Color::RowHover)))
        .active(|style| style.bg(rgb(Color::CapHover)))
}

/// Paint with the parent control's resolved ink, including its hover transition.
pub fn control_icon(path: &'static str, size: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let _ = window.paint_svg(
                bounds,
                path.into(),
                gpui::TransformationMatrix::unit(),
                window.text_style().color,
                cx,
            );
        },
    )
    .size(px(size))
    .flex_shrink_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_height_and_opacity_keep_their_separate_release_curves() {
        for (millis, work, child, exit) in [
            (40, (0.2556, 0.2064), 0.5517, 0.3397),
            (90, (0.6602, 0.6214), 0.8778, 0.6846),
            (125, (0.7935, 0.8024), 0.9618, 0.8661),
            (180, (0.9122, 0.9492), 1.0, 1.0),
            (250, (0.9816, 1.0), 1.0, 1.0),
            (320, (1.0, 1.0), 1.0, 1.0),
        ] {
            let elapsed = milliseconds(millis);
            for (kind, opening, expected) in [
                (FoldKind::WorkSteps, true, work),
                (FoldKind::WorkSteps, false, work),
                (FoldKind::ChildBranch, true, (child, child)),
                (FoldKind::ChildBranch, false, (child, exit)),
                (FoldKind::Receipt, false, (child, exit)),
            ] {
                let (height, opacity) = kind.frame(elapsed, opening);
                assert!((height - expected.0).abs() < 0.003, "{millis}: {height}");
                assert!((opacity - expected.1).abs() < 0.003, "{millis}: {opacity}");
            }
        }
    }
}
