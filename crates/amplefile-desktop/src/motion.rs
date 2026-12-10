//! File-window motion follows the release's durations and smooth easing curve.
//! State lives with the panel so updates to its contents do not replay its entry.
use crate::appearance::theme::Color;
use crate::{appearance, chat::PanelTab};
use amplefile_desktop::ui::tokens::{
    COPIED_CHECK_ICON, DISCLOSURE_CHEVRON, SPACE_2, SPACE_3, SPACE_4, SPACE_6, SPACE_8, SPACE_10,
    SPACE_14, SPACE_16, SPACE_32,
};
use gpui::{PaintSnapshot, PaintTransform, Pixels, Window, point, prelude::*};
use std::time::{Duration, Instant};
use std::{cell::Cell, rc::Rc};

pub(crate) mod chat;
mod composer;
mod folder_sidebar;
mod tab_strip;
pub(crate) use composer::{ComposerMotion, InlineCatalog, MotionPopover, SendMotion};
pub(crate) use folder_sidebar::FolderSidebarMotion;
pub(crate) use tab_strip::{ClosingTab, TabChrome, TabEntry};

const BASE: Duration = Duration::from_millis(180);
const PAGE: Duration = Duration::from_millis(240);
const SLOW: Duration = Duration::from_millis(260);
const FIRST_DIALOG_FRAME: Duration = Duration::from_millis(16);
pub(crate) const DIALOG_EXIT: Duration = Duration::from_millis(150);

pub(crate) fn dialog_exit_opacity(elapsed: Duration, reduced: bool) -> f32 {
    if reduced {
        return 0.;
    }
    1. - ease_out(elapsed.as_secs_f32() / DIALOG_EXIT.as_secs_f32())
}

/// CSS cubic-bezier(.2, 0, 0, 1). Solve x(t) for the elapsed fraction before
/// evaluating y(t). Only intermediate frames need this calculation.
pub(crate) fn smooth(x: f32) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    bezier(x, (0.2, 0.), (0., 1.))
}

pub(crate) fn ease_out(t: f32) -> f32 {
    bezier(t, (0., 0.), (0.58, 1.))
}

pub(crate) fn ease(t: f32) -> f32 {
    bezier(t, (0.25, 0.1), (0.25, 1.))
}

pub(crate) fn brand_entrance(t: f32) -> f32 {
    bezier(t, (0.2, 0.75), (0.2, 1.))
}

fn ease_in_out(t: f32) -> f32 {
    bezier(t, (0.42, 0.), (0.58, 1.))
}

pub(crate) fn operation_sweep(t: f32) -> f32 {
    -0.3 + 1.3 * ease_in_out(t)
}

pub(crate) fn activity_pulse(t: f32) -> f32 {
    ease_in_out(1. - (2. * t - 1.).abs())
}

pub(crate) fn agent_activity_pulse(t: f32) -> (f32, f32) {
    let midpoint = activity_pulse(t);
    (1. - 0.25 * midpoint, 1. - 0.65 * midpoint)
}

pub(crate) fn work_step_entry(item: gpui::Div, key: String) -> gpui::AnyElement {
    use gpui::AnimationExt;
    if appearance::reduce_motion() {
        return item.into_any_element();
    }
    item.with_animation(
        gpui::SharedString::from(key),
        gpui::Animation::new(BASE),
        |item, time| {
            let (transform, opacity) = work_step_frame(time);
            item.paint_transform(transform).opacity(opacity)
        },
    )
    .into_any_element()
}

fn work_step_frame(time: f32) -> (PaintTransform, f32) {
    let progress = smooth(time);
    (
        PaintTransform::new(
            1.,
            point(Pixels::ZERO, SPACE_2 * (1. - progress)),
            point(0., 0.),
        ),
        progress,
    )
}

fn bezier(x: f32, first: (f32, f32), second: (f32, f32)) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    let component = |t: f32, a, b| {
        let remaining = 1. - t;
        3. * remaining * remaining * t * a + 3. * remaining * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0., 1.);
    for _ in 0..12 {
        let t = (low + high) / 2.;
        if component(t, first.0, second.0) < x {
            low = t;
        } else {
            high = t;
        }
    }
    component((low + high) / 2., first.1, second.1)
}

pub fn fraction(started: Instant, millis: u64, window: &Window) -> f32 {
    let elapsed = started.elapsed().as_secs_f32() * 1000.;
    if appearance::reduce_motion() || elapsed >= millis as f32 {
        1.
    } else {
        window.request_animation_frame();
        elapsed / millis as f32
    }
}

pub fn activity_pop(t: f32) -> f32 {
    bezier(t, (0.34, 1.4), (0.64, 1.))
}

pub fn reply_pop(t: f32) -> (f32, f32, f32) {
    // Web Animations applies effect easing before interpolating its keyframes.
    let eased = smooth(t);
    let pop = if eased <= 0.35 {
        1. + 0.6 * eased / 0.35
    } else {
        1. + 0.6 * (1. - eased) / 0.65
    };
    (pop, 1. + 2. * eased, 0.8 * (1. - eased))
}

