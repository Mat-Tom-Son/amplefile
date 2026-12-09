//! Opt-in interpolation after GPUI resolves focus, hover, and active styles.
use crate::{BackgroundTag, BoxShadow, Fill, Hsla, Rgba, Style, Window, px};
use std::time::{Duration, Instant};

/// Timing for interpolating the paint properties of an interactive element.
#[derive(Clone, Copy)]
pub struct StyleTransition {
    /// Duration for background, foreground, border, shadow, opacity, and brightness changes.
    pub duration: Duration,
    /// Maps an elapsed fraction to the interpolation fraction.
    pub easing: fn(f32) -> f32,
    /// Optional scale feedback for a primary-button press.
    pub press: Option<PressTransition>,
    /// Apply target values immediately and cancel any active transitions.
    pub reduced: bool,
}

/// Paint-only scale during a press.
#[derive(Clone, Copy)]
pub struct PressTransition {
    /// Scale while held.
    pub scale: f32,
    /// Duration when pressing.
    pub down: Duration,
    /// Duration when releasing.
    pub up: Duration,
    /// Maps an elapsed fraction to the interpolation fraction.
    pub easing: fn(f32) -> f32,
}

#[derive(Default)]
pub(super) struct StyleTransitionState {
    inset: Option<Box<Track<crate::InsetOutline>>>,
    background: Option<Track<Option<Hsla>>>,
    foreground: Option<Track<Option<Hsla>>>,
    border: Option<Track<Option<Hsla>>>,
    opacity: Option<Track<f32>>,
    scale: Option<Track<f32>>,
    brightness: Option<Track<f32>>,
    shadows: Option<Box<[Option<Track<BoxShadow>>]>>,
}

impl StyleTransitionState {
    pub(super) fn apply(
        &mut self,
        style: &mut Style,
        inherited_color: Hsla,
        pressed: bool,
        timing: StyleTransition,
        window: &Window,
    ) -> f32 {
        let now = Instant::now();
        let mut active = false;
        let duration = if timing.reduced {
            Duration::ZERO
        } else {
            timing.duration
        };
        let background = style.background.as_ref().and_then(Fill::color);
        if background.is_none_or(|fill| fill.tag == BackgroundTag::Solid) {
            let mut color = background.map(|fill| fill.solid);
            active |= sample(
                &mut self.background,
                &mut color,
                now,
                duration,
                timing.easing,
                blend_color,
            );
            style.background = color.map(Fill::from);
        } else {
            self.background = None;
        }
        let mut foreground = Some(style.text.color.unwrap_or(inherited_color));
        active |= sample(
            &mut self.foreground,
            &mut foreground,
            now,
            duration,
            timing.easing,
            blend_color,
        );
        if style.text.color.is_some() || foreground != Some(inherited_color) {
            style.text.color = foreground;
        }
        active |= sample(
            &mut self.border,
            &mut style.border_color,
            now,
            duration,
            timing.easing,
            blend_color,
        );
        let had_style = self.opacity.is_some();
        if !style.box_shadow.is_empty() || self.shadows.is_some() {
            active |= self.sample_shadows(
                &mut style.box_shadow,
                now,
                duration,
                timing.easing,
                had_style,
            );
        }
        if style.paint_brightness.is_some() || self.brightness.is_some() {
            if had_style && self.brightness.is_none() {
                self.brightness = Some(Track {
                    target: 1.,
                    flight: None,
                });
            }
            let mut brightness = style.paint_brightness.unwrap_or(1.);
            active |= sample(
                &mut self.brightness,
                &mut brightness,
                now,
                duration,
                timing.easing,
                lerp,
            );
            style.paint_brightness = (brightness != 1.).then_some(brightness);
        }
        let mut opacity = style.opacity.unwrap_or(1.);
        active |= sample(
            &mut self.opacity,
            &mut opacity,
            now,
            duration,
            timing.easing,
            lerp,
        );
        if style.opacity.is_some() || opacity != 1. {
            style.opacity = Some(opacity);
        }
        if style.inset_outline.is_some() || self.inset.is_some() {
            let has_outline = style.inset_outline.is_some();
            let mut outline = style.inset_outline.as_deref().copied().unwrap_or_default();
            let track = self.inset.get_or_insert_with(|| {
                Box::new(Track {
                    target: crate::InsetOutline::default(),
                    flight: None,
                })
            });
            let moving = sample_track(
                track,
                &mut outline,
                now,
                duration,
                timing.easing,
                |from, to, t| crate::InsetOutline {
                    width: from.width + (to.width - from.width) * t,
                    color: blend_color(Some(from.color), Some(to.color), t).unwrap_or_default(),
                },
            );
            active |= moving;
            if !moving && !has_outline {
                self.inset = None;
            } else if let Some(target) = style.inset_outline.as_mut() {
                **target = outline;
            } else {
                style.inset_outline = Some(Box::new(outline));
            }
        }
        let mut scale = 1.;
        if let Some(press) = timing.press {
            let duration = if timing.reduced {
                Duration::ZERO
            } else if pressed {
                press.down
            } else {
                press.up
            };
            if pressed {
                scale = press.scale;
            }
            active |= sample(
                &mut self.scale,
                &mut scale,
                now,
                duration,
                press.easing,
                lerp,
            );
        } else {
            self.scale = None;
        }
        if active {
            window.request_animation_frame();
        }
        scale
    }

