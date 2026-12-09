//! Paint-only animation for a highlight crossing a run of monochrome glyphs.

use crate::{Bounds, Pixels, Rgba, ScaledPixels, SceneTransform};
use std::time::{Duration, Instant};

/// A linear highlight that travels across a horizontal run of glyphs.
#[derive(Clone, Copy, Debug)]
pub struct GlyphRamp {
    /// Bounds of the run in logical window coordinates.
    pub bounds: Bounds<Pixels>,
    /// Color at the center of the highlight.
    pub peak: Rgba,
    /// Center at the beginning and end of each cycle, in run widths from the left edge.
    pub centers: [f32; 2],
    /// Half-width of the highlight, in run widths.
    pub radius: f32,
    /// Time taken to complete a cycle.
    pub period: Duration,
    /// Monotonic origin of the cycle.
    pub start: Instant,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SceneGlyphRamp {
    pub bounds: Bounds<ScaledPixels>,
    pub peak: Rgba,
    pub centers: [f32; 2],
    pub radius: f32,
    pub period: Duration,
    pub start: Instant,
    pub visible: bool,
}

impl GlyphRamp {
    pub(crate) fn in_scene(self, scale: f32, opacity: f32) -> SceneGlyphRamp {
        SceneGlyphRamp {
            bounds: self.bounds.scale(scale),
            peak: Rgba { a: self.peak.a * opacity, ..self.peak },
            centers: self.centers,
            radius: self.radius,
            period: self.period,
            start: self.start,
            visible: false,
        }
    }
}

impl SceneGlyphRamp {
    pub fn is_valid(self) -> bool {
        !self.period.is_zero()
            && self.radius.is_finite()
            && self.radius > 0.
            && self.centers.iter().all(|center| center.is_finite())
            && self.centers[1] > self.centers[0]
            && self.bounds.size.width.0 > 0.
    }

    pub fn transformed(mut self, transform: SceneTransform) -> Self {
        self.bounds = transform.bounds(self.bounds);
        self
    }

    pub fn center(self, now: Instant) -> f32 {
        self.centers[0] + (self.centers[1] - self.centers[0]) * self.phase(now)
    }

    fn phase(self, now: Instant) -> f32 {
        let period = self.period.as_secs_f64();
        ((now.saturating_duration_since(self.start).as_secs_f64() % period) / period) as f32
    }

    pub fn next_sample(self, now: Instant) -> Option<Instant> {
        // Sample only while the highlight intersects the run. Always paint a
        // last, settled sample when it leaves. The clock still runs while it
        // is out of view, so the next pass keeps the original period.
        if !self.visible || !self.is_valid() {
            return None;
        }
        let [start, end] = self.centers;
        let travel = end - start;
        let enter = ((-self.radius - start) / travel).clamp(0., 1.);
        let leave = ((1. + self.radius - start) / travel).clamp(0., 1.);
        let phase = self.phase(now);
        let wait = if phase < enter {
            self.period.mul_f32(enter - phase)
        } else if phase < leave {
            self.period.mul_f32(leave - phase).min(Duration::from_millis(42))
        } else {
            self.period.mul_f32(1. + enter - phase)
        };
        Some(now + wait.max(Duration::from_millis(1)))
    }
}
