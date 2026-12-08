//! Machine-local Appearance and the semantic colors used by each native window.
use super::*;
use crate::appearance::theme::Color;
use std::{
    cell::{Cell, RefCell},
    io,
    path::Path,
    sync::OnceLock,
};
pub(super) mod legacy;
pub mod model;
mod palettes;
pub mod store;
pub mod theme;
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
            Accent::System => device.accent.unwrap_or(if light {
                theme::LIGHT_DEVICE_ACCENT
            } else {
                theme::DARK_DEVICE_ACCENT
            }),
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
#[cfg(target_os = "linux")]
static SYSTEM_FONT: OnceLock<Option<String>> = OnceLock::new();

#[cfg(target_os = "linux")]
fn gnome_font_family(setting: &str) -> Option<&str> {
    let (family, size) = setting
        .trim()
        .strip_prefix('\'')?
        .strip_suffix('\'')?
        .rsplit_once(' ')?;
    let size = size.parse::<f32>().ok()?;
    (!family.is_empty() && size.is_finite() && size > 0.).then_some(family)
}

#[cfg(target_os = "linux")]
fn desktop_interface_font() -> Option<String> {
    let gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
        desktop
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("gnome"))
    });
    let configured = gnome
        .then(|| {
            let output = std::process::Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "font-name"])
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            let setting = std::str::from_utf8(&output.stdout).ok()?;
            gnome_font_family(setting).map(str::to_owned)
        })
        .flatten();
    let result = std::process::Command::new("fc-match")
        .args([
            "-f",
            "%{family}",
            configured.as_deref().unwrap_or("system-ui"),
        ])
        .output()
        .ok()?;
    let names = String::from_utf8(result.stdout).ok()?;
    let family = names.split(',').next()?.trim();
    (result.status.success() && !family.is_empty()).then(|| family.to_owned())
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
    static DEVICE:Cell<Device>=Cell::new(Device::default());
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
    let mut color = rgb(Color::Sidebar);
    if !opaque() {
        color.a = 0.94;
    }
    color
}
pub fn accent_roles() -> AccentRoles {
    COLORS.get().roles
}
#[cfg(target_os = "linux")]
pub fn window_buttons() -> amplefile_platform::WindowButtons {
    DEVICE
        .get()
        .buttons
        .unwrap_or_else(amplefile_platform::WindowButtons::standard)
}

pub fn is_light() -> bool {
    COLORS.get().light
}
pub fn chat_bubble() -> gpui::Rgba {
    if quiet_messages() {
        return rgb(Color::Button);
    }
    let colors = COLORS.get();
    let accent = if settings().accent == Accent::System {
        theme::ACCENT
    } else {
        colors.chosen
    };
    let mut tint = gpui::rgb(accent);
    tint.a = if colors.light { 0.14 } else { 0.30 };
    tint
}
pub fn rgb(role: theme::Color) -> gpui::Rgba {
    resolve(role, settings(), DEVICE.get(), COLORS.get())
}

