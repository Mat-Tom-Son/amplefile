//! File-window motion follows the release's durations and smooth easing curve.
//! State lives with the panel so updates to its contents do not replay its entry.
use crate::appearance::theme::Color;
use crate::{appearance, chat::PanelTab};
use gpui::{Window, prelude::*, px};
use std::time::{Duration, Instant};

const BASE: Duration = Duration::from_millis(180);
const PAGE: Duration = Duration::from_millis(240);
const SLOW: Duration = Duration::from_millis(260);
const FIRST_DIALOG_FRAME: Duration = Duration::from_millis(16);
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

const MENU_ENTRANCE: Duration = Duration::from_millis(150);

fn menu_frame(progress: f32, opens_up: bool) -> (f32, f32) {
    let opacity = smooth(progress);
    let from = if opens_up { 4. } else { -4. };
    (from * (1. - opacity), opacity)
}

pub fn menu_entrance(started: Instant, window: &Window) -> (f32, f32) {
    menu_frame(
        fraction(started, MENU_ENTRANCE.as_millis() as u64, window),
        false,
    )
}

pub fn composer_menu(surface: gpui::Div, cx: &gpui::App) -> gpui::AnyElement {
    use gpui::AnimationExt;
    use gpui_component::StyledExt;
    let surface = gpui::div().popover_style(cx).p_3().child(surface);
    if appearance::reduce_motion() {
        return surface.into_any_element();
    }
    surface
        .with_animation(
            "composer-menu-rise",
            gpui::Animation::new(MENU_ENTRANCE),
            |surface, t| {
                let (top, opacity) = menu_frame(t, true);
                surface.relative().top(px(top)).opacity(opacity)
            },
        )
        .into_any_element()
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
        let frame = self.frame(Instant::now(), appearance::reduce_motion());
        if matches!(self, Self::Moving(_)) {
            window.request_animation_frame();
        }
        frame
    }

    fn frame(&mut self, now: Instant, reduced: bool) -> (f32, f32) {
        if reduced || matches!(self, Self::Settled) {
            *self = Self::Settled;
            return (1., 1.);
        }
        let started = match *self {
            Self::Moving(start) => start,
            _ => now,
        };
        let elapsed = now.duration_since(started);
        if elapsed >= SLOW {
            *self = Self::Settled;
            return (1., 1.);
        }
        *self = Self::Moving(started);
        // The first draw may spend the whole interval preparing and presenting
        // this scene. Put visible motion into that frame.
        let elapsed = elapsed.max(FIRST_DIALOG_FRAME);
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
                near(frame.0, dx * remaining);
                near(frame.1, dy * remaining);
                near(frame.2, opacity);
            }
        }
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
        assert_eq!(menu_frame(0., true), (4., 0.));
        assert_eq!(menu_frame(0., false), (-4., 0.));
        near(menu_frame(0.5, true).0, 0.488666);
        assert_eq!(menu_frame(1., true), (0., 1.));
    }

    #[test]
    fn dialog_entrance_paints_motion_even_if_the_first_frame_takes_the_whole_interval() {
        let first_paint = Instant::now();
        let mut normal = DialogEntrance::FirstFrame;
        let (shade, card) = normal.frame(first_paint, false);
        assert!(shade > 0. && shade < 1.);
        assert!(card > 0. && card < 1.);
        assert_eq!(normal.frame(first_paint + SLOW, false), (1., 1.));

        let mut reduced = DialogEntrance::FirstFrame;
        assert_eq!(reduced.frame(first_paint, true), (1., 1.));
        assert_eq!(reduced.frame(first_paint + SLOW, false), (1., 1.));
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