pub fn copied_check(since: Instant, window: &Window) -> gpui::Svg {
    let t = fraction(since, 280, window);
    let (scale, opacity) = if t <= 0.6 {
        let first = smooth(t / 0.6);
        (0.4 + 0.75 * first, first)
    } else {
        (1.15 - 0.15 * smooth((t - 0.6) / 0.4), 1.)
    };
    gpui::svg()
        .path("check")
        .size(COPIED_CHECK_ICON)
        .text_color(crate::appearance::rgb(Color::TextMuted))
        .opacity(opacity)
        .with_transformation(gpui::Transformation::scale(gpui::size(scale, scale)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FolderSlide {
    Left,
    Right,
    InPlace,
    Settle,
}

impl FolderSlide {
    pub fn between(from: &std::path::Path, to: &std::path::Path, same_place: bool) -> Option<Self> {
        if !same_place {
            Some(Self::InPlace)
        } else if from == to {
            None
        } else if to.starts_with(from) {
            Some(Self::Right)
        } else if from.starts_with(to) {
            Some(Self::Left)
        } else {
            Some(Self::InPlace)
        }
    }

    pub fn apply(self, started: Instant, window: &Window, contents: gpui::Div) -> gpui::Div {
        let (x, y, opacity) = self.position(fraction(started, 220, window));
        contents
            .paint_transform(PaintTransform::new(1., point(x, y), point(0., 0.)))
            .opacity(opacity)
    }

    fn position(self, fraction: f32) -> (Pixels, Pixels, f32) {
        let remaining = 1. - smooth(fraction);
        let (x, y) = match self {
            Self::Left => (-SPACE_14, Pixels::ZERO),
            Self::Right => (SPACE_14, Pixels::ZERO),
            Self::InPlace | Self::Settle => (Pixels::ZERO, SPACE_3),
        };
        let fade = if self == Self::Settle { 0.75 } else { 0.8 };
        (x * remaining, y * remaining, 1. - fade * remaining)
    }
}

pub(super) fn replay_in_slot(paint: PaintSnapshot, opacity: f32) -> gpui::AnyElement {
    gpui::canvas(
        |_, _, _| (),
        move |slot, (), window, _| {
            paint.replay(
                window,
                PaintTransform::new(1., slot.origin - paint.bounds().origin, point(0., 0.)),
                opacity,
            );
        },
    )
    .size_full()
    .into_any_element()
}

/// Draw a glyph using the parent's resolved color on this paint.
pub(super) fn control_glyph(
    path: &'static str,
    size: gpui::Pixels,
    angle: f32,
) -> gpui::Canvas<()> {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let color = window.text_style().color;
            let center = bounds.center().scale(window.scale_factor());
            let transform = gpui::TransformationMatrix::unit()
                .translate(center)
                .rotate(gpui::Radians(angle))
                .translate(gpui::Negate::negate(center));
            let _ = window.paint_svg(bounds, path.into(), transform, color, cx);
        },
    )
    .size(size)
}

pub(super) fn sidebar_chat_entrance(
    element: gpui::Div,
    key: impl Into<gpui::ElementId>,
    badge: bool,
) -> gpui::AnyElement {
    use gpui::AnimationExt;
    if appearance::reduce_motion() {
        return element.into_any_element();
    }
    element
        .with_animation(key, gpui::Animation::new(BASE), move |element, t| {
            if badge {
                let t = smooth(t);
                element
                    .paint_transform(PaintTransform::new(
                        0.96 + 0.04 * t,
                        point(gpui::Pixels::ZERO, gpui::Pixels::ZERO),
                        point(0.5, 0.5),
                    ))
                    .opacity(t)
            } else {
                element.opacity(ease_out(t))
            }
        })
        .into_any_element()
}

/// Keeps the last painted slot while an unmounted sidebar card or section folds.
#[derive(Default)]
pub(crate) struct CollapsingPaint {
    capture: Option<gpui::PaintCapture>,
    outgoing: Option<(Instant, PaintSnapshot)>,
}

impl CollapsingPaint {
    pub(crate) fn mounted(&mut self) -> Option<gpui::PaintCapture> {
        self.outgoing = None;
        if appearance::reduce_motion() {
            self.capture = None;
            return None;
        }
        Some(self.capture.get_or_insert_with(Default::default).clone())
    }

    pub(crate) fn departing(&mut self, window: &Window) -> Option<gpui::Div> {
        if self.capture.is_none() && self.outgoing.is_none() {
            return None;
        }
        if appearance::reduce_motion() {
            *self = Self::default();
            return None;
        }
        let now = Instant::now();
        if let Some(capture) = self.capture.take()
            && let Some(paint) = capture.snapshot(window)
        {
            self.outgoing = Some((now, paint));
        }
        let (started, paint) = self.outgoing.as_ref()?;
        let progress = now.duration_since(*started).as_secs_f32() / BASE.as_secs_f32();
        if progress >= 1. {
            self.outgoing = None;
            return None;
        }
        window.request_animation_frame();
        Some(
            gpui::div()
                .flex_none()
                .h(paint.bounds().size.height * (1. - smooth(progress)))
                .overflow_hidden()
                .child(replay_in_slot(paint.clone(), 1. - ease_out(progress))),
        )
    }
}

#[derive(Default)]
pub(crate) struct ChatsDisclosure {
    body: gpui::PaintCapture,
    leaving: Option<PaintSnapshot>,
    height: Track,
    opacity: Track,
    list_height: Option<ScalarTransition>,
    selection: Option<ScalarTransition>,
    rows: std::collections::HashMap<String, ChatRowMotion>,
    outgoing: Vec<DepartingChatRow>,
    outgoing_marks: Vec<DepartingChatRow>,
}

#[derive(Default)]
struct ChatRowMotion {
    position: Option<ScalarTransition>,
    seen: bool,
    paint: gpui::PaintCapture,
    marks: Option<ChatMarks>,
}

struct ChatMarks {
    label: &'static str,
    badge: gpui::PaintCapture,
    words: gpui::PaintCapture,
}
struct DepartingChatRow {
    id: String,
    paint: PaintSnapshot,
    started: Instant,
}

impl ChatsDisclosure {
    pub(crate) fn sample(&mut self, open: bool, window: &Window) -> (f32, f32) {
        let allowed = !appearance::reduce_motion();
        if open || !allowed {
            self.leaving = None;
        } else if self.height.target == Some(true) {
            self.leaving = self.body.snapshot(window);
        }
        let now = Instant::now();
        let height = self.height.sample(open, BASE, now, allowed);
        let opacity = self.opacity.sample_with(open, BASE, now, allowed, ease_out);
        if self.height.travel.is_some() || self.opacity.travel.is_some() {
            window.request_animation_frame();
        } else {
            self.leaving = None;
        }
        (height, opacity)
    }

    pub(crate) fn capture(&self) -> gpui::PaintCapture {
        self.body.clone()
    }

    pub(crate) fn row(&mut self, id: &str, top: f32, window: &Window) -> (f32, gpui::PaintCapture) {
        let row = self.rows.entry(id.to_owned()).or_default();
        row.seen = true;
        self.outgoing.retain(|exit| exit.id != id);
        let position = ScalarTransition::sample_with(&mut row.position, top, BASE, smooth, window);
        (position - top, row.paint.clone())
    }

    pub(crate) fn marks(
        &mut self,
        id: &str,
        status: Option<&'static str>,
        window: &Window,
    ) -> (gpui::PaintCapture, gpui::PaintCapture) {
        let Some(row) = self.rows.get_mut(id) else {
            return Default::default();
        };
        if row.marks.as_ref().map(|marks| marks.label) != status {
            if let Some(old) = row.marks.take()
                && !appearance::reduce_motion()
            {
                let started = Instant::now();
                for paint in [old.badge, old.words] {
                    if let Some(paint) = paint.snapshot(window) {
                        self.outgoing_marks.push(DepartingChatRow {
                            id: id.to_owned(),
                            paint,
                            started,
                        });
                    }
                }
            }
            row.marks = status.map(|label| ChatMarks {
                label,
                badge: gpui::PaintCapture::default(),
                words: gpui::PaintCapture::default(),
            });
        }
        row.marks.as_ref().map_or_else(Default::default, |marks| {
            (marks.badge.clone(), marks.words.clone())
        })
    }

    pub(crate) fn layout(
        &mut self,
        list_height: f32,
        selected: Option<(f32, f32)>,
        window: &Window,
    ) -> (f32, Option<(f32, f32)>) {
        let now = Instant::now();
        let reduced = appearance::reduce_motion();
        self.rows.retain(|id, row| {
            if std::mem::take(&mut row.seen) {
                return true;
            }
            if !reduced && let Some(paint) = row.paint.snapshot(window) {
                self.outgoing.push(DepartingChatRow {
                    id: id.clone(),
                    paint,
                    started: now,
                });
            }
            false
        });
        let height =
            ScalarTransition::sample_with(&mut self.list_height, list_height, BASE, smooth, window);
        let marker = selected.map(|(top, height)| {
            (
                ScalarTransition::sample_with(&mut self.selection, top, BASE, smooth, window),
                height,
            )
        });
        if marker.is_none() {
            self.selection = None;
        }
        (height, marker)
    }

    pub(crate) fn row_exits(&mut self, window: &Window) -> impl Iterator<Item = gpui::AnyElement> {
        let now = Instant::now();
        let duration = Duration::from_millis(110);
        let reduced = appearance::reduce_motion();
        self.outgoing
            .retain(|row| !reduced && now.duration_since(row.started) < duration);
        self.outgoing_marks
            .retain(|mark| !reduced && now.duration_since(mark.started) < duration);
        if !self.outgoing.is_empty() || !self.outgoing_marks.is_empty() {
            window.request_animation_frame();
        }
        self.outgoing
            .iter()
            .chain(&self.outgoing_marks)
            .map(move |row| {
                let time = now.duration_since(row.started).as_secs_f32() / duration.as_secs_f32();
                let paint = row.paint.clone();
                gpui::canvas(
                    |_, _, _| (),
                    move |_, (), window, _| {
                        paint.replay(
                            window,
                            PaintTransform::new(
                                1.,
                                point(gpui::Pixels::ZERO, gpui::Pixels::ZERO),
                                point(0., 0.),
                            ),
                            1. - ease_out(time),
                        );
                    },
                )
                .absolute()
                .inset_0()
                .into_any_element()
            })
    }

    pub(crate) fn exit(&self, fraction: f32, opacity: f32) -> Option<gpui::Div> {
        let paint = self.leaving.as_ref()?;
        Some(
            gpui::div()
                .flex_none()
                .h(paint.bounds().size.height * fraction)
                .overflow_hidden()
                .child(replay_in_slot(paint.clone(), opacity)),
        )
    }
}

const MENU_ENTRANCE: Duration = Duration::from_millis(150);

fn menu_frame(progress: f32, opens_up: bool) -> (Pixels, f32) {
    let opacity = smooth(progress);
    let from = if opens_up { SPACE_4 } else { -SPACE_4 };
    (from * (1. - opacity), opacity)
}

pub(crate) struct MenuEntrance(Option<FrameStart>);

impl MenuEntrance {
    pub fn new() -> Self {
        Self((!appearance::reduce_motion()).then(FrameStart::default))
    }

    pub fn sample(&mut self, window: &Window) -> (PaintTransform, f32) {
        self.sample_at(window, point(0., 0.))
    }

    pub fn sample_at(
        &mut self,
        window: &Window,
        origin: gpui::Point<f32>,
    ) -> (PaintTransform, f32) {
        self.sample_anchored(window, origin, origin.y == 1.)
    }

    pub fn sample_anchored(
        &mut self,
        window: &Window,
        origin: gpui::Point<f32>,
        opens_up: bool,
    ) -> (PaintTransform, f32) {
        let paint = |time| {
            let (mut transform, opacity) = menu_paint(time, opens_up);
            transform.origin = origin;
            (transform, opacity)
        };
        if appearance::reduce_motion() {
            self.0 = None;
        }
        if let Some(clock) = &mut self.0 {
            let elapsed = clock.elapsed(window);
            if elapsed < MENU_ENTRANCE {
                window.request_animation_frame();
                return paint(elapsed.as_secs_f32() / MENU_ENTRANCE.as_secs_f32());
            }
            self.0 = None;
        }
        paint(1.)
    }
}

fn menu_paint(progress: f32, opens_up: bool) -> (PaintTransform, f32) {
    let (y, opacity) = menu_frame(progress, opens_up);
    let transform = PaintTransform::new(
        0.96 + 0.04 * opacity,
        point(Pixels::ZERO, y),
        point(0., if opens_up { 1. } else { 0. }),
    );
    (transform, opacity)
}

pub(crate) enum OverlayExit {
    Dialog,
    Menu { origin: gpui::Point<f32> },
    TourStep,
}

pub(crate) struct OutgoingOverlay {
    capture: PaintSnapshot,
    clock: FrameStart,
    exit: OverlayExit,
}

impl OutgoingOverlay {
    pub fn new(capture: PaintSnapshot, exit: OverlayExit) -> Self {
        Self {
            capture,
            clock: FrameStart::default(),
            exit,
        }
    }

    pub fn elapsed(&mut self, window: &Window) -> Duration {
        self.clock.elapsed(window)
    }

    pub fn paint(&mut self, window: &Window) -> Option<gpui::AnyElement> {
        self.paint_in(window, false)
    }

    pub fn paint_in_place(&mut self, window: &Window) -> Option<gpui::AnyElement> {
        self.paint_in(window, true)
    }

    fn paint_in(&mut self, window: &Window, follow_bounds: bool) -> Option<gpui::AnyElement> {
        use gpui::prelude::*;
        if appearance::reduce_motion() {
            return None;
        }
        let elapsed = self.elapsed(window);
        let (transform, opacity) = self.exit.frame(elapsed, false)?;
        window.request_animation_frame();
        let capture = self.capture.clone();
        Some(
            gpui::canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let mut transform = transform;
                    if follow_bounds {
                        transform.translation += bounds.origin - capture.bounds().origin;
                    }
                    capture.replay(window, transform, opacity);
                },
            )
            .absolute()
            .inset_0()
            .into_any_element(),
        )
    }
}

