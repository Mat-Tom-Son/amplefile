//! Machine-local Appearance and the semantic colors used by each native window.
use super::*;
use std::{
    cell::{Cell, RefCell},
    io,
    path::Path,
};
pub(super) mod legacy;
pub mod model;
mod palettes;
pub mod store;
use amplefile_core::{AccentRoles, mix_color, resolve_accent_roles};
use amplefile_platform::DeviceAppearance as Device;
pub use model::*;
use palettes::Ground;
#[derive(Clone, Copy)]
struct Colors {
    light: bool,
    ground: Ground,
    roles: AccentRoles,
    chosen: u32,
}
impl Colors {
    fn new(p: Appearance, light: bool, device: Device) -> Self {
        let ground = p.palette.ground(light);
        let chosen = match p.accent {
            Accent::Hex(v) => v,
            Accent::System => device
                .accent
                .unwrap_or(if light { 0x0b6fd6 } else { 0x1ea0ff }),
        };
        let roles = resolve_accent_roles(chosen, ground.surface, light);
        Self {
            light,
            ground,
            roles,
            chosen,
        }
    }
}
#[derive(Clone, Copy)]
struct Fonts {
    ui: &'static str,
    reading: &'static str,
    strong: &'static str,
    code: &'static str,
}

thread_local! {
    static STYLE:Cell<Appearance>=Cell::new(Appearance::default());
    static COLORS:Cell<Colors>=Cell::new(Colors::new(Appearance::default(),false,Device::default()));
    static DEVICE:Cell<Device>=const{Cell::new(Device{contrast:false,motion:false,opaque:false,accent:None})};
    static FILES:Cell<[Option<Stamp>;2]>=const{Cell::new([None,None])};
    static PRESET_REVISION:Cell<u64>=const{Cell::new(0)};
    static REVISION:Cell<u64>=const{Cell::new(0)};
    static FONTS:RefCell<Vec<String>>=const{RefCell::new(Vec::new())};
    static RESOLVED:Cell<Fonts>=const{Cell::new(Fonts{ui:".SystemUIFont", reading:".SystemUIFont", strong:".SystemUIFont", code:"monospace"})};
    static ISSUE:RefCell<Option<String>>=const{RefCell::new(None)};
}
pub fn settings() -> Appearance {
    STYLE.get()
}
pub fn revision() -> u64 {
    REVISION.get()
}
pub fn issue() -> Option<String> {
    ISSUE.with_borrow(Clone::clone)
}
pub fn interface_family() -> &'static str {
    RESOLVED.get().ui
}
pub fn reading_family() -> &'static str {
    RESOLVED.get().reading
}
pub fn strong_reading_family() -> &'static str {
    RESOLVED.get().strong
}
pub fn code_family() -> &'static str {
    RESOLVED.get().code
}
fn text_scale() -> f32 {
    match settings().text {
        TextSize::Compact => 0.92,
        TextSize::Standard => 1.,
        TextSize::Comfortable => 1.08,
        TextSize::Large => 1.2,
    }
}
pub fn row_height() -> f32 {
    26. * text_scale()
        * match settings().density {
            Density::Compact => 0.86,
            Density::Standard => 1.,
            Density::Spacious => 1.2,
        }
}
pub fn text_size() -> f32 {
    13. * text_scale()
}
pub fn reading_size() -> f32 {
    f32::from(settings().reading_size) - 2.
}
pub fn reading_leading() -> f32 {
    reading_size()
        * match settings().spacing {
            Spacing::Tight => 1.45,
            Spacing::Standard => 1.55,
            Spacing::Relaxed => 1.85,
        }
}
pub fn paragraph_gap() -> f32 {
    reading_size()
        * match settings().spacing {
            Spacing::Tight => 0.65,
            Spacing::Standard => 0.7,
            Spacing::Relaxed => 1.2,
        }
}
pub fn chat_width() -> f32 {
    match settings().measure {
        Measure::Focused => 600.,
        Measure::Standard => 760.,
        Measure::Wide => 1100.,
    }
}
pub fn quiet_messages() -> bool {
    settings().messages == Messages::Quiet
}
pub fn current_step_only() -> bool {
    settings().chat_steps == ChatSteps::Current
}
pub fn reduce_motion() -> bool {
    settings().motion == Motion::Reduce || DEVICE.get().motion
}
pub fn opaque() -> bool {
    settings().transparency == Transparency::Opaque || DEVICE.get().opaque
}
pub fn sidebar_color() -> gpui::Rgba {
    let mut color = rgb(0x27272a);
    if !opaque() {
        color.a = 0.94;
    }
    color
}
pub fn accent_roles() -> AccentRoles {
    COLORS.get().roles
}
pub fn is_light() -> bool {
    COLORS.get().light
}
pub fn chat_bubble() -> gpui::Rgba {
    if quiet_messages() {
        return rgb(0x2e2e33);
    }
    let colors = COLORS.get();
    let accent = if settings().accent == Accent::System && DEVICE.get().accent.is_none() {
        0x0a64d6
    } else {
        colors.chosen
    };
    let mut tint = gpui::rgb(accent);
    tint.a = if colors.light { 0.14 } else { 0.30 };
    tint
}
pub fn rgb(c: u32) -> gpui::Rgba {
    gpui::rgb(token(c))
}
fn token(c: u32) -> u32 {
    let p = settings();
    let d = DEVICE.get();
    let colors = COLORS.get();
    let g = colors.ground;
    let light = colors.light;
    let original = p.palette == Palette::Original;
    let contrast = p.contrast == Contrast::More || d.contrast;
    let fg = if original {
        if light { 0x20232b } else { 0xf1f1f3 }
    } else {
        g.text
    };
    let muted = if original {
        if light { 0x565b65 } else { 0xaaaab4 }
    } else {
        g.muted
    };
    let base = if original {
        if light { 0xffffff } else { 0x202024 }
    } else {
        g.surface
    };
    match c {
        0xaaaab4 | 0xaaaab2 => {
            if contrast {
                fg
            } else {
                muted
            }
        }
        0x37373c | 0x37383c if contrast => mix_color(fg, base, 0.32),
        0x55adff if p.accent != Accent::System || d.accent.is_some() => colors.roles.text,
        0x365b82 | 0x3d546b | 0x354b69 | 0x3486d8
            if p.accent != Accent::System || d.accent.is_some() =>
        {
            colors.chosen
        }
        0xf1f1f3 | 0xf0f0f2 | 0xebeded | 0xe9e9ed => fg,
        0x19191d if !original => {
            if light {
                g.subtle
            } else {
                g.canvas
            }
        }
        0x202024 if !original => g.surface,
        0x27272a | 0x28282d | 0x23292a if !original => {
            if light {
                g.canvas
            } else {
                g.subtle
            }
        }
        0x27272b | 0x29292d | 0x242428 if !original => {
            if light {
                g.subtle
            } else {
                mix_color(g.text, g.surface, 0.035)
            }
        }
        0x2e2e33 | 0x44444c | 0x46464c | 0x515158 | 0x55555c if !original => g.hover,
        0x37373c | 0x37383c if !original => g.border,
        _ if !light => c,
        0x19191d => 0xf9fafc,
        0x202024 => 0xffffff,
        0x27272a | 0x28282d | 0x23292a => 0xeceef1,
        0x27272b | 0x29292d | 0x242428 => 0xf2f3f5,
        0x2e2e33 | 0x44444c | 0x46464c => 0xdfe2e7,
        0x37373c | 0x37383c => 0xcdd0d5,
        0x365b82 | 0x3d546b | 0x354b69 => 0xafd2f4,
        0x55adff => 0x1263ae,
        0x515158 | 0x55555c => 0xc7cbd1,
        0xffa39f | 0xf4a7a7 => 0x9c2033,
        other => other,
    }
}
pub fn selection_text() -> u32 {
    let c = COLORS.get();
    if settings().accent != Accent::System || DEVICE.get().accent.is_some() {
        c.roles.on_chosen
    } else {
        token(0xf1f1f3)
    }
}
fn fonts(p: Appearance, cx: &App) -> Fonts {
    FONTS.with_borrow_mut(|available| {
        if available.is_empty() {
            *available = cx.text_system().all_font_names();
        }
        let pick = |choices: &[&'static str], fallback| {
            choices
                .iter()
                .copied()
                .find(|name| available.iter().any(|n| n.eq_ignore_ascii_case(name)))
                .unwrap_or(fallback)
        };
        let system = if cfg!(target_os = "macos") {
            ".SystemUIFont"
        } else {
            "sans-serif"
        };
        let ui = match p.font {
            UiFont::Default => {
                if cfg!(target_os = "macos") {
                    system
                } else {
                    pick(&["Noto Sans", "Cantarell", "Inter"], system)
                }
            }
            UiFont::Stable => pick(&["Segoe UI", "Tahoma", "Liberation Sans"], system),
            UiFont::Verdana => pick(&["Verdana", "DejaVu Sans"], system),
            UiFont::Aptos => pick(&["Aptos", "Arial", "Liberation Sans"], system),
        };
        let reading = match p.reading_font {
            ReadingFont::App => ui,
            ReadingFont::Serif => pick(
                &[
                    "Georgia",
                    "Times New Roman",
                    "Liberation Serif",
                    "DejaVu Serif",
                ],
                "serif",
            ),
            ReadingFont::System => system,
        };
        let mono = match p.code_font {
            CodeFont::System => pick(
                &["SFMono-Regular", "Menlo", "Consolas", "DejaVu Sans Mono"],
                "monospace",
            ),
            CodeFont::Menlo => pick(&["Menlo", "DejaVu Sans Mono"], "monospace"),
            CodeFont::Consolas => pick(&["Consolas", "Liberation Mono"], "monospace"),
        };
        // The Linux shaper can resolve a variable font's regular and bold
        // weights to the same face. Keep body metrics and find a bold face
        // only when the requested reading family cannot supply one.
        let has_bold = |name: &'static str| {
            let mut font = gpui::font(name);
            let normal = cx.text_system().resolve_font(&font);
            font.weight = gpui::FontWeight::BOLD;
            cx.text_system().resolve_font(&font) != normal
        };
        let strong = if cfg!(target_os = "linux") && !has_bold(reading) {
            let alternatives: &[&str] = if p.reading_font == ReadingFont::Serif {
                &["Liberation Serif", "DejaVu Serif"]
            } else {
                &["Cantarell", "Liberation Sans", "DejaVu Sans"]
            };
            alternatives
                .iter()
                .copied()
                .find(|name| {
                    available.iter().any(|n| n.eq_ignore_ascii_case(name)) && has_bold(name)
                })
                .unwrap_or(reading)
        } else {
            reading
        };
        Fonts {
            ui,
            reading,
            strong,
            code: mono,
        }
    })
}
fn apply(p: Appearance, cx: &mut App) {
    STYLE.set(p);
    let light = match p.mode {
        Mode::Light => true,
        Mode::Dark => false,
        Mode::System => matches!(
            cx.window_appearance(),
            gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
        ),
    };
    let colors = Colors::new(p, light, DEVICE.get());
    COLORS.set(colors);
    RESOLVED.set(fonts(p, cx));
    let fg = rgb(0xf1f1f3);
    let bg = rgb(0x202024);
    let border = rgb(0x37373c);
    let muted = rgb(0xaaaab4);
    let mode = if light {
        gpui_component::ThemeMode::Light
    } else {
        gpui_component::ThemeMode::Dark
    };
    gpui_component::Theme::change(mode, None, cx);
    let t = gpui_component::Theme::global_mut(cx);
    t.colors.link = rgb(0x55adff).into();
    t.font_family = interface_family().into();
    t.mono_font_family = code_family().into();
    t.font_size = px(16. * text_scale());
    t.colors.background = bg.into();
    t.colors.foreground = fg.into();
    t.colors.muted_foreground = muted.into();
    t.colors.border = border.into();
    t.colors.muted = rgb(0x27272b).into();
    t.colors.input = if p.palette == Palette::Original { border.into() } else { gpui::rgb(colors.ground.strong).into() };
    t.colors.popover = rgb(0x27272b).into();
    t.colors.popover_foreground = fg.into();
    t.colors.secondary = rgb(0x2e2e33).into();
    t.colors.secondary_foreground = fg.into();
    t.colors.secondary_hover = rgb(0x46464c).into();
    t.colors.secondary_active = rgb(0x46464c).blend(gpui::Rgba {a:0.1,..fg}).into();
    if p.accent != Accent::System || DEVICE.get().accent.is_some() {
        t.colors.primary = gpui::rgb(colors.roles.solid).into();
        t.colors.primary_foreground = gpui::rgb(colors.roles.on_solid).into();
        t.colors.accent = gpui::rgb(colors.roles.soft).into();
        t.colors.accent_foreground = gpui::rgb(colors.roles.text).into();
        t.colors.ring = gpui::rgb(colors.roles.focus).into();
    }
    cx.refresh_windows()
}
thread_local! {static LAST_PROBE:Cell<Option<std::time::Instant>>=const{Cell::new(None)};}
pub fn refresh_device(cx: &mut App) {
    if LAST_PROBE
        .get()
        .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(3))
    {
        return;
    }
    LAST_PROBE.set(Some(std::time::Instant::now()));
    let read = cx
        .background_executor()
        .spawn(async { amplefile_platform::device_appearance() });
    cx.spawn(async move |cx| {
        let device = read.await;
        let _ = cx.update(|cx| {
            if DEVICE.replace(device) != device {
                apply(settings(), cx);
            }
        });
    })
    .detach();
}
type Stamp = (u64, u64, i64, i64, u64);
fn stamp(state: &Path, file: &str) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::symlink_metadata(state.join("native-window").join(file)).ok()?;
    Some((m.dev(), m.ino(), m.mtime(), m.mtime_nsec(), m.len()))
}
pub fn preset_revision() -> u64 {
    PRESET_REVISION.get()
}
pub fn presets_changed(state: &Path, cx: &mut App) {
    let mut files = FILES.get();
    files[1] = stamp(state, store::PRESETS_FILE);
    FILES.set(files);
    PRESET_REVISION.set(preset_revision().wrapping_add(1));
    cx.refresh_windows();
}
pub fn refresh_saved(state: &Path, cx: &mut App) {
    let files = [
        stamp(state, store::PREFERENCES),
        stamp(state, store::PRESETS_FILE),
    ];
    let previous = FILES.replace(files);
    if previous[0] != files[0] {
        match store::preferences(state) {
            Ok(p) => {
                ISSUE.with_borrow_mut(|v| *v = None);
                if p != settings() {
                    REVISION.set(revision().wrapping_add(1));
                    apply(p, cx);
                }
            }
            Err(e) => ISSUE.with_borrow_mut(|v| *v = Some(e.to_string())),
        }
    }
    if previous[1] != files[1] {
        PRESET_REVISION.set(preset_revision().wrapping_add(1));
        cx.refresh_windows();
    }
}
pub fn load(state: &Path, cx: &mut App) {
    FILES.set([
        stamp(state, store::PREFERENCES),
        stamp(state, store::PRESETS_FILE),
    ]);
    let p = match store::preferences(state) {
        Ok(p) => p,
        Err(e) => {
            ISSUE.with_borrow_mut(|v| *v = Some(e.to_string()));
            Appearance::default()
        }
    };
    apply(p, cx);
    refresh_device(cx);
}
pub fn refresh_system(cx: &mut App) {
    refresh_device(cx);
    if settings().mode == Mode::System {
        apply(settings(), cx)
    }
}
pub fn save(state: &Path, p: Appearance, cx: &mut App) -> io::Result<()> {
    if p == settings() {
        return Ok(());
    }
    let result = store::save_preferences(state, p);
    if result.is_ok() {
        let mut files = FILES.get();
        files[0] = stamp(state, store::PREFERENCES);
        FILES.set(files);
    }
    ISSUE.with_borrow_mut(|old| *old = result.as_ref().err().map(|e| e.to_string()));
    REVISION.set(revision().wrapping_add(1));
    apply(p, cx);
    result
}
#[cfg(test)]
mod tests;
