//! Original file-manager values from the shared 0.4.1 Finder stylesheet.
use gpui::{Pixels, Rgba, px, rgb};

pub const ACCENT: u32 = 0x0a64d6;
pub const ON_ACCENT: u32 = 0xffffff;
pub const DIALOG_RADIUS: Pixels = px(12.);
pub const CONTROL_RADIUS: Pixels = px(8.);
pub const SETTINGS_WIDTH: f32 = 880.;
pub const SETTINGS_HEIGHT: f32 = 640.;

/// Semantic roles shared by the file manager, Settings, and window dialogs.
#[derive(Clone, Copy)]
pub enum Color {
    Window,
    Sidebar,
    Panel,
    Card,
    CardBorder,
    Field,
    FieldBorder,
    ChromeBorder,
    ChromeText,
    ControlSelected,
    Chrome,
    Stripe,
    Text,
    TextMuted,
    TextSubtle,
    Border,
    Button,
    ButtonHover,
    ScrollbarThumb,
    AccentText,
    ActiveSelection,
    SelectedSurface,
    SelectedOutline,
    SwitchOn,
    DangerText,
    SuccessText,
    WarningText,
    ChatQuestion,
    ChatQuestionBadge,
    IndexReady,
    IndexBusy,
    IndexProblem,
    DiffAdded,
    DiffRemoved,
    DiffGap,
    QuoteBorder,
    ProseRule,
    DocumentPaper,
    DocumentRule,
    DocumentInk,
    BrandManila,
    BrandSignal,
    PreviewWorkshop,
    PreviewGarden,
}

pub const LIGHT_DEVICE_ACCENT: u32 = 0x0b6fd6;
pub const DARK_DEVICE_ACCENT: u32 = 0x1ea0ff;
pub const QUOTE_BORDER: u32 = 0x487ca7;
pub const PROSE_RULE: u32 = 0x424247;
pub const DARK_WARNING_TEXT: u32 = 0xe7a43c;
pub const LIGHT_WARNING_TEXT: u32 = 0x875500;
const LIGHT_ATTENTION: u32 = 0x9a6a00;
const DARK_ATTENTION: u32 = 0xf6b516;

pub(super) fn question_color(light: bool, foreground: u32, badge: bool) -> u32 {
    let original = if light { LIGHT } else { DARK };
    if foreground == original.text {
        // Match the release's rasterized sRGB values for the Original palette.
        return match (light, badge) {
            (true, false) => 0x5c440f,
            (true, true) => 0x8b6104,
            (false, false) => 0xf4d385,
            (false, true) => 0xf5bc31,
        };
    }
    let attention = if light {
        LIGHT_ATTENTION
    } else {
        DARK_ATTENTION
    };
    let weight = if badge { 88 } else { 50 };
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let a = (attention >> shift) & 255;
        let b = (foreground >> shift) & 255;
        let channel = (weight * a + (100 - weight) * b + 50) / 100;
        color << 8 | channel
    })
}

pub const FOLDER_DEFAULT_COLORS: [u32; 12] = [
    0x60646c, 0xce2c31, 0xcc4e00, 0xab6400, 0x5c7c2e, 0x1a7f37, 0x0e7490, 0x0d74ce, 0x6550b9,
    0x953ea3, 0xc2298a, 0x815e46,
];

pub const CONNECTED_FOLDER_ART: (u32, u32, u32) = (0xef6586, 0xffc5d0, 0xf685a0);
pub const FOLDER_ART: (u32, u32, u32) = (0x368acf, 0xacddff, 0x67b6ef);
pub const DOCUMENT_PAPER: u32 = 0xf2f3fa;
pub const DOCUMENT_RULE: u32 = 0xc2c5d3;
pub const DOCUMENT_INK: u32 = 0x787b91;
pub const BRAND_MANILA: u32 = 0xeec165;
pub const BRAND_SIGNAL: u32 = 0x376ec5;
pub const PREVIEW_WORKSHOP: u32 = 0xb897d7;
pub const PREVIEW_GARDEN: u32 = 0x76b39a;
pub const PREVIEW_SYSTEM_ACCENT: u32 = ACCENT;
pub const FOLDER_SYMBOL_INK: u32 = 0xb64161;
pub const FOLDER_SYMBOL_SHADE: u32 = 0x100016;