impl OverlayExit {
    fn frame(&self, elapsed: Duration, reduced: bool) -> Option<(PaintTransform, f32)> {
        if reduced {
            return None;
        }
        let (duration, origin) = match self {
            Self::Dialog => (DIALOG_EXIT, point(0.5, 0.5)),
            Self::Menu { origin } => (Duration::from_millis(110), *origin),
            Self::TourStep => (BASE, point(0., 0.)),
        };
        if elapsed >= duration {
            return None;
        }
        let time = elapsed.as_secs_f32() / duration.as_secs_f32();
        let opacity = match self {
            Self::TourStep => smooth(1. - time),
            _ => 1. - ease_out(time),
        };
        let (scale, y) = match self {
            Self::Dialog => {
                let progress = smooth(time);
                (1. - 0.02 * progress, SPACE_4 * progress)
            }
            Self::Menu { .. } => (0.97 + 0.03 * opacity, Pixels::ZERO),
            Self::TourStep => (1., Pixels::ZERO),
        };
        Some((
            PaintTransform::new(scale, point(Pixels::ZERO, y), origin),
            opacity,
        ))
    }
}

#[derive(Clone, Copy)]
struct Travel {
    start: Instant,
    duration: Duration,
    from: f32,
    to: f32,
}

impl Travel {
    fn fraction(self, now: Instant) -> f32 {
        smooth(
            now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32(),
        )
    }

