//! The same native colors, text size and spacing apply across file windows.
use super::*;
use serde::{Deserialize, Serialize};
use std::cell::Cell;
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    System,
    Light,
    #[default]
    Dark,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Density {
    Compact,
    #[default]
    Standard,
    Spacious,
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextSize {
    Compact,
    #[default]
    Standard,
    Comfortable,
    Large,
}
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub mode: Mode,
    pub density: Density,
    pub text: TextSize,
}
thread_local! { static STYLE:Cell<Appearance>=Cell::new(Appearance::default()); static LIGHT:Cell<bool>=const{Cell::new(false)}; }
pub fn settings() -> Appearance {
    STYLE.get()
}
pub fn row_height() -> f32 {
    match settings().density {
        Density::Compact => 23.,
        Density::Standard => 26.,
        Density::Spacious => 33.,
    }
}
pub fn text_size() -> f32 {
    match settings().text {
        TextSize::Compact => 12.,
        TextSize::Standard => 13.,
        TextSize::Comfortable => 14.5,
        TextSize::Large => 16.,
    }
}
pub fn rgb(color: u32) -> gpui::Rgba {
    gpui::rgb(if !LIGHT.get() {
        color
    } else {
        match color {
            0x19191d => 0xf9fafc,
            0x202024 => 0xffffff,
            0x27272a | 0x28282d | 0x23292a => 0xeceef1,
            0x27272b | 0x29292d | 0x242428 => 0xf2f3f5,
            0x2e2e33 | 0x44444c | 0x46464c => 0xdfe2e7,
            0x37373c | 0x37383c => 0xcdd0d5,
            0x365b82 | 0x3d546b | 0x354b69 => 0xafd2f4,
            0xf1f1f3 | 0xf0f0f2 | 0xebeded | 0xe9e9ed => 0x20232b,
            0xaaaab4 | 0xaaaab2 => 0x565b65,
            0x55adff => 0x1263ae,
            0x515158 | 0x55555c => 0xc7cbd1,
            0xffa39f | 0xf4a7a7 => 0x9c2033,
            other => other,
        }
    })
}
fn apply(preference: Appearance, cx: &mut App) {
    STYLE.set(preference);
    let light = match preference.mode {
        Mode::Light => true,
        Mode::Dark => false,
        Mode::System => matches!(
            cx.window_appearance(),
            gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
        ),
    };
    LIGHT.set(light);
    gpui_component::Theme::change(
        if light {
            gpui_component::ThemeMode::Light
        } else {
            gpui_component::ThemeMode::Dark
        },
        None,
        cx,
    );
    cx.refresh_windows()
}
pub fn load(state: &Path, cx: &mut App) {
    let preference = crate::preferences::read(&state.join("native-window/appearance.json"))
        .ok()
        .flatten()
        .unwrap_or_default();
    apply(preference, cx)
}
pub fn refresh_system(cx: &mut App) {
    let preference = settings();
    if preference.mode == Mode::System {
        apply(preference, cx)
    }
}
pub fn save(state: &Path, preference: Appearance, cx: &mut App) -> std::io::Result<()> {
    crate::preferences::write(&state.join("native-window/appearance.json"), &preference)?;
    apply(preference, cx);
    Ok(())
}
