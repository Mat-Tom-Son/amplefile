//! File-window motion follows the release's durations and smooth easing curve.
//! State lives with the panel so updates to its contents do not replay its entry.
use crate::appearance::theme::Color;
use crate::{appearance, chat::PanelTab};
use gpui::{Window, prelude::*, px};
use std::time::{Duration, Instant};

const BASE: Duration = Duration::from_millis(180);
const PAGE: Duration = Duration::from_millis(240);
const SLOW: Duration = Duration::from_millis(260);
pub(crate) const DIALOG_EXIT: Duration = Duration::from_millis(150);

pub(crate) fn dialog_exit_opacity(elapsed: Duration, reduced: bool) -> f32 {
    if reduced {
        return 0.;
    }
    let remaining = 1. - (elapsed.as_secs_f32() / DIALOG_EXIT.as_secs_f32()).min(1.);
    1. - bezier(1. - remaining, (0., 0.), (0.58, 1.))
}

/// CSS cubic-bezier(.2, 0, 0, 1). Solve x(t) for the elapsed fraction before
/// evaluating y(t). Only intermediate frames need this calculation.
fn smooth(x: f32) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    bezier(x, (0.2, 0.), (0., 1.))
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
        .size(px(13.))
        .text_color(crate::appearance::rgb(Color::TextMuted))
        .opacity(opacity)
        .with_transformation(gpui::Transformation::scale(gpui::size(scale, scale)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FolderSlide {
    Left,
    Right,
    InPlace,
}

impl FolderSlide {
    pub fn between(from: &std::path::Path, to: &std::path::Path) -> Option<Self> {
        if from == to {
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
        contents.relative().left(px(x)).top(px(y)).opacity(opacity)
    }

    fn position(self, fraction: f32) -> (f32, f32, f32) {
        let remaining = 1. - smooth(fraction);
        let (x, y) = match self {
            Self::Left => (-14., 0.),
            Self::Right => (14., 0.),
            Self::InPlace => (0., 3.),
        };
        (x * remaining, y * remaining, 1. - 0.8 * remaining)
    }
}

pub fn menu_entrance(started: Instant, window: &Window) -> (f32, f32) {
    let opacity = smooth(fraction(started, 150, window));
    ((opacity - 1.) * 4., opacity)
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
        self.from + (self.to - self.from) * self.fraction(now)
    }
}

#[derive(Default)]
struct Track {
    target: Option<bool>,
    travel: Option<Travel>,
}

impl Track {
    fn sample(&mut self, target: bool, duration: Duration, now: Instant, animate: bool) -> f32 {
        let end = u8::from(target) as f32;
        if !animate {
            self.travel = None;
        } else if let Some(prior) = self.target
            && prior != target
        {
            let from = self
                .travel
                .map_or(u8::from(prior) as f32, |t| t.position(now));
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
        self.travel.map_or(end, |t| t.position(now))
    }
}

#[derive(Default, Clone, Copy)]
pub struct EntryFrame {
    remaining: f32,
    offset: f32,
}

impl EntryFrame {
    pub fn apply<S: Styled>(self, element: S) -> S {
        if self.remaining == 0. {
            return element;
        }
        element
            .relative()
            .left(px(self.offset * self.remaining))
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
                (None, _) => (16., SLOW),
                (_, Some(PanelTab::Chat)) => (32., SLOW),
                (Some(PanelTab::Info), Some(PanelTab::History)) => (16., PAGE),
                _ => (-16., PAGE),
            };
            let travel = Some(Travel {
                start: now,
                duration,
                from: distance,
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
        let thumb = self.thumb.sample(
            tab == Some(PanelTab::History),
            SLOW,
            now,
            animate && between_tabs,
        );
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
                offset: t.from,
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
        .size(px(12.))
        .text_color(crate::appearance::rgb(Color::TextMuted))
        .with_transformation(gpui::Transformation::rotate(gpui::Radians(
            std::f32::consts::FRAC_PI_2 * fraction,
        )))
}

/// Start at the first frame so preparing the dialog does not consume its entrance.
pub enum DialogEntrance {
    FirstFrame,
    Moving(Instant),
    Settled,
}

impl DialogEntrance {
    pub fn new() -> Self {
        if appearance::reduce_motion() {
            Self::Settled
        } else {
            Self::FirstFrame
        }
    }

    pub fn sample(&mut self, window: &Window) -> (f32, f32) {
        if matches!(self, Self::Settled) {
            return (1., 1.);
        }
        let now = Instant::now();
        let started = match *self {
            Self::Moving(start) => start,
            _ => now,
        };
        let elapsed = now.duration_since(started);
        if appearance::reduce_motion() || elapsed >= SLOW {
            *self = Self::Settled;
            return (1., 1.);
        }
        *self = Self::Moving(started);
        window.request_animation_frame();
        let backdrop = (elapsed.as_secs_f32() / BASE.as_secs_f32()).min(1.);
        let alpha = bezier(backdrop, (0., 0.), (0.58, 1.));
        (alpha, smooth(elapsed.as_secs_f32() / SLOW.as_secs_f32()))
    }
}

pub fn settings_page() -> gpui::Animation {
    gpui::Animation::new(BASE).with_easing(smooth)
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
        row.relative().top(px(6. * (1. - t))).opacity(t)
    })
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_navigation_enters_from_the_direction_of_travel() {
        use std::path::Path;
        let root = Path::new("/fixtures");
        let child = root.join("Child");
        let sibling = Path::new("/sibling");
        assert_eq!(FolderSlide::between(root, root), None);
        for (from, to, expected) in [
            (root, child.as_path(), (14., 0.)),
            (child.as_path(), root, (-14., 0.)),
            (root, sibling, (0., 3.)),
        ] {
            let slide = FolderSlide::between(from, to).unwrap();
            let (x, y, opacity) = slide.position(0.);
            assert_eq!((x, y), expected);
            assert!((opacity - 0.2).abs() < f32::EPSILON);
            let (x, y, opacity) = slide.position(0.5);
            assert!(x.abs() <= expected.0.abs() && y.abs() <= expected.1.abs());
            assert!(opacity > 0.8 && opacity < 1.);
            assert_eq!(slide.position(1.), (0., 0., 1.));
        }
    }

    #[test]
    fn activity_pop_overshoots_and_the_reply_ring_finishes_invisible() {
        assert_eq!(activity_pop(0.), 0.);
        assert!(activity_pop(0.65) > 1.);
        assert_eq!(activity_pop(1.), 1.);
        assert_eq!(reply_pop(0.), (1., 1., 0.8));
        let peak = (0..=100)
            .map(|frame| reply_pop(frame as f32 / 100.).0)
            .fold(1., f32::max);
        assert!(peak > 1.59 && peak <= 1.6);
        assert_eq!(reply_pop(1.), (1., 3., 0.));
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
}