    fn position(self, now: Instant) -> f32 {
        self.position_with(now, smooth)
    }

    fn position_with(self, now: Instant, curve: fn(f32) -> f32) -> f32 {
        let time =
            now.saturating_duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32();
        self.from + (self.to - self.from) * curve(time)
    }
}

#[derive(Default)]
pub(crate) struct ScalarTransition {
    target: f32,
    flight: Option<ScalarFlight>,
}

struct ScalarFlight {
    travel: Travel,
    reversing_start: f32,
    shortening: f32,
}

impl ScalarTransition {
    pub fn sample(width: &mut Option<Self>, value: f32, window: &Window) -> f32 {
        Self::sample_with(width, value, Duration::from_millis(120), |t| t, window)
    }

    fn sample_with(
        width: &mut Option<Self>,
        value: f32,
        duration: Duration,
        curve: fn(f32) -> f32,
        window: &Window,
    ) -> f32 {
        let now = Instant::now();
        let motion = width.get_or_insert(Self {
            target: value,
            flight: None,
        });
        let visible = motion.update(value, now, appearance::reduce_motion(), duration, curve);
        if motion.flight.is_some() {
            window.request_animation_frame();
        }
        visible
    }

    fn update(
        &mut self,
        value: f32,
        now: Instant,
        reduced: bool,
        duration: Duration,
        curve: fn(f32) -> f32,
    ) -> f32 {
        if reduced {
            self.target = value;
            self.flight = None;
            return value;
        }
        if self
            .flight
            .as_ref()
            .is_some_and(|flight| now.duration_since(flight.travel.start) >= flight.travel.duration)
        {
            self.flight = None;
        }
        let current = self.flight.as_ref().map_or(self.target, |flight| {
            flight.travel.position_with(now, curve)
        });
        if self.target != value {
            // CSS Transitions shorten a reversal by the running transition's
            // progress and its previous shortening factor. Retargeting to a
            // third value starts a full-length transition from the painted value.
            let reversing = self
                .flight
                .as_ref()
                .filter(|flight| value == flight.reversing_start);
            let shortening = reversing.map_or(1., |flight| {
                let elapsed = now.duration_since(flight.travel.start).as_secs_f32();
                let fraction = curve(elapsed / flight.travel.duration.as_secs_f32());
                fraction * flight.shortening + 1. - flight.shortening
            });
            let travel = Travel {
                start: now,
                duration: duration.mul_f32(shortening),
                from: current,
                to: value,
            };
            self.flight =
                (current != value && !travel.duration.is_zero()).then_some(ScalarFlight {
                    travel,
                    reversing_start: if reversing.is_some() {
                        self.target
                    } else {
                        current
                    },
                    shortening,
                });
            self.target = value;
        }
        current
    }
}

#[derive(Default)]
pub(crate) struct Track {
    target: Option<bool>,
    travel: Option<Travel>,
    last_thumb_frame: Option<Instant>,
}

impl Track {
    fn sample_thumb(&mut self, target: bool, now: Instant, animate: bool) -> f32 {
        if let Some(previous) = self.last_thumb_frame.replace(now)
            && let Some(travel) = &mut self.travel
        {
            // A delayed draw must leave room for intermediate thumb positions.
            let maximum_step = travel.duration / 3 + Duration::from_nanos(1);
            travel.start += (now - previous).saturating_sub(maximum_step);
        }
        self.sample(target, SLOW, now, animate)
    }

    pub(super) fn settled(target: bool) -> Self {
        Self {
            target: Some(target),
            travel: None,
            last_thumb_frame: None,
        }
    }

    pub(super) fn focus(&mut self, focused: bool, window: &Window) -> f32 {
        let value = self.sample_with(
            focused,
            BASE,
            Instant::now(),
            !appearance::reduce_motion(),
            ease_out,
        );
        if self.travel.is_some() {
            window.request_animation_frame();
        }
        value
    }

