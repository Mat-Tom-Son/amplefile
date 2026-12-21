//! Machine-local Appearance and the semantic colors used by each native window.
use super::*;
use crate::appearance::theme::Color;
use std::{
    cell::{Cell, RefCell},
    io,
    path::Path,
};
pub(super) mod legacy;
#[cfg(target_os = "macos")]
mod macos;
pub mod model;
mod palettes;
pub mod store;
pub mod theme;
use amplefile_core::{AccentRoles, mix_color, resolve_accent_roles};
use amplefile_platform::DeviceAppearance as Device;
use gpui::SharedString;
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
fn gnome_font_family(setting: &str) -> Option<&str> {
    let (family, size) = setting.trim().rsplit_once(' ')?;
    let size = size.parse::<f32>().ok()?;
    (!family.is_empty() && size.is_finite() && size > 0.).then_some(family)
}

#[cfg(target_os = "linux")]
fn desktop_interface_font(setting: Option<&str>) -> Option<SharedString> {
    fontconfig_family(setting.and_then(gnome_font_family).unwrap_or("system-ui"))
}

#[cfg(target_os = "linux")]
fn fontconfig_family(family: &str) -> Option<SharedString> {
    let result = std::process::Command::new("fc-match")
        .args(["-f", "%{family}", family])
        .output()
        .ok()?;
    let names = String::from_utf8(result.stdout).ok()?;
    let family = names.split(',').next()?.trim();
    (result.status.success() && !family.is_empty()).then(|| SharedString::from(family.to_owned()))
}

struct Fonts {
    ui: SharedString,
    reading: SharedString,
    strong: SharedString,
    code: SharedString,
}