#[derive(Clone, Copy)]
pub(super) struct Original {
    pub window: u32,
    pub sidebar: u32,
    pub panel: u32,
    pub card: u32,
    pub text: u32,
    pub secondary: u32,
    pub tertiary: u32,
    pub line_opacity: f32,
    pub card_line_opacity: f32,
    pub button: u32,
    pub button_hover: u32,
    pub stripe: u32,
    pub scrollbar_thumb: u32,
    pub accent_text: u32,
    pub selected_surface: u32,
    pub selected_outline: u32,
    pub switch_on: u32,
    pub diff_added: u32,
    pub diff_removed: u32,
    pub diff_gap: u32,
    pub danger_text: u32,
    pub success_text: u32,
    pub index_ready: u32,
    pub index_busy: u32,
    pub index_problem: u32,
}

pub(super) const DARK: Original = Original {
    window: 0x1e1e21,
    sidebar: 0x28282c,
    panel: 0x19191c,
    card: 0x28282c,
    text: 0xf1f1f4,
    secondary: 0xadadb4,
    tertiary: 0xa2a2a9,
    line_opacity: 0.09,
    card_line_opacity: 0.07,
    button: 0x3c3c41,
    button_hover: 0x47474c,
    stripe: 0x262629,
    scrollbar_thumb: 0x515158,
    accent_text: 0x4c9bff,
    selected_surface: 0x3d546b,
    selected_outline: 0x354b69,
    switch_on: 0x3486d8,
    diff_added: 0x214734,
    diff_removed: 0x572c35,
    diff_gap: 0x344359,
    danger_text: 0xffa39f,
    success_text: 0x86ca9e,
    index_ready: 0x34c262,
    index_busy: 0xffb340,
    index_problem: 0xff453a,
};
pub(super) const LIGHT: Original = Original {
    window: 0xffffff,
    sidebar: 0xf1f1f4,
    panel: 0xf5f5f7,
    card: 0xffffff,
    text: 0x1d1d1f,
    secondary: 0x5d5d62,
    tertiary: 0x66666c,
    line_opacity: 0.08,
    card_line_opacity: 0.08,
    button: 0xffffff,
    button_hover: 0xf6f6f8,
    stripe: 0xf6f6f8,
    scrollbar_thumb: 0xc7cbd1,
    accent_text: ACCENT,
    selected_surface: 0xc6dcf2,
    selected_outline: 0xa5c3e5,
    switch_on: 0x3486d8,
    diff_added: 0xe0f3e7,
    diff_removed: 0xfce4e9,
    diff_gap: 0xe6edf7,
    danger_text: 0x9c2033,
    success_text: 0x216941,
    index_ready: 0x1e9e4a,
    index_busy: 0xc26a00,
    index_problem: 0xd70015,
};

pub fn tint(light: bool, light_alpha: f32, dark_alpha: f32) -> Rgba {
    if light {
        Rgba {
            a: light_alpha,
            ..rgb(0)
        }
    } else {
        Rgba {
            a: dark_alpha,
            ..rgb(ON_ACCENT)
        }
    }
}

pub const SCROLLBAR_WIDTH: Pixels = px(10.);
pub const SCROLLBAR_INSET: Pixels = px(3.);
pub const SCROLLBAR_MIN_THUMB: Pixels = px(42.);
pub const SCROLLBAR_NEAR: Pixels = px(24.);

pub fn scrollbar_thumb(light: bool, strong: bool) -> Rgba {
    match (light, strong) {
        (true, false) => Rgba {
            a: 0.36,
            ..rgb(0x526174)
        },
        (true, true) => Rgba {
            a: 0.58,
            ..rgb(0x526174)
        },
        (false, false) => Rgba {
            a: 0.42,
            ..rgb(0x94a3b8)
        },
        (false, true) => Rgba {
            a: 0.64,
            ..rgb(0xcbd5e1)
        },
    }
}