    fn sample(&mut self, target: bool, duration: Duration, now: Instant, animate: bool) -> f32 {
        self.sample_with(target, duration, now, animate, smooth)
    }

    fn sample_with(
        &mut self,
        target: bool,
        duration: Duration,
        now: Instant,
        animate: bool,
        curve: fn(f32) -> f32,
    ) -> f32 {
        let end = u8::from(target) as f32;
        if !animate {
            self.travel = None;
        } else if let Some(prior) = self.target
            && prior != target
        {
            let from = self
                .travel
                .map_or(u8::from(prior) as f32, |t| t.position_with(now, curve));
            let duration = duration.mul_f32((end - from).abs());
            self.travel = (!duration.is_zero()).then_some(Travel {
                start: now,
                duration,
                from,
                to: end,
            });
        }
        self.target = Some(target);
        if self
            .travel
            .is_some_and(|t| now.duration_since(t.start) >= t.duration)
        {
            self.travel = None;
        }
        self.travel.map_or(end, |t| t.position_with(now, curve))
    }

    pub fn switch(&mut self, checked: bool, window: &Window) -> f32 {
        self.control(checked, 200, ease, window)
    }

    pub(crate) fn control(
        &mut self,
        target: bool,
        millis: u64,
        curve: fn(f32) -> f32,
        window: &Window,
    ) -> f32 {
        let fraction = self.sample_with(
            target,
            Duration::from_millis(millis),
            Instant::now(),
            !appearance::reduce_motion(),
            curve,
        );
        if self.travel.is_some() {
            window.request_animation_frame();
        }
        fraction
    }
}

#[derive(Default, Clone, Copy)]
pub struct EntryFrame {
    remaining: f32,
    offset: Pixels,
}

impl EntryFrame {
    pub fn apply<S: Styled>(self, element: S) -> S {
        if self.remaining == 0. {
            return element;
        }
        element
            .relative()
            .left(self.offset * self.remaining)
            .opacity(1. - self.remaining)
    }
}

#[derive(Default, Clone, Copy)]
pub struct PanelFrame {
    pub thumb: f32,
    pub disclosure: f32,
    pub page: EntryFrame,
    pub arrival: EntryFrame,
}

#[derive(Default)]
pub struct PanelMotion {
    initialized: bool,
    page: Option<PanelTab>,
    thumb: Track,
    disclosure: Track,
    entry: Option<Travel>,
    arriving: Option<Travel>,
}

impl PanelMotion {
    pub fn sample(&mut self, tab: Option<PanelTab>, expanded: bool, window: &Window) -> PanelFrame {
        let now = Instant::now();
        let animate = !appearance::reduce_motion() && self.initialized;
        if !animate || tab.is_none() {
            self.entry = None;
            self.arriving = None;
        } else if self.page != tab {
            let (distance, duration) = match (self.page, tab) {
                (None, _) => (SPACE_16, SLOW),
                (_, Some(PanelTab::Chat)) => (SPACE_32, SLOW),
                (Some(PanelTab::Info), Some(PanelTab::History)) => (SPACE_16, PAGE),
                _ => (-SPACE_16, PAGE),
            };
            let travel = Some(Travel {
                start: now,
                duration,
                from: distance.into(),
                to: 0.,
            });
            if self.page.is_none() {
                self.arriving = travel
            } else {
                self.entry = travel
            }
        }
        let between_tabs = matches!(self.page, Some(PanelTab::Info | PanelTab::History))
            && matches!(tab, Some(PanelTab::Info | PanelTab::History));
        let thumb =
            self.thumb
                .sample_thumb(tab == Some(PanelTab::History), now, animate && between_tabs);
        let disclosure = self.disclosure.sample(
            expanded,
            BASE,
            now,
            animate && self.page == Some(PanelTab::Info) && self.page == tab,
        );
        self.page = tab;
        self.initialized = true;
        let frame = |entry: &mut Option<Travel>| {
            let Some(t) = *entry else {
                return EntryFrame::default();
            };
            if now.duration_since(t.start) >= t.duration {
                *entry = None;
                return EntryFrame::default();
            }
            EntryFrame {
                remaining: 1. - t.fraction(now),
                offset: t.from.into(),
            }
        };
        let result = PanelFrame {
            thumb,
            disclosure,
            page: frame(&mut self.entry),
            arrival: frame(&mut self.arriving),
        };
        if self.entry.is_some()
            || self.arriving.is_some()
            || self.thumb.travel.is_some()
            || self.disclosure.travel.is_some()
        {
            window.request_animation_frame();
        }
        result
    }
}

pub fn disclosure_chevron(fraction: f32) -> gpui::Svg {
    gpui::svg()
        .path("forward")
        .size(DISCLOSURE_CHEVRON)
        .text_color(crate::appearance::rgb(Color::TextMuted))
        .with_transformation(gpui::Transformation::rotate(gpui::Radians(
            std::f32::consts::FRAC_PI_2 * fraction,
        )))
}

/// Begin timing after GPUI has prepared the overlay's first frame.
#[derive(Default)]
pub(crate) enum FrameStart {
    #[default]
    Pending,
    Awaiting(Rc<Cell<Option<Instant>>>),
    Started(Instant),
}

impl FrameStart {
    pub(crate) fn elapsed(&mut self, window: &Window) -> Duration {
        match self {
            Self::Pending => {
                let ready = Rc::new(Cell::new(None));
                *self = Self::Awaiting(ready.clone());
                window.on_next_frame(move |_, _| ready.set(Some(Instant::now())));
                Duration::ZERO
            }
            Self::Awaiting(ready) => {
                let Some(started) = ready.get() else {
                    return Duration::ZERO;
                };
                *self = Self::Started(started);
                started.elapsed()
            }
            Self::Started(started) => started.elapsed(),
        }
    }
}

pub struct DialogEntrance(Option<FrameStart>);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum DialogMotion {
    #[default]
    Modal,
    Sheet,
    Review,
}

impl DialogMotion {
    fn timing(self) -> (Duration, fn(f32) -> f32) {
        match self {
            Self::Modal => (SLOW, smooth),
            Self::Sheet => (BASE, smooth),
            Self::Review => (Duration::from_millis(140), ease_out),
        }
    }
}

