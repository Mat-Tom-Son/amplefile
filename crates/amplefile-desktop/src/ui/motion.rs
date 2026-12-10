//! Shared control timing from the Linux renderer.
use gpui::{PressTransition, StyleTransition};
use std::time::Duration;

pub const CONTROL_PRESS_SCALE: f32 = 0.96;
pub const FILE_MANAGER_PRESS_SCALE: f32 = 0.95;
pub const DISCLOSURE_MS: u64 = 180;
pub const DISCLOSURE_HOVER_MS: u64 = 120;

pub fn control_transition(reduced: bool, millis: u64, press: Option<f32>) -> StyleTransition {
    StyleTransition {
        duration: Duration::from_millis(millis),
        easing: ease_out,
        press: press.map(|scale| PressTransition {
            scale,
            down: Duration::from_millis(70),
            up: Duration::from_millis(160),
            easing: smooth,
        }),
        reduced,
    }
}

/// CSS cubic-bezier(.2, 0, 0, 1). Solve x(t) for the elapsed fraction before
/// evaluating y(t). Only intermediate frames need this calculation.
pub fn smooth(x: f32) -> f32 {
    bezier(x, (0.2, 0.), (0., 1.))
}

pub fn ease(t: f32) -> f32 {
    bezier(t, (0.25, 0.1), (0.25, 1.))
}

pub fn ease_out(t: f32) -> f32 {
    bezier(t, (0., 0.), (0.58, 1.))
}

pub fn bezier(x: f32, first: (f32, f32), second: (f32, f32)) -> f32 {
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
