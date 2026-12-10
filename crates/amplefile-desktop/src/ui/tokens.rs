//! Geometry from the computed Linux 0.4.1 renderer fixture.

use gpui::{Pixels, Styled, px};

// The release uses intermediate gaps as well as its 4 px steps.
pub const SPACE_1: Pixels = px(1.);
pub const SPACE_2: Pixels = px(2.);
pub const SPACE_3: Pixels = px(3.);
pub const SPACE_4: Pixels = px(4.);
pub const SPACE_5: Pixels = px(5.);
pub const SPACE_6: Pixels = px(6.);
pub const SPACE_7: Pixels = px(7.);
pub const SPACE_9: Pixels = px(9.);
pub const SPACE_8: Pixels = px(8.);
pub const SPACE_10: Pixels = px(10.);
pub const SPACE_12: Pixels = px(12.);
pub const SPACE_14: Pixels = px(14.);
pub const SPACE_16: Pixels = px(16.);
pub const SPACE_18: Pixels = px(18.);
pub const SPACE_20: Pixels = px(20.);

pub const RADIUS_SMALL: Pixels = px(5.);
pub const RADIUS_COMPACT: Pixels = px(6.);
pub const RADIUS_CONTROL: Pixels = px(7.);
pub const RADIUS_CARD: Pixels = px(10.);
pub const RADIUS_DIALOG: Pixels = px(12.);
pub const RADIUS_SHEET: Pixels = px(14.);
pub const RADIUS_MESSAGE: Pixels = px(18.);
pub const RADIUS_CAPSULE: Pixels = px(999.);

// Chromium snaps the CSS 0.5 px card border up to 1 px at device scale 1.
pub const HAIRLINE: Pixels = px(0.5);
pub const BORDER: Pixels = px(1.);

pub const ICON: Pixels = px(16.);
pub const SMALL_ICON: Pixels = px(14.);
pub const CARET_ICON: Pixels = px(11.);
pub const ICON_GUTTER: Pixels = px(18.);
pub const SIDEBAR_INSET: Pixels = SPACE_10;
pub const SIDEBAR_TOP: Pixels = SPACE_16;
pub const NAV_FOOT_GUTTER: Pixels = SPACE_7;
pub const NAV_GUTTER: Pixels = px(21.);
pub const NAV_INDENT: Pixels = px(16.);
pub const NAV_LABEL_GAP: Pixels = SPACE_8;
pub const NAV_END: Pixels = SPACE_8;
pub const NAV_CARET_INSET: Pixels = SPACE_4;
pub const NAV_CARET_WIDTH: Pixels = px(15.);
pub const NAV_CHILD_CHAT_GUTTER: Pixels = px(47.);
pub const NAV_CHILD_CHAT_INDENT: Pixels = SPACE_12;
pub const NAV_EJECT_END: Pixels = px(30.);
pub const NAV_ACTION_INSET: Pixels = SPACE_2;
pub const TOOL_WIDTH: Pixels = px(28.);
pub const TOOL_HEIGHT: Pixels = px(26.);
pub const TOOLBAR_HEIGHT: Pixels = px(56.);
pub const TOOL_GROUP_HEIGHT: Pixels = px(32.);
pub const SEARCH_TOOL_WIDTH: Pixels = px(34.);
pub const SEARCH_EXPANDED_WIDTH: Pixels = px(236.);
pub const SEARCH_CLEAR_SIZE: Pixels = px(20.);
pub const NARROW_TOOLBAR_WIDTH: Pixels = px(480.);
pub const LIST_HEADER_HEIGHT: Pixels = px(28.);
pub const LIST_SIZE_COLUMN_MIN: Pixels = px(42.);
pub const LIST_SIZE_COLUMN_MAX: Pixels = px(94.);
pub const HEADING_ACTION: Pixels = px(20.);
pub const CHAT_HEADING_ACTION: Pixels = px(24.);
pub const UPDATE_DOT: Pixels = px(8.);
pub const UPDATE_HIDE_INSET: Pixels = SPACE_4;
pub const SWITCH_WIDTH: Pixels = px(34.);
pub const SWITCH_HEIGHT: Pixels = px(20.);
pub const SWITCH_KNOB: Pixels = px(16.);
pub const DIALOG_WIDTH: Pixels = px(420.);
pub const DIALOG_BUTTON_WIDTH: Pixels = px(84.);
pub const SEND_SIZE: Pixels = px(28.);
pub const TAB_BAR_HEIGHT: Pixels = px(38.);
pub const TAB_ACTIVE_MIN: Pixels = px(132.);
pub const TAB_INACTIVE_MIN: Pixels = px(38.);
pub const TAB_COMPACT_MAX: Pixels = px(72.);
pub const TAB_CLOSE_SIZE: Pixels = px(18.);
pub const TAB_ADD_SIZE: Pixels = px(26.);
pub const NOTICE_CLOSE: Pixels = px(22.);
pub const TAB_WIDTH: Pixels = px(200.);
pub const TAB_HEIGHT: Pixels = px(28.);
pub const TAB_GAP: Pixels = SPACE_2;
pub const FILE_WINDOW_LOCKUP_WIDTH: Pixels = px(216.85);
pub const FILE_WINDOW_LOCKUP_HEIGHT: Pixels = px(40.);
pub const SEARCH_FIELD_HEIGHT: Pixels = px(32.);
pub const DROP_TARGET_OUTLINE: Pixels = px(1.5);
// FileEntries, FileResultList, and the file-window footer.
pub const FILE_HEADER_HEIGHT: Pixels = px(28.);
pub const FILE_SIZE_INSET: Pixels = px(22.);
pub const FILE_SORT_ICON: Pixels = px(10.);
pub const FILE_ROW_ICON_SLOT: Pixels = px(22.);
pub const FILE_ROW_ICON: Pixels = px(18.);
pub const FILE_TILE_COLUMN: Pixels = px(110.);
pub const FILE_TILE_HEIGHT: Pixels = px(122.);
pub const FILE_TILE_STRIDE: Pixels = px(134.);
pub const FILE_TILE_ART_WIDTH: Pixels = px(80.);
pub const FILE_TILE_ART_HEIGHT: Pixels = px(74.);
pub const FILE_TILE_ICON: Pixels = px(56.);
pub const FILE_MODIFIED_COLUMN: Pixels = px(196.);
pub const FILE_SIZE_COLUMN: Pixels = px(96.);
pub const FILE_KIND_COLUMN: Pixels = px(172.);
pub const FILE_NARROW_SIZE_COLUMN: Pixels = px(76.);
pub const FILE_COMPACT_MODIFIED_COLUMN: Pixels = px(150.);
pub const FILE_COMPACT_WIDTH: Pixels = px(560.);
pub const FILE_NARROW_WIDTH: Pixels = px(760.);
pub const RESULT_WHERE_COLUMN: Pixels = px(160.);
pub const SEARCH_COMPACT_WIDTH: Pixels = px(620.);
pub const PATH_BAR_HEIGHT: Pixels = px(28.);
pub const PATH_GO_TO_SIZE: Pixels = px(22.);
pub const PATH_GO_TO_ICON: Pixels = px(15.);
pub const PATH_SEGMENT_NARROW: Pixels = px(48.);
pub const PATH_SEGMENT_MEDIUM: Pixels = px(100.);
pub const PATH_SEGMENT_WIDE: Pixels = px(220.);
pub const SELECTION_SCROLL_EDGE: Pixels = px(28.);
pub const SELECTION_SCROLL_MAX: Pixels = px(40.);
pub const X11_WHEEL_LINE: Pixels = px(40.);

