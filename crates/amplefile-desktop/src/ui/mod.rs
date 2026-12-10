//! File-window components based on the released Linux interface.

mod button;
pub mod colors;
mod ellipsis;
mod file_artwork;
mod file_panels;
mod files;
pub mod icons;
mod rows;
mod search;
mod surfaces;
mod tabs;
pub mod tokens;

pub use button::{Button, ButtonSize, ButtonVariant, IconButton, IconButtonSize, ToolGroup};
pub use file_artwork::FileArtwork;
pub use file_panels::{ItemInfo, PreviewFrame, TrashBar};
pub use files::{ColumnHeader, EmptyFiles, FileRow, FileTile, PathBar, ResultColumns};
pub use rows::{
    InfoRow, ListHeader, ListRow, MenuRow, NavRow, NavRowKind, SectionHeader, Toggle, UpdateRow,
    chat_heading_label,
};
pub use search::{BestMatch, SearchAsk, SearchScope};
pub use surfaces::{Card, Chip, DialogFrame, Field, FieldKind};
pub use tabs::FolderTabs;

use gpui::{Div, Rgba, SharedString, div, prelude::*};
use tokens::{Metrics, Text};

/// Colors resolved by Appearance for the window that owns the component.
#[derive(Clone, Copy)]
pub struct Palette {
    pub text: Rgba,
    pub muted: Rgba,
    pub subtle: Rgba,
    pub control: Rgba,
    pub hover: Rgba,
    pub capsule: Rgba,
    pub selected: Rgba,
    pub stripe: Rgba,
    pub accent: Rgba,
    pub link: Rgba,
    pub on_accent: Rgba,
    pub danger: Rgba,
    pub card: Rgba,
    pub card_border: Rgba,
    pub field: Rgba,
    pub field_border: Rgba,
    pub switch_on: Rgba,
    pub switch_thumb: Rgba,
}

#[derive(Clone, Copy)]
pub struct Ui {
    pub metrics: Metrics,
    pub palette: Palette,
    pub reduce_motion: bool,
}

impl Ui {
    /// Single-line labels used by the release's text-overflow: ellipsis rules.
    pub fn ellipsis(self, value: impl Into<SharedString>, style: Text) -> Div {
        self.metrics
            .text(
                row()
                    .min_w_0()
                    .min_h(self.metrics.line(style))
                    .overflow_hidden(),
                style,
            )
            .child(ellipsis::Ellipsis(value.into()))
    }
}

fn row() -> Div {
    div().flex().items_center()
}

fn column() -> Div {
    div().flex().flex_col()
}