thread_local! {
    static STYLE:Cell<Appearance>=Cell::new(Appearance::default());
    static COLORS:Cell<Colors>=Cell::new(Colors::new(Appearance::default(),false,Device::default()));
    static DEVICE:Cell<Device>=Cell::new(Device::default());
    #[cfg(target_os = "linux")]
    static KDE_BUTTONS: Cell<Option<amplefile_platform::WindowButtons>> = const { Cell::new(None) };
    static FILES:Cell<[Option<Stamp>;2]>=const{Cell::new([None,None])};
    static PRESET_REVISION:Cell<u64>=const{Cell::new(0)};
    static REVISION:Cell<u64>=const{Cell::new(0)};
    static FONTS:RefCell<Vec<String>>=const{RefCell::new(Vec::new())};
    #[cfg(target_os = "linux")]
    static SYSTEM_FONT: RefCell<Option<SharedString>> = const { RefCell::new(None) };
    static RESOLVED: RefCell<Fonts> = RefCell::new(Fonts {
        ui: ".SystemUIFont".into(),
        reading: ".SystemUIFont".into(),
        strong: ".SystemUIFont".into(),
        code: "monospace".into(),
    });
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
pub fn interface_family() -> SharedString {
    RESOLVED.with_borrow(|fonts| fonts.ui.clone())
}

pub(crate) fn interface_semibold_family() -> SharedString {
    let family = interface_family();
    if cfg!(target_os = "linux") && family.eq_ignore_ascii_case("Inter") {
        // The Linux text system does not select Inter's variable weight axis.
        amplefile_desktop::ui::INTER_SEMIBOLD_FAMILY.into()
    } else {
        family
    }
}
pub fn reading_family() -> SharedString {
    RESOLVED.with_borrow(|fonts| fonts.reading.clone())
}
pub fn strong_reading_family() -> SharedString {
    RESOLVED.with_borrow(|fonts| fonts.strong.clone())
}
pub fn code_family() -> SharedString {
    RESOLVED.with_borrow(|fonts| fonts.code.clone())
}

pub(crate) fn preview_code_family() -> SharedString {
    let configured = code_family();
    #[cfg(target_os = "linux")]
    if configured.as_ref() == "monospace" {
        // GPUI resolves concrete family names. Chromium delegates this generic
        // family to Fontconfig when the preferred code face is unavailable.
        static SYSTEM_MONOSPACE: std::sync::OnceLock<Option<SharedString>> =
            std::sync::OnceLock::new();
        if let Some(family) = SYSTEM_MONOSPACE.get_or_init(|| fontconfig_family("monospace")) {
            return family.clone();
        }
    }
    configured
}
fn text_scale() -> amplefile_desktop::ui::tokens::TextScale {
    use amplefile_desktop::ui::tokens::TextScale;
    match settings().text {
        TextSize::Compact => TextScale::Compact,
        TextSize::Standard => TextScale::Standard,
        TextSize::Comfortable => TextScale::Comfortable,
        TextSize::Large => TextScale::Large,
    }
}

pub(crate) fn geometry() -> amplefile_desktop::ui::tokens::Metrics {
    use amplefile_desktop::ui::tokens::{Density as RowDensity, Metrics};
    Metrics {
        text_scale: text_scale(),
        density: match settings().density {
            Density::Compact => RowDensity::Compact,
            Density::Standard => RowDensity::Standard,
            Density::Spacious => RowDensity::Spacious,
        },
    }
}

pub fn ui() -> amplefile_desktop::ui::Ui {
    use amplefile_desktop::ui::{Palette, Ui};
    let accent = accent_roles();
    Ui {
        metrics: geometry(),
        palette: Palette {
            text: rgb(Color::Text),
            muted: rgb(Color::TextMuted),
            subtle: rgb(Color::TextSubtle),
            control: rgb(Color::Button),
            hover: rgb(Color::ButtonHover),
            capsule: rgb(Color::RowHover),
            selected: rgb(Color::CapHover),
            stripe: rgb(Color::Stripe),
            accent: gpui::rgb(accent.solid),
            link: rgb(Color::AccentText),
            on_accent: gpui::rgb(accent.on_solid),
            danger: rgb(Color::DangerText),
            window: rgb(Color::Window),
            panel: rgb(Color::Panel),
            line: rgb(Color::Border),
            menu_shadow: gpui::rgba(theme::MENU_SHADOW),
            popover_shadow: gpui::rgba(theme::POPOVER_SHADOW),
            catalog_shadow: gpui::rgba(theme::CATALOG_SHADOW),
            notice_shadow: gpui::rgba(theme::NOTICE_SHADOW),
            tooltip_fill: gpui::rgb(theme::TOOLTIP_FILL),
            tooltip_ink: gpui::rgb(theme::TOOLTIP_INK),
            card: rgb(Color::Card),
            card_border: rgb(Color::CardBorder),
            field: rgb(Color::Field),
            field_border: rgb(Color::FieldBorder),
            secondary_outline: if is_light() {
                gpui::rgba(theme::LIGHT_SECONDARY_OUTLINE)
            } else {
                gpui::rgba(0)
            },
            switch_on: rgb(Color::SwitchOn),
            switch_thumb: gpui::rgb(theme::ON_ACCENT),
        },
        reduce_motion: reduce_motion(),
    }
}

/// The file-window overlays use the Finder accent for the default theme.
pub fn overlay_ui() -> amplefile_desktop::ui::Ui {
    let mut ui = ui();
    let preferences = settings();
    if preferences.palette == Palette::Original && preferences.accent == Accent::System {
        ui.palette.accent = gpui::rgb(theme::ACCENT);
        ui.palette.on_accent = gpui::rgb(theme::ON_ACCENT);
    }
    ui
}

pub fn file_ui() -> amplefile_desktop::ui::Ui {
    let mut ui = ui();
    if settings().accent == Accent::System {
        ui.palette.accent = gpui::rgb(amplefile_desktop::ui::colors::FILE_SELECTION_ACCENT);
        ui.palette.on_accent = gpui::rgb(theme::ON_ACCENT);
    }
    ui
}
pub fn text_size() -> f32 {
    f32::from(geometry().font(amplefile_desktop::ui::tokens::Text::Body))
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
    settings().motion == Motion::Reduce || system_reduce_motion()
}
pub(super) fn system_reduce_motion() -> bool {
    DEVICE.get().motion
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
pub(super) fn tab_hover_colors() -> (gpui::Rgba, gpui::Rgba) {
    theme::tab_hover_colors(
        is_light(),
        settings().palette == Palette::Original,
        rgb(Color::Text),
    )
}
pub fn accent_roles() -> AccentRoles {
    COLORS.get().roles
}
#[cfg(target_os = "linux")]
pub fn window_buttons() -> amplefile_platform::WindowButtons {
    KDE_BUTTONS
        .get()
        .or(DEVICE.get().buttons)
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
pub fn chat_ui() -> amplefile_desktop::ui::Ui {
    let mut ui = ui();
    if settings().palette == Palette::Original && settings().accent == Accent::System {
        ui.palette.accent = gpui::rgb(theme::ACCENT);
        ui.palette.on_accent = gpui::rgb(theme::ON_ACCENT);
    }
    ui
}

pub fn composer_menu_surface() -> gpui::Rgba {
    rgb(theme::Color::Card)
}

pub fn composer_context_hover() -> gpui::Rgba {
    rgb(theme::Color::RowHover)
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
        Color::RowHover => {
            return if original {
                theme::tint(light, 0.05, 0.06)
            } else {
                text_mix(0.06)
            };
        }
        Color::CapHover => {
            return if original {
                theme::tint(light, 0.09, 0.14)
            } else {
                text_mix(0.11)
            };
        }
        Color::SegmentedTrough => {
            return if original {
                theme::tint(light, 0.055, 0.08)
            } else {
                text_mix(0.06)
            };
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
        let ui: SharedString = match p.font {
            UiFont::Default => {
                #[cfg(target_os = "linux")]
                if let Some(system) = SYSTEM_FONT.with_borrow(Clone::clone) {
                    system
                } else {
                    system.into()
                }
                #[cfg(not(target_os = "linux"))]
                system.into()
            }
            UiFont::Stable => pick(&["Segoe UI", "Tahoma", "Liberation Sans"], system).into(),
            UiFont::Verdana => pick(&["Verdana", "DejaVu Sans"], system).into(),
            UiFont::Aptos => pick(&["Aptos", "Arial", "Liberation Sans"], system).into(),
        };
        let reading = match p.reading_font {
            ReadingFont::App => ui.clone(),
            ReadingFont::Serif => pick(
                &[
                    "Georgia",
                    "Times New Roman",
                    "Liberation Serif",
                    "DejaVu Serif",
                ],
                "serif",
            )
            .into(),
            ReadingFont::System => system.into(),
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
        let has_bold = |name: SharedString| {
            let mut font = gpui::font(name);
            let normal = cx.text_system().resolve_font(&font);
            font.weight = gpui::FontWeight::BOLD;
            cx.text_system().resolve_font(&font) != normal
        };
        let strong = if cfg!(target_os = "linux") && !has_bold(reading.clone()) {
            let alternatives: &[&str] = if p.reading_font == ReadingFont::Serif {
                &["Liberation Serif", "DejaVu Serif"]
            } else {
                &["Cantarell", "Liberation Sans", "DejaVu Sans"]
            };
            alternatives
                .iter()
                .copied()
                .find(|name| {
                    available.iter().any(|n| n.eq_ignore_ascii_case(name))
                        && has_bold((*name).into())
                })
                .map(SharedString::from)
                .unwrap_or_else(|| reading.clone())
        } else {
            reading.clone()
        };
        Fonts {
            ui,
            reading,
            strong,
            code: mono.into(),
        }
    })
}
#[cfg(target_os = "macos")]
fn sync_native_appearance(cx: &App) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication,
    };
    // AppKit may call GPUI back synchronously. Apply only after the current
    // UI update has returned, and clear the override for System mode.
    cx.foreground_executor()
        .spawn(async {
            let Some(main) = MainThreadMarker::new() else {
                return;
            };
            let app = NSApplication::sharedApplication(main);
            // SAFETY: AppKit exports both immutable names on all supported Macs.
            let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
            let appearance = match settings().mode {
                Mode::System => None,
                Mode::Light => NSAppearance::appearanceNamed(light),
                Mode::Dark => NSAppearance::appearanceNamed(dark),
            };
            if app.appearance() != appearance {
                app.setAppearance(appearance.as_deref());
            }
        })
        .detach();
}

fn apply(p: Appearance, cx: &mut App) {
    STYLE.set(p);
    #[cfg(target_os = "macos")]
    sync_native_appearance(cx);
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
    RESOLVED.replace(fonts(p, cx));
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
    t.font_family = interface_family();
    t.mono_font_family = code_family();
    t.font_size = geometry().font(amplefile_desktop::ui::tokens::Text::Body);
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
#[cfg(target_os = "macos")]
pub(crate) fn refresh_device(cx: &mut App) {
    let device = macos::current();
    if DEVICE.replace(device) != device {
        apply(settings(), cx);
    }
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
fn install_fonts(system: &gpui::TextSystem) {
    if let Err(error) = amplefile_desktop::ui::load_interface_fonts(system) {
        eprintln!("Could not load the bundled interface font: {error}");
    }
}

/// Enumerate the same system, fallback and bundled families during AppKit
/// startup. Only the foreground task populates the main thread's font cache.
#[cfg(target_os = "macos")]
pub(super) fn prepare_fonts(app: &Application) -> impl Future<Output = ()> + use<> {
    let system = app.text_system();
    let names = app.background_executor().spawn(async move {
        install_fonts(&system);
        system.all_font_names()
    });
    async move {
        FONTS.replace(names.await);
    }
}

pub fn load(state: &Path, cx: &mut App) {
    if !cfg!(target_os = "macos") || FONTS.with_borrow(Vec::is_empty) {
        install_fonts(cx.text_system());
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
    #[cfg(target_os = "macos")]
    DEVICE.set(macos::current());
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

#[cfg(target_os = "linux")]
fn watch_device(cx: &mut App) {
    watch_kde_buttons(cx);
    let (send, receive) = async_channel::bounded(1);
    let spawned = std::thread::Builder::new()
        .name("appearance-portal".into())
        .spawn(move || {
            let mut last_font = None;
            let mut resolved = None;
            let mut first = true;
            amplefile_platform::watch_device_appearance(
                |device, font| {
                    if first || font != last_font {
                        first = false;
                        resolved = desktop_interface_font(font.as_deref());
                        last_font = font;
                    }
                    send.send_blocking((device, resolved.clone())).is_ok()
                },
                || send.is_closed(),
            );
        });
    if let Err(error) = spawned {
        eprintln!("Could not watch desktop appearance: {error}");
        return;
    }
    cx.spawn(async move |cx| {
        while let Ok((device, font)) = receive.recv().await {
            if cx
                .update(|cx| {
                    let font_changed = SYSTEM_FONT.with_borrow_mut(|current| {
                        if *current == font {
                            return false;
                        }
                        *current = font;
                        true
                    });
                    if DEVICE.replace(device) != device || font_changed {
                        apply(settings(), cx);
                    }
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}
#[cfg(target_os = "linux")]
fn watch_kde_buttons(cx: &mut App) {
    cx.spawn(async move |cx| {
        let executor = cx.background_executor().clone();
        loop {
            let Some(buttons) = executor
                .spawn(async { amplefile_platform::kde_window_buttons() })
                .await
            else {
                break;
            };
            if cx
                .update(|cx| {
                    if KDE_BUTTONS.replace(Some(buttons)) != Some(buttons) {
                        cx.refresh_windows();
                    }
                })
                .is_err()
            {
                break;
            }
            executor.timer(std::time::Duration::from_secs(3)).await;
        }
    })
    .detach();
}

#[cfg(target_os = "macos")]
fn watch_device(cx: &mut App) {
    macos::watch(cx);
}

pub fn refresh_system(cx: &mut App) {
    let changed = settings().mode == Mode::System;
    #[cfg(target_os = "macos")]
    let changed = {
        let device = macos::current();
        DEVICE.replace(device) != device || changed
    };
    if changed {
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