pub const SEARCH_SCOPE_HEIGHT: Pixels = px(34.);
pub const SEARCH_SCOPE_MAX: Pixels = px(220.);
pub const SEARCH_LIST_OVERDRAW: Pixels = px(160.);
pub const PREVIEW_WIDTH: Pixels = px(760.);
pub const PREVIEW_HEIGHT: Pixels = px(620.);
pub const PREVIEW_SIDE_CLEARANCE: Pixels = px(48.);
pub const PREVIEW_VERTICAL_CLEARANCE: Pixels = px(96.);
pub const PREVIEW_HEADER_HEIGHT: Pixels = px(40.);
pub const PREVIEW_SHADOW_OFFSET: Pixels = px(24.);
pub const PREVIEW_SHADOW_BLUR: Pixels = px(60.);
pub const PREVIEW_CARD_ICON: Pixels = px(120.);
pub const PDF_VIEWPORT_FALLBACK_WIDTH: Pixels = px(100.);
pub const PDF_VIEWPORT_FALLBACK_SIDE: Pixels = px(134.);
pub const PDF_VIEWPORT_FALLBACK_VERTICAL: Pixels = px(150.);
pub const PDF_PAGE_HEIGHT_LIMIT: Pixels = px(1060.);
pub const TRASH_NOTE_BASIS: Pixels = px(260.);
pub const TRASH_DATE_COLUMN: Pixels = px(170.);
pub const TRASH_SIZE_COLUMN: Pixels = px(84.);
pub const TRASH_NARROW_WIDTH: Pixels = px(620.);
pub const TRASH_COMPACT_WIDTH: Pixels = px(460.);
pub const TRASH_COMPACT_DATE: Pixels = px(140.);
pub const INFO_THUMBNAIL_FRAME: Pixels = px(124.);
pub const INFO_SPECIAL_ICON: Pixels = px(34.);
pub const LINUX_TITLEBAR_HEIGHT: Pixels = px(39.);
pub const INFO_THUMBNAIL_HEIGHT: Pixels = px(120.);
pub const INFO_FOLDER_ART: Pixels = px(92.);
pub const INSPECTOR_TAB_HEIGHT: Pixels = px(28.);
pub const INSPECTOR_EMPTY_WIDTH: Pixels = px(175.);
pub const HISTORY_CHANGE_HEIGHT: Pixels = px(23.);
pub const SEARCH_PILL_HEIGHT: Pixels = px(22.);
pub const PATH_SEPARATOR_ICON: Pixels = px(10.);
pub const FILE_EMPTY_INSET: Pixels = px(48.);
pub const FILE_THUMBNAIL_WIDTH: Pixels = px(72.);
pub const FILE_THUMBNAIL_HEIGHT: Pixels = px(68.);
pub const MESSAGE_LINES: usize = 4;

