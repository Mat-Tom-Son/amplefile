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
    Chrome,
    Stripe,
    Text,
    TextMuted,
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
pub const WARNING_TEXT: u32 = 0xe7a43c;
pub const CONNECTED_FOLDER_ART: (u32, u32, u32) = (0xef6586, 0xffc5d0, 0xf685a0);
pub const FOLDER_ART: (u32, u32, u32) = (0x368acf, 0xacddff, 0x67b6ef);
pub const DOCUMENT_PAPER: u32 = 0xf2f3fa;
pub const DOCUMENT_RULE: u32 = 0xc2c5d3;
pub const DOCUMENT_INK: u32 = 0x787b91;
pub const BRAND_MANILA: u32 = 0xeec165;
pub const BRAND_SIGNAL: u32 = 0x376ec5;
pub const PREVIEW_WORKSHOP: u32 = 0xb897d7;
pub const PREVIEW_GARDEN: u32 = 0x76b39a;
pub const PREVIEW_SYSTEM_ACCENT: u32 = 0x1976da;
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
    pub border: u32,
    pub button: u32,
    pub button_hover: u32,
    pub stripe: u32,
    pub chrome: u32,
    pub scrollbar_thumb: u32,
    pub accent_text: u32,
    pub selected_surface: u32,
    pub selected_outline: u32,
    pub switch_on: u32,
    pub danger_text: u32,
    pub success_text: u32,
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
    chrome: 0x23292a,
    scrollbar_thumb: 0x515158,
    accent_text: 0x4c9bff,
    selected_surface: 0x3d546b,
    selected_outline: 0x354b69,
    switch_on: 0x3486d8,
    danger_text: 0xffa39f,
    success_text: 0x86ca9e,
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
    chrome: 0xf1f1f4,
    scrollbar_thumb: 0xc7cbd1,
    accent_text: ACCENT,
    selected_surface: 0xc6dcf2,
    selected_outline: 0xa5c3e5,
    switch_on: 0x3486d8,
    danger_text: 0x9c2033,
    success_text: 0x216941,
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