pub fn selected_control(light: bool, original: bool, foreground: u32) -> Rgba {
    if original {
        tint(light, 0.09, 0.14)
    } else {
        Rgba {
            a: 0.11,
            ..rgb(foreground)
        }
    }
}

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

pub fn tour_backdrop(light: bool) -> Rgba {
    Rgba {
        a: if light { 163. / 255. } else { 199. / 255. },
        ..rgb(0)
    }
}

pub fn quick_look_backdrop() -> Rgba {
    Rgba {
        a: 112. / 255.,
        ..rgb(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_search_marks_use_the_released_index_colors() {
        // These rules come from linux-0.4.1's file-manager-index.css.
        let css = include_str!("../../tests/fixtures/linux-0.4.1-index-colors.css");
        for (selector, tokens) in [
            (".fm-index-mark {", LIGHT),
            (":root[data-theme=\"dark\"] .fm-index-mark {", DARK),
        ] {
            let (_, rule) = css.split_once(selector).unwrap();
            let (declarations, _) = rule.split_once('}').unwrap();
            for (name, actual) in [
                ("--fm-index-ready", tokens.index_ready),
                ("--fm-index-busy", tokens.index_busy),
            ] {
                let expected = declarations
                    .lines()
                    .filter_map(|line| line.trim().split_once(':'))
                    .find_map(|(key, value)| {
                        (key == name).then(|| value.trim().trim_end_matches(';'))
                    })
                    .unwrap();
                assert_eq!(format!("#{actual:06x}"), expected, "{selector} {name}");
            }
        }
    }

    #[test]
    fn original_question_words_and_badges_use_the_released_ink() {
        // Chromium sampled a one-pixel canvas filled with the computed
        // .fm-chat-words and .fm-chat-badge Question styles from linux-0.4.1.
        let expected: serde_json::Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/linux-0.4.1-question-colors.json"
        ))
        .unwrap();
        for (mode, foreground) in [("light", LIGHT.text), ("dark", DARK.text)] {
            for (name, badge) in [("question", false), ("questionBadge", true)] {
                let actual = question_color(mode == "light", foreground, badge);
                assert_eq!(format!("#{actual:06x}"), expected[mode][name]);
            }
        }
    }

    #[test]
    fn paper_question_colors_mix_the_palette_text_with_attention() {
        use super::super::Palette;

        // Apply the released CSS's 50% and 88% sRGB mixes to the tagged Paper
        // foregrounds, rounding each channel to the nearest integer.
        for (light, question, badge) in [(true, 0x654c14, 0x8d6305), (false, 0xf4d07a, 0xf5bb2e)] {
            let foreground = Palette::Paper.ground(light).text;
            assert_eq!(question_color(light, foreground, false), question);
            assert_eq!(question_color(light, foreground, true), badge);
        }
    }
}

pub const FOLDER_COLOR_PRESETS: [(&str, u32); 24] = [
    ("Slate", 0x64748b),
    ("Stone", 0xa8a29e),
    ("Sand", 0xd6a46b),
    ("Cocoa", 0xa47551),
    ("Rose", 0xf43f5e),
    ("Coral", 0xfb7185),
    ("Orange", 0xf97316),
    ("Amber", 0xf59e0b),
    ("Yellow", 0xeab308),
    ("Lime", 0x84cc16),
    ("Sage", 0x84a98c),
    ("Green", 0x22c55e),
    ("Forest", 0x15803d),
    ("Mint", 0x6ee7b7),
    ("Teal", 0x14b8a6),
    ("Cyan", 0x06b6d4),
    ("Sky", 0x38bdf8),
    ("Blue", 0x3b82f6),
    ("Indigo", 0x6366f1),
    ("Violet", 0x8b5cf6),
    ("Lavender", 0xc4b5fd),
    ("Plum", 0xa855f7),
    ("Pink", 0xf472b6),
    ("Fuchsia", 0xd946ef),
];