const BODY_LEADING: f32 = 1.35;
const SETTINGS_LEADING: f32 = 1.4;
const TITLE_LEADING: f32 = 1.25;

/// The four --fm-scale values in the Appearance Text Size control.
#[derive(Clone, Copy, Debug, Default)]
pub enum TextScale {
    Compact,
    #[default]
    Standard,
    Comfortable,
    Large,
}

impl TextScale {
    pub const fn factor(self) -> f32 {
        match self {
            Self::Compact => 0.92,
            Self::Standard => 1.,
            Self::Comfortable => 1.08,
            Self::Large => 1.2,
        }
    }
}

/// The --fm-density multiplier for rows that participate in List Density.
#[derive(Clone, Copy, Debug, Default)]
pub enum Density {
    Compact,
    #[default]
    Standard,
    Spacious,
}

impl Density {
    const fn factor(self) -> f32 {
        match self {
            Self::Compact => 0.86,
            Self::Standard => 1.,
            Self::Spacious => 1.2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Text {
    Caption,
    Compact,
    Body,
    Emphasis,
    Title,
    Heading,
    TourTitle,
    TourBody,
    Settings,
}

impl Text {
    const fn base(self) -> f32 {
        match self {
            Self::Caption => 11.,
            Self::Compact => 12.,
            Self::Body | Self::Emphasis | Self::Settings | Self::TourBody => 13.,
            Self::Title => 15.,
            Self::Heading | Self::TourTitle => 17.,
        }
    }

    const fn leading(self) -> f32 {
        match self {
            Self::Title | Self::TourTitle => TITLE_LEADING,
            Self::TourBody => 1.48,
            Self::Settings => SETTINGS_LEADING,
            _ => BODY_LEADING,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Metrics {
    pub text_scale: TextScale,
    pub density: Density,
}

impl Metrics {
    pub fn font(self, style: Text) -> Pixels {
        px(style.base() * self.text_scale.factor())
    }

    pub fn line(self, style: Text) -> Pixels {
        self.font(style) * style.leading()
    }

    pub fn text<S: Styled>(self, element: S, style: Text) -> S {
        element
            .text_size(self.font(style))
            .line_height(self.line(style))
    }

    fn scaled(self, standard: f32) -> Pixels {
        px(standard * self.text_scale.factor())
    }

    fn row(self, standard: f32) -> Pixels {
        (self.scaled(standard) * self.density.factor()).max(self.line(Text::Body))
    }

    pub(super) fn control(self, standard: f32, style: Text) -> Pixels {
        px(standard).max(self.line(style) + SPACE_2)
    }

    pub fn standard_button(self) -> Pixels {
        self.control(28., Text::Emphasis)
    }

    pub fn compact_button(self) -> Pixels {
        self.control(24., Text::Compact)
    }

    pub fn settings_button(self) -> Pixels {
        self.control(26., Text::Settings)
    }

    pub fn tile(self) -> Pixels {
        self.row(34.)
    }

    pub fn heading(self) -> Pixels {
        self.scaled(30.)
            .max(self.line(Text::Caption) + SPACE_6)
            .max(CHAT_HEADING_ACTION + SPACE_6)
    }

    pub fn nav_row(self) -> Pixels {
        self.row(28.)
    }

    pub fn nav_gutter(self, depth: usize) -> Pixels {
        NAV_GUTTER + NAV_INDENT * depth as f32
    }

    pub fn sidebar_folder_icon(self) -> Pixels {
        self.scaled(17.4)
    }

    pub fn chat_row(self) -> Pixels {
        self.row(40.)
            .max(self.scaled(35.))
            .max(self.line(Text::Body) + self.line(Text::Caption) + SPACE_1)
    }

    pub fn file_icon(self) -> Pixels {
        self.scaled(18.)
    }

    pub fn list_row(self) -> Pixels {
        self.row(26.)
    }

    pub fn search_ask(self) -> Pixels {
        self.scaled(30.)
    }

    pub fn menu_row(self) -> Pixels {
        self.control(24., Text::Body)
    }

    pub fn info_row(self) -> Pixels {
        self.row(36.)
            .max(self.line(Text::Body) + SPACE_6 * 2. + HAIRLINE)
    }

    pub fn chip(self) -> Pixels {
        self.control(32., Text::Body)
    }

    pub fn suggestion_stack(self) -> Pixels {
        self.chip() * MESSAGE_LINES as f32 + SPACE_6 * (MESSAGE_LINES - 1) as f32
    }

    pub fn message_entry(self) -> Pixels {
        self.control(26., Text::Body)
    }

    pub fn message_field(self) -> Pixels {
        self.message_entry().max(SEND_SIZE) + (SPACE_4 + BORDER) * 2.
    }

    pub fn dialog_field(self) -> Pixels {
        self.control(30., Text::Body)
    }

    pub fn settings_field(self) -> Pixels {
        self.control(34., Text::Settings)
    }
}