impl DialogEntrance {
    pub fn new() -> Self {
        Self((!appearance::reduce_motion()).then(FrameStart::default))
    }

    pub fn sample(&mut self, window: &Window, motion: DialogMotion) -> (f32, f32) {
        if appearance::reduce_motion() {
            self.0 = None;
            return motion.frame(None);
        }
        let Some(clock) = &mut self.0 else {
            return motion.frame(None);
        };
        let elapsed = clock.elapsed(window);
        let (duration, _) = motion.timing();
        if elapsed >= duration.max(BASE) {
            self.0 = None;
            return motion.frame(None);
        }
        window.request_animation_frame();
        motion.frame(Some(elapsed))
    }
}

impl DialogMotion {
    fn frame(self, elapsed: Option<Duration>) -> (f32, f32) {
        let Some(elapsed) = elapsed else {
            return (1., 1.);
        };
        let (duration, easing) = self.timing();
        // The first draw may spend the entrance interval preparing its scene.
        let elapsed = elapsed.max(FIRST_DIALOG_FRAME);
        let backdrop = (elapsed.as_secs_f32() / BASE.as_secs_f32()).min(1.);
        (
            ease_out(backdrop),
            easing((elapsed.as_secs_f32() / duration.as_secs_f32()).min(1.)),
        )
    }
}

pub fn dialog_card_transform(progress: f32, motion: DialogMotion) -> PaintTransform {
    let (from_scale, from_y) = match motion {
        DialogMotion::Modal => (0.97, SPACE_8),
        DialogMotion::Sheet => (0.98, -SPACE_10),
        DialogMotion::Review => (0.98, SPACE_8),
    };
    PaintTransform::new(
        from_scale + (1. - from_scale) * progress,
        point(Pixels::ZERO, from_y * (1. - progress)),
        point(0.5, 0.5),
    )
}

#[derive(Default)]
pub(crate) struct SettingsPageMotion {
    page: Option<usize>,
    entrance: Option<FrameStart>,
}

impl SettingsPageMotion {
    pub(crate) fn sample(&mut self, page: usize, window: &Window) -> f32 {
        let changed = self.page.replace(page) != Some(page);
        if appearance::reduce_motion() {
            self.entrance = None;
        } else if changed {
            self.entrance = Some(FrameStart::default());
        }
        if let Some(clock) = &mut self.entrance {
            let elapsed = clock.elapsed(window);
            if elapsed < BASE {
                window.request_animation_frame();
                return smooth(elapsed.as_secs_f32() / BASE.as_secs_f32());
            }
            self.entrance = None;
        }
        1.
    }
}

pub(crate) fn settings_page_paint(progress: f32) -> PaintTransform {
    PaintTransform::new(
        1.,
        point(Pixels::ZERO, SPACE_4 * (1. - progress)),
        point(0., 0.),
    )
}

/// A branch owns travel only during an explicit disclosure. Logical expansion
/// still determines hit testing and the accessibility tree during a collapse.
#[derive(Default)]
pub struct BranchMotion {
    active: std::collections::HashMap<(String, String), Travel>,
}

impl BranchMotion {
    pub fn toggle(&mut self, key: &(String, String), open: bool) {
        let old = self.active.remove(key);
        if appearance::reduce_motion() {
            return;
        }
        let start = Instant::now();
        let to = u8::from(open) as f32;
        let from = old.map_or(1. - to, |t| t.position(start));
        let duration = BASE.mul_f32((to - from).abs());
        if !duration.is_zero() {
            self.active.insert(
                key.clone(),
                Travel {
                    start,
                    from,
                    to,
                    duration,
                },
            );
        }
    }

    pub fn update(&mut self, window: &Window) -> Instant {
        let now = Instant::now();
        if self.active.is_empty() {
            return now;
        }
        if appearance::reduce_motion() {
            self.active.clear();
        } else {
            self.active
                .retain(|_, t| now.duration_since(t.start) < t.duration);
            if !self.active.is_empty() {
                window.request_animation_frame();
            }
        }
        now
    }

    pub fn fraction(&self, key: &(String, String), open: bool, now: Instant) -> f32 {
        self.active
            .get(key)
            .map_or(u8::from(open) as f32, |t| t.position(now))
    }
}

pub(crate) fn toast_entry(card: gpui::Stateful<gpui::Div>, id: u64) -> gpui::AnyElement {
    use gpui::AnimationExt;
    if appearance::reduce_motion() {
        return card.into_any_element();
    }
    card.with_animation(
        ("toast-in", id),
        gpui::Animation::new(Duration::from_millis(160)).with_easing(smooth),
        |card, t| {
            card.paint_transform(PaintTransform::new(
                1.,
                point(Pixels::ZERO, SPACE_8 * (1. - t)),
                point(0., 0.),
            ))
            .opacity(t)
        },
    )
    .into_any_element()
}

pub(crate) const TOAST_EXIT: Duration = Duration::from_millis(220);

pub(crate) fn toast_exit(progress: f32) -> (f32, f32, f32) {
    let fade = (ease_out(progress) / 0.55).min(1.);
    (1. - smooth(progress), 16. * fade, 1. - fade)
}

pub(crate) fn operation_entry<S: Styled + IntoElement + 'static>(
    card: S,
    id: gpui::ElementId,
) -> gpui::AnyElement {
    rise(card, id, BASE, Duration::ZERO)
}

pub fn receipt<S: Styled + IntoElement + 'static>(card: S, checkpoint: String) -> gpui::AnyElement {
    rise(
        card,
        gpui::SharedString::from(checkpoint).into(),
        PAGE,
        Duration::ZERO,
    )
}

/// Suggestion rows rise as they appear, with the same 40 ms stagger as Info.
pub fn suggestion<S: Styled + IntoElement + 'static>(row: S, index: usize) -> gpui::AnyElement {
    rise(
        row,
        ("suggestion-entry", index).into(),
        BASE,
        Duration::from_millis(index.min(3) as u64 * 40),
    )
}