    fn sample_shadows(
        &mut self,
        shadows: &mut Vec<BoxShadow>,
        now: Instant,
        duration: Duration,
        ease: fn(f32) -> f32,
        had_style: bool,
    ) -> bool {
        let count = shadows.len();
        let mut tracks = self.shadows.take().map(Vec::from).unwrap_or_default();
        tracks.resize_with(count.max(tracks.len()), || None);
        let mut active = false;
        for (index, track) in tracks.iter_mut().enumerate() {
            let mut value = shadows.get(index).copied().unwrap_or_else(empty_shadow);
            if had_style && track.is_none() {
                *track = Some(Track {
                    target: empty_shadow(),
                    flight: None,
                });
            }
            active |= sample(track, &mut value, now, duration, ease, blend_shadow);
            if index < count {
                shadows[index] = value;
            } else if value.color.a > 0. {
                shadows.push(value);
            }
        }
        if !active {
            tracks.truncate(count);
        }
        self.shadows = (!tracks.is_empty()).then(|| tracks.into_boxed_slice());
        active
    }
}

struct Track<T> {
    target: T,
    flight: Option<Flight<T>>,
}

struct Flight<T> {
    started: Instant,
    duration: Duration,
    from: T,
    reversing_start: T,
    shortening: f32,
}

impl<T> Flight<T> {
    fn progress(&self, now: Instant, ease: fn(f32) -> f32) -> f32 {
        ease((now.duration_since(self.started).as_secs_f32() / self.duration.as_secs_f32()).min(1.))
    }
}

fn sample<T: Copy + PartialEq>(
    track: &mut Option<Track<T>>,
    value: &mut T,
    now: Instant,
    duration: Duration,
    ease: fn(f32) -> f32,
    interpolate: impl Fn(T, T, f32) -> T,
) -> bool {
    let track = track.get_or_insert(Track {
        target: *value,
        flight: None,
    });
    sample_track(track, value, now, duration, ease, interpolate)
}

fn sample_track<T: Copy + PartialEq>(
    track: &mut Track<T>,
    value: &mut T,
    now: Instant,
    duration: Duration,
    ease: fn(f32) -> f32,
    interpolate: impl Fn(T, T, f32) -> T,
) -> bool {
    if duration.is_zero() {
        track.flight = None;
        track.target = *value;
        return false;
    }
    if let Some(flight) = &track.flight
        && now.duration_since(flight.started) >= flight.duration
    {
        track.flight = None;
    }
    if *value != track.target {
        let old_target = track.target;
        track.target = *value;
        let mut from = old_target;
        let mut reversing_start = old_target;
        let mut shortening = 1.;
        if let Some(flight) = &track.flight {
            let progress = flight.progress(now, ease);
            from = interpolate(flight.from, old_target, progress);
            if *value == flight.reversing_start {
                // CSS Transitions 3.1: reverse from the visible value and shorten
                // the new transition by the fraction traversed on this flight.
                shortening = (progress * flight.shortening + (1. - flight.shortening))
                    .abs()
                    .min(1.);
            } else {
                reversing_start = from;
            }
        }
        let duration = duration.mul_f32(shortening);
        track.flight = (from != *value && !duration.is_zero()).then_some(Flight {
            started: now,
            duration,
            from,
            reversing_start,
            shortening,
        });
    }
    if let Some(flight) = &track.flight {
        *value = interpolate(flight.from, track.target, flight.progress(now, ease));
        true
    } else {
        false
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn empty_shadow() -> BoxShadow {
    BoxShadow {
        color: Hsla::default(),
        offset: Default::default(),
        blur_radius: px(0.),
        spread_radius: px(0.),
    }
}

fn blend_shadow(a: BoxShadow, b: BoxShadow, t: f32) -> BoxShadow {
    BoxShadow {
        color: blend_color(Some(a.color), Some(b.color), t).unwrap_or_default(),
        offset: a.offset + (b.offset - a.offset) * t,
        blur_radius: a.blur_radius + (b.blur_radius - a.blur_radius) * t,
        spread_radius: a.spread_radius + (b.spread_radius - a.spread_radius) * t,
    }
}

fn blend_color(a: Option<Hsla>, b: Option<Hsla>, t: f32) -> Option<Hsla> {
    let a = a.map(Rgba::from).unwrap_or_default();
    let b = b.map(Rgba::from).unwrap_or_default();
    let alpha = lerp(a.a, b.a, t);
    (alpha > 0.).then(|| {
        Rgba {
            r: lerp(a.r * a.a, b.r * b.a, t) / alpha,
            g: lerp(a.g * a.a, b.g * b.a, t) / alpha,
            b: lerp(a.b * a.a, b.b * b.a, t) / alpha,
            a: alpha,
        }
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversal_uses_the_visible_value_and_shortens_release_travel() {
        let start = Instant::now();
        let duration = Duration::from_millis(100);
        let mut track = None;
        let step = |track: &mut _, at, mut target| {
            let active = sample(
                track,
                &mut target,
                start + Duration::from_millis(at),
                duration,
                |t| t,
                lerp,
            );
            (target, active)
        };
        assert_eq!(step(&mut track, 0, 1.), (1., false));
        assert_eq!(step(&mut track, 2, 0.), (1., true));
        assert_eq!(step(&mut track, 27, 1.), (0.75, true));
        assert_eq!(step(&mut track, 39, 1.), (0.87, true));
        assert_eq!(step(&mut track, 52, 1.), (1., false));
    }
}
