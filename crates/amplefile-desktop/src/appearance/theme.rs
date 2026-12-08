//! Original file-manager values from the shared 0.4.1 Finder stylesheet.
use gpui::{Pixels, Rgba, px, rgb};

pub const ACCENT: u32 = 0x0a64d6;
pub const ON_ACCENT: u32 = 0xffffff;
pub const DIALOG_RADIUS: Pixels = px(12.);
pub const CONTROL_RADIUS: Pixels = px(8.);
pub const SETTINGS_WIDTH: f32 = 880.;
pub const SETTINGS_HEIGHT: f32 = 640.;

#[derive(Clone, Copy)]
pub(super) struct Original {
    pub window: u32,
    pub sidebar: u32,
    pub panel: u32,
    pub card: u32,
    pub text: u32,
    pub secondary: u32,
    pub border: u32,
    pub button: u32,
    pub button_hover: u32,
    pub stripe: u32,
}

pub(super) const DARK: Original = Original {
    window: 0x1e1e21,
    sidebar: 0x28282c,
    panel: 0x19191c,
    card: 0x28282c,
    text: 0xf1f1f4,
    secondary: 0xadadb4,
    border: 0x323235,
    button: 0x3c3c41,
    button_hover: 0x47474c,
    stripe: 0x262629,
};
pub(super) const LIGHT: Original = Original {
    window: 0xffffff,
    sidebar: 0xf1f1f4,
    panel: 0xf5f5f7,
    card: 0xffffff,
    text: 0x1d1d1f,
    secondary: 0x5d5d62,
    border: 0xeaeaec,
    button: 0xffffff,
    button_hover: 0xf6f6f8,
    stripe: 0xf6f6f8,
};

pub fn modal_backdrop(light: bool, high_contrast: bool) -> Rgba {
    Rgba {
        a: if high_contrast {
            0.50
        } else if light {
            0.18
        } else {
            0.36
        },
        ..rgb(0)
    }
}