fn rise<S: Styled + IntoElement + 'static>(
    row: S,
    id: gpui::ElementId,
    duration: Duration,
    delay: Duration,
) -> gpui::AnyElement {
    use gpui::AnimationExt;
    if appearance::reduce_motion() {
        return row.into_any_element();
    }
    let total = duration + delay;
    row.with_animation(id, gpui::Animation::new(total), move |row, t| {
        let t = smooth((total.as_secs_f32() * t - delay.as_secs_f32()) / duration.as_secs_f32());
        row.relative().top(SPACE_6 * (1. - t)).opacity(t)
    })
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 0.004, "{actual} != {expected}");
    }

    #[test]
    fn folder_slide_matches_release_translation_and_opacity_keyframes() {
        // Sampled from linux-0.4.1 slideIn, using cubic-bezier(.2,0,0,1).
        for (slide, (dx, dy)) in [
            (FolderSlide::Left, (-14., 0.)),
            (FolderSlide::Right, (14., 0.)),
            (FolderSlide::InPlace, (0., 3.)),
        ] {
            for (progress, remaining, opacity) in [
                (0.00, 1.000000, 0.200000),
                (0.10, 0.843750, 0.325000),
                (0.25, 0.392780, 0.685776),
                (0.35, 0.248586, 0.801132),
                (0.50, 0.122166, 0.902267),
                (0.75, 0.024520, 0.980384),
                (1.00, 0.000000, 1.000000),
            ] {
                let frame = slide.position(progress);
                near(frame.0.into(), dx * remaining);
                near(frame.1.into(), dy * remaining);
                near(frame.2, opacity);
            }
        }
        for (progress, y, opacity) in [
            (0., 3., 0.25),
            (0.25, 1.17834, 0.705415),
            (0.5, 0.366498, 0.9083755),
            (1., 0., 1.),
        ] {
            let (_, actual_y, actual_opacity) = FolderSlide::Settle.position(progress);
            near(actual_y.into(), y);
            near(actual_opacity, opacity);
        }
    }

    #[test]
    fn operation_width_resumes_from_the_visible_width_with_shortened_reversals() {
        let mut width = ScalarTransition::default();
        let start = Instant::now();
        let sample = |width: &mut ScalarTransition, elapsed, value, reduced| {
            width.update(
                value,
                start + Duration::from_millis(elapsed),
                reduced,
                Duration::from_millis(120),
                |time| time,
            )
        };
        near(sample(&mut width, 0, 1., false), 0.);
        near(sample(&mut width, 30, 0., false), 0.25);
        near(sample(&mut width, 45, 1., false), 0.125);
        near(sample(&mut width, 75, 1., false), 0.375);
        near(sample(&mut width, 145, 1., false), 0.9583333);
        near(sample(&mut width, 150, 1., false), 1.);
        assert!(width.flight.is_none());
        near(sample(&mut width, 160, 0.3, false), 1.);
        near(sample(&mut width, 165, 0.3, true), 0.3);
        assert!(width.flight.is_none());
    }

    #[test]
    fn activity_and_reply_match_release_pop_and_ring_keyframes() {
        // Sampled from amplefile-dot-in and celebrateFinish in linux-0.4.1.
        for (t, entrance, reply_scale, ring_scale, ring_opacity) in [
            (0.00, 0.000000, 1.000000, 1.000000, 0.800000),
            (0.10, 0.365326, 1.267857, 1.312_5, 0.675000),
            (0.25, 0.748704, 1.362566, 2.214441, 0.314224),
            (0.35, 0.907097, 1.229464, 2.502829, 0.198868),
            (0.50, 1.028337, 1.112769, 2.755667, 0.097733),
            (0.75, 1.038666, 1.022634, 2.950_96, 0.019616),
            (1.00, 1.000000, 1.000000, 3.000000, 0.000000),
        ] {
            near(activity_pop(t), entrance);
            let (pop, ring, opacity) = reply_pop(t);
            near(pop, reply_scale);
            near(ring, ring_scale);
            near(opacity, ring_opacity);
        }
    }

    #[test]
    fn composer_menus_rise_from_below_while_downward_menus_enter_from_above() {
        assert_eq!(MENU_ENTRANCE.as_millis(), 150);
        assert_eq!(menu_frame(0., true), (SPACE_4, 0.));
        assert_eq!(menu_frame(0., false), (-SPACE_4, 0.));
        near(menu_frame(0.5, true).0.into(), 0.488666);
        assert_eq!(menu_frame(1., true), (Pixels::ZERO, 1.));
    }

    #[test]
    fn dialog_entrance_paints_motion_even_if_the_first_frame_takes_the_whole_interval() {
        for motion in [
            DialogMotion::Modal,
            DialogMotion::Sheet,
            DialogMotion::Review,
        ] {
            let (shade, card) = motion.frame(Some(Duration::ZERO));
            assert!(shade > 0. && shade < 1.);
            assert!(card > 0. && card < 1.);
            let (duration, _) = motion.timing();
            assert_eq!(motion.frame(Some(duration.max(BASE))), (1., 1.));
            assert_eq!(motion.frame(None), (1., 1.));
        }
    }

    #[test]
    fn overlay_motion_samples_match_the_tagged_keyframe_curves() {
        // Chrome's progress at fractions of the declared durations.
        for (time, smoothing, ease_out) in [
            (0.10, 0.156250, 0.160572),
            (0.25, 0.607220, 0.378138),
            (0.50, 0.877834, 0.684643),
            (0.75, 0.975480, 0.906535),
            (0.90, 0.996459, 0.982973),
        ] {
            let progress = smooth(time);
            let card = dialog_card_transform(progress, DialogMotion::Modal);
            near(card.scale, 0.97 + 0.03 * smoothing);
            near(f32::from(card.translation.y), 8. * (1. - smoothing));
            let sheet = dialog_card_transform(progress, DialogMotion::Sheet);
            near(sheet.scale, 0.98 + 0.02 * smoothing);
            near(f32::from(sheet.translation.y), -10. * (1. - smoothing));
            let (duration, easing) = DialogMotion::Review.timing();
            assert_eq!(duration.as_millis(), 140);
            let review = dialog_card_transform(easing(time), DialogMotion::Review);
            near(review.scale, 0.98 + 0.02 * ease_out);
            near(f32::from(review.translation.y), 8. * (1. - ease_out));
            let settings = settings_page_paint(progress);
            near(f32::from(settings.translation.y), 4. * (1. - smoothing));
            assert_eq!(settings.scale, 1.);
            let (menu, opacity) = menu_paint(time, false);
            near(menu.scale, 0.96 + 0.04 * smoothing);
            near(f32::from(menu.translation.y), -4. * (1. - smoothing));
            near(opacity, smoothing);

            let elapsed = DIALOG_EXIT.mul_f32(time);
            let (closing, opacity) = OverlayExit::Dialog
                .frame(elapsed, false)
                .expect("dialog moving");
            near(closing.scale, 1. - 0.02 * smoothing);
            near(f32::from(closing.translation.y), 4. * smoothing);
            near(opacity, 1. - ease_out);

            let menu = OverlayExit::Menu {
                origin: point(1., 1.),
            };
            let (closing, opacity) = menu
                .frame(Duration::from_millis(110).mul_f32(time), false)
                .expect("menu moving");
            near(closing.scale, 1. - 0.03 * ease_out);
            near(opacity, 1. - ease_out);
            assert_eq!(closing.origin, point(1., 1.));
            assert!(menu.frame(Duration::ZERO, true).is_none());
            assert!(OverlayExit::Dialog.frame(elapsed, true).is_none());

            let (height, x, opacity) = toast_exit(time);
            let fade = (ease_out / 0.55).min(1.);
            near(height, 1. - smoothing);
            near(x, 16. * fade);
            near(opacity, 1. - fade);
        }
    }

    #[test]
    fn tour_exit_rewinds_the_entry_easing_without_moving_the_body() {
        for (ms, expected) in [
            (18, 0.996459),
            (45, 0.975480),
            (90, 0.877834),
            (135, 0.607220),
        ] {
            let (transform, opacity) = OverlayExit::TourStep
                .frame(Duration::from_millis(ms), false)
                .expect("Tour body still visible");
            near(opacity, expected);
            assert_eq!(
                transform.translation,
                point(gpui::Pixels::ZERO, gpui::Pixels::ZERO)
            );
            assert_eq!(transform.scale, 1.);
        }
        assert!(OverlayExit::TourStep.frame(BASE, false).is_none());
        assert!(OverlayExit::TourStep.frame(Duration::ZERO, true).is_none());
    }

    #[test]
    fn indeterminate_progress_sweeps_from_outside_both_track_edges() {
        for (time, left) in [
            (0.0, -0.3),
            (0.1, -0.274361),
            (0.25, -0.132090),
            (0.5, 0.35),
            (0.75, 0.832090),
            (0.9, 0.974361),
            (1.0, 1.0),
        ] {
            near(operation_sweep(time), left);
        }
    }

    #[test]
    fn agent_pulse_and_work_step_match_the_release_between_keyframes() {
        // pop-pulse at 0, 120, 300, 600, 900 and 1200 ms.
        for (time, scale, opacity) in [
            (0., 1., 1.),
            (0.1, 0.979585, 0.946922),
            (0.25, 0.875, 0.675),
            (0.5, 0.75, 0.35),
            (0.75, 0.875, 0.675),
            (1., 1., 1.),
        ] {
            let (actual_scale, actual_opacity) = agent_activity_pulse(time);
            near(actual_scale, scale);
            near(actual_opacity, opacity);
        }
        // work-step-enter at 0, 45, 90, and 180 ms.
        for (time, y, opacity) in [
            (0., 2., 0.),
            (0.25, 0.785560, 0.607220),
            (0.5, 0.244332, 0.877834),
            (1., 0., 1.),
        ] {
            let (transform, actual_opacity) = work_step_frame(time);
            near(f32::from(transform.translation.y), y);
            near(actual_opacity, opacity);
        }
    }

    #[test]
    fn dialog_shade_fades_out_within_150_milliseconds_and_skips_reduced_motion() {
        assert_eq!(dialog_exit_opacity(Duration::ZERO, false), 1.);
        let mut previous = 1.;
        for millis in [30, 60, 90, 120, 149] {
            let elapsed = Duration::from_millis(millis);
            let opacity = dialog_exit_opacity(elapsed, false);
            assert!(opacity > 0. && opacity < previous);
            assert_eq!(dialog_exit_opacity(elapsed, true), 0.);
            previous = opacity;
        }
        assert_eq!(dialog_exit_opacity(Duration::from_millis(150), false), 0.);
    }

    #[test]
    fn reversing_retains_current_position_and_reduced_motion_cancels_travel() {
        let mut track = Track::default();
        let start = Instant::now();
        assert_eq!(track.sample(false, SLOW, start, true), 0.);
        assert_eq!(track.sample(true, SLOW, start, true), 0.);
        let midway = start + Duration::from_millis(65);
        let prior = track.sample(true, SLOW, midway, true);
        assert!((0.57..0.64).contains(&prior), "{prior}");
        assert_eq!(track.sample(false, SLOW, midway, true), prior);
        assert!(track.sample(false, SLOW, midway + Duration::from_millis(15), true) < prior);
        assert_eq!(
            track.sample(false, SLOW, midway + Duration::from_millis(16), false),
            0.
        );
        assert!(track.travel.is_none());
        assert_eq!(track.sample(false, SLOW, start + SLOW, true), 0.);
        assert!(track.travel.is_none());
    }

    #[test]
    fn panel_thumb_retains_intermediate_positions_after_a_delayed_frame() {
        let mut thumb = Track::default();
        let start = Instant::now();
        assert_eq!(thumb.sample_thumb(false, start, true), 0.);
        assert_eq!(thumb.sample_thumb(true, start, true), 0.);

        let delayed = start + SLOW * 2;
        let first = thumb.sample_thumb(true, delayed, true);
        let second = thumb.sample_thumb(true, delayed + SLOW / 3, true);
        assert!(0. < first && first < second && second < 1.);
        assert_eq!(thumb.sample_thumb(true, delayed + SLOW, true), 1.);
        assert!(thumb.travel.is_none());
        assert_eq!(thumb.sample_thumb(false, delayed + SLOW, false), 0.);
    }
}