fn resolve(role: theme::Color, p: Appearance, device: Device, colors: Colors) -> gpui::Rgba {
    use theme::Color;
    let g = colors.ground;
    let light = colors.light;
    let original = p.palette == Palette::Original;
    let contrast = p.contrast == Contrast::More || device.contrast;
    let tokens = if light { theme::LIGHT } else { theme::DARK };
    let fg = if original { tokens.text } else { g.text };
    let foreground = gpui::rgb(fg);
    let text_mix = |a| gpui::Rgba { a, ..foreground };
    let token = match role {
        Color::Window => {
            if original {
                tokens.window
            } else {
                g.surface
            }
        }
        Color::Text => fg,
        Color::TextMuted if contrast => fg,
        Color::TextMuted => {
            if original {
                tokens.secondary
            } else {
                g.muted
            }
        }
        Color::TextSubtle if contrast => return text_mix(0.82),
        Color::TextSubtle => {
            if original {
                tokens.tertiary
            } else {
                g.muted
            }
        }
        Color::Border | Color::CardBorder if contrast => return text_mix(0.32),
        Color::Border if original => {
            return theme::tint(light, tokens.line_opacity, tokens.line_opacity);
        }
        Color::CardBorder if original => {
            return theme::tint(light, tokens.card_line_opacity, tokens.card_line_opacity);
        }
        Color::Border | Color::CardBorder => g.border,
        Color::FieldBorder if contrast => return text_mix(0.5),
        Color::FieldBorder if original => return theme::tint(light, 0.14, 0.14),
        Color::FieldBorder => g.strong,
        Color::Chrome => g.surface,
        Color::ChromeText => g.text,
        Color::ChromeBorder => {
            if contrast {
                g.muted
            } else {
                g.border
            }
        }
        Color::Panel => {
            if original {
                tokens.panel
            } else if light {
                g.subtle
            } else {
                g.canvas
            }
        }
        Color::Sidebar => {
            if original {
                tokens.sidebar
            } else if light {
                g.canvas
            } else {
                g.subtle
            }
        }
        Color::Field | Color::Card => {
            if original {
                tokens.card
            } else if light {
                g.surface
            } else {
                g.subtle
            }
        }
        Color::Stripe => {
            if original {
                tokens.stripe
            } else if light {
                g.subtle
            } else {
                mix_color(g.text, g.surface, 0.035)
            }
        }
        Color::Button => {
            if original {
                tokens.button
            } else if light {
                g.surface
            } else {
                g.hover
            }
        }
        Color::ButtonHover => {
            if original {
                tokens.button_hover
            } else if light {
                g.hover
            } else {
                mix_color(g.text, g.hover, 0.12)
            }
        }
        Color::ControlSelected => return theme::selected_control(light, original, fg),
        Color::ScrollbarThumb => {
            if original {
                tokens.scrollbar_thumb
            } else {
                g.hover
            }
        }
        Color::AccentText if p.accent != Accent::System => colors.roles.text,
        Color::AccentText => tokens.accent_text,
        Color::ActiveSelection => active_selection(p, colors),
        Color::SelectedSurface | Color::SelectedOutline | Color::SwitchOn
            if p.accent != Accent::System =>
        {
            colors.chosen
        }
        Color::SelectedSurface => tokens.selected_surface,
        Color::SelectedOutline => tokens.selected_outline,
        Color::SwitchOn => tokens.switch_on,
        Color::DangerText => tokens.danger_text,
        Color::SuccessText => tokens.success_text,
        Color::WarningText => {
            if light {
                theme::LIGHT_WARNING_TEXT
            } else {
                theme::DARK_WARNING_TEXT
            }
        }
        Color::ChatQuestion | Color::ChatQuestionBadge => {
            theme::question_color(light, fg, matches!(role, Color::ChatQuestionBadge))
        }
        Color::IndexReady => tokens.index_ready,
        Color::IndexBusy => tokens.index_busy,
        Color::IndexProblem => tokens.index_problem,
        Color::DiffAdded => tokens.diff_added,
        Color::DiffRemoved => tokens.diff_removed,
        Color::DiffGap => tokens.diff_gap,
        Color::QuoteBorder => theme::QUOTE_BORDER,
        Color::ProseRule => theme::PROSE_RULE,
        Color::DocumentPaper => theme::DOCUMENT_PAPER,
        Color::DocumentRule => theme::DOCUMENT_RULE,
        Color::DocumentInk => theme::DOCUMENT_INK,
        Color::BrandManila => theme::BRAND_MANILA,
        Color::BrandSignal => theme::BRAND_SIGNAL,
        Color::PreviewWorkshop => theme::PREVIEW_WORKSHOP,
        Color::PreviewGarden => theme::PREVIEW_GARDEN,
    };
    gpui::rgb(token)
}
fn active_selection(p: Appearance, colors: Colors) -> u32 {
    if p.accent == Accent::System {
        theme::ACCENT
    } else {
        colors.chosen
    }
}
pub fn selection_color(focused: bool) -> u32 {
    let p = settings();
    let colors = COLORS.get();
    if focused {
        return active_selection(p, colors);
    }
    let tint = rgb(Color::ControlSelected);
    mix_color(
        u32::from(tint) >> 8,
        u32::from(rgb(Color::Window)) >> 8,
        f64::from(tint.a),
    )
}
pub fn selection_text() -> u32 {
    if settings().accent == Accent::System {
        theme::ON_ACCENT
    } else {
        COLORS.get().roles.on_chosen
    }
}
pub fn modal_backdrop() -> gpui::Rgba {
    theme::modal_backdrop(
        is_light(),
        settings().contrast == Contrast::More || DEVICE.get().contrast,
    )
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
                #[cfg(target_os = "linux")]
                let system = SYSTEM_FONT
                    .get()
                    .and_then(Option::as_deref)
                    .unwrap_or(system);
                system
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
        Mode::System => DEVICE.get().prefers_light.unwrap_or_else(|| {
            matches!(
                cx.window_appearance(),
                gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
            )
        }),
    };
    let colors = Colors::new(p, light, DEVICE.get());
    COLORS.set(colors);
    RESOLVED.set(fonts(p, cx));
    let fg = rgb(Color::Text);
    let bg = rgb(Color::Window);
    let border = rgb(Color::Border);
    let muted = rgb(Color::TextMuted);
    let mode = if light {
        gpui_component::ThemeMode::Light
    } else {
        gpui_component::ThemeMode::Dark
    };
    gpui_component::Theme::change(mode, None, cx);
    let t = gpui_component::Theme::global_mut(cx);
    t.colors.link = rgb(Color::AccentText).into();
    t.font_family = interface_family().into();
    t.mono_font_family = code_family().into();
    t.font_size = px(text_size());
    t.colors.background = bg.into();
    t.colors.foreground = fg.into();
    t.colors.muted_foreground = muted.into();
    t.colors.border = border.into();
    t.colors.muted = rgb(Color::Stripe).into();
    t.colors.input = rgb(Color::FieldBorder).into();
    t.colors.popover = rgb(Color::Stripe).into();
    t.colors.popover_foreground = fg.into();
    t.colors.secondary = rgb(Color::Button).into();
    t.colors.secondary_foreground = fg.into();
    t.colors.secondary_hover = rgb(Color::ButtonHover).into();
    t.colors.secondary_active = rgb(Color::ButtonHover)
        .blend(gpui::Rgba { a: 0.1, ..fg })
        .into();
    t.colors.primary = gpui::rgb(selection_color(true)).into();
    t.colors.primary_foreground = gpui::rgb(selection_text()).into();
    t.colors.switch_thumb = gpui::rgb(theme::ON_ACCENT).into();
    t.colors.switch = rgb(Color::ControlSelected).into();
    t.colors.accent = gpui::rgb(colors.roles.soft).into();
    t.colors.accent_foreground = gpui::rgb(colors.roles.text).into();
    t.colors.ring = gpui::rgb(colors.roles.focus).into();
    t.colors.scrollbar_thumb = gpui::rgb(selection_color(false)).into();
    t.colors.scrollbar_thumb_hover = rgb(Color::ScrollbarThumb).into();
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
    let read = cx.background_executor().spawn(async {
        #[cfg(target_os = "linux")]
        let font_initialized = SYSTEM_FONT.get().is_some();
        #[cfg(target_os = "linux")]
        SYSTEM_FONT.get_or_init(desktop_interface_font);
        #[cfg(not(target_os = "linux"))]
        let font_initialized = true;
        (amplefile_platform::device_appearance(), !font_initialized)
    });
    cx.spawn(async move |cx| {
        let (device, font_changed) = read.await;
        let _ = cx.update(|cx| {
            if DEVICE.replace(device) != device || font_changed {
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
    if let Err(error) =
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/InterVariable.ttf"
            ))])
    {
        eprintln!("Could not load the bundled interface font: {error}");
    }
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
    watch_device(cx);
}

#[cfg(target_os = "linux")]
pub(crate) fn load_system(cx: &mut App) {
    apply(
        Appearance {
            mode: Mode::System,
            ..Appearance::default()
        },
        cx,
    );
    watch_device(cx);
}

fn watch_device(cx: &mut App) {
    refresh_device(cx);
    #[cfg(target_os = "linux")]
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(3))
                .await;
            if cx.update(refresh_device).is_err() {
                break;
            }
        }
    })
    .detach();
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
