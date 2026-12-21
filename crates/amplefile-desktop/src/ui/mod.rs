//! File-window components based on the released Linux interface.

mod appearance;
mod button;
mod chrome;
pub mod colors;
mod conversation;
mod ellipsis;
mod file_artwork;
mod file_panels;
mod files;
pub mod icons;
mod menu;
pub mod motion;
mod overlays;
mod rows;
mod search;
mod settings;
mod surfaces;
mod tabs;
pub mod tokens;
mod tour;

pub use appearance::{AppearancePreview, PresetSwatch};
pub use button::{
    Button, ButtonSize, ButtonVariant, IconButton, IconButtonSize, ToolGroup, secondary_outline,
};
pub use chrome::WindowBrand;
pub use conversation::{
    ChatHeader, ChatPicture, ChildChatRow, ComposerMenu, ComposerMeta, Transcript, WorkQuestion,
    WorkSteps,
};
pub use file_artwork::FileArtwork;
pub use file_panels::{FolderHeader, ItemInfo, PreviewFrame, TrashBar};
pub use files::{ColumnHeader, EmptyFiles, FileRow, FileTile, PathBar, ResultColumns};
pub use menu::MenuSurface;
pub use overlays::{CompletionList, ModelCatalog, NoticeCard, PopoverSurface, Tooltip};
pub use rows::{
    InfoRow, ListHeader, ListRow, MenuRow, NavRow, NavRowKind, SectionHeader, Toggle, UpdateRow,
    chat_heading_label, section_heading_label,
};
pub use search::{BestMatch, SearchAsk, SearchMatch, SearchScope};
pub use settings::{
    CustomizePane, ModelColumns, NumberField, ProviderChoice, SegmentedControl, Select,
    SettingsPane, SettingsRow, ShortcutRow,
};
pub use surfaces::{Card, Chip, DialogFrame, Field, FieldKind, ListBox, PathSheetFrame};
pub use tabs::FolderTabs;
pub use tour::{TourCard, TourCardKind, TourPlacement};

use gpui::{Div, Rgba, SharedString, div, prelude::*};
use tokens::{Metrics, Text};

pub const INTER_SEMIBOLD_FAMILY: &str = "AmpleFile Inter Semibold";

pub fn load_interface_fonts(app: &gpui::App) -> gpui::Result<()> {
    use std::borrow::Cow::Borrowed;
    app.text_system().add_fonts(vec![
        Borrowed(include_bytes!("../../assets/InterVariable.ttf")),
        #[cfg(target_os = "linux")]
        Borrowed(include_bytes!("../../assets/Inter-Semibold.ttf")),
    ])
}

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
    pub window: Rgba,
    pub panel: Rgba,
    pub line: Rgba,
    pub menu_shadow: Rgba,
    pub popover_shadow: Rgba,
    pub catalog_shadow: Rgba,
    pub notice_shadow: Rgba,
    pub tooltip_fill: Rgba,
    pub tooltip_ink: Rgba,
    pub card: Rgba,
    pub card_border: Rgba,
    pub field: Rgba,
    pub field_border: Rgba,
    pub secondary_outline: Rgba,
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
        self.ellipsized(value.into(), style, ellipsis::Trim::End, None)
    }

    /// Fit filenames in a single shaped run so the extension directly follows
    /// the ellipsis and stays legible at every supported text size.
    pub fn file_label(self, name: impl Into<SharedString>, style: Text, folder: bool) -> Div {
        self.ellipsized(
            name.into(),
            style,
            if folder {
                ellipsis::Trim::End
            } else {
                ellipsis::Trim::Filename
            },
            None,
        )
    }

    /// .fm-goto-path keeps the name and nearest parents at the end.
    pub fn path_label(self, path: impl Into<SharedString>) -> Div {
        self.ellipsized(path.into(), Text::Compact, ellipsis::Trim::Start, None)
            .text_right()
    }

    fn ellipsized(
        self,
        value: SharedString,
        style: Text,
        trim: ellipsis::Trim,
        mark: Option<ellipsis::Mark>,
    ) -> Div {
        self.single_line(
            style,
            ellipsis::Ellipsis {
                text: value,
                trim,
                mark,
                clipped: None,
            },
        )
    }

    /// Only offer the full text on hover if the shaped line was shortened.
    /// Use the final width, including the space taken by icons and shortcuts.
    pub fn hinted_label(
        self,
        id: impl Into<gpui::ElementId>,
        value: impl Into<SharedString>,
        style: Text,
    ) -> gpui::Stateful<Div> {
        self.label_with_hint(id, value.into(), style, ellipsis::Trim::End)
    }

    /// Keep short qualifiers visible when many Connected Folders or Workers
    /// share a prefix. The hint still gives the entire original name.
    pub fn folder_label(
        self,
        id: impl Into<gpui::ElementId>,
        value: impl Into<SharedString>,
        style: Text,
    ) -> Div {
        div().min_w_0().child(
            self.label_with_hint(id, value.into(), style, ellipsis::Trim::Folder)
                .w_full(),
        )
    }

    fn label_with_hint(
        self,
        id: impl Into<gpui::ElementId>,
        text: SharedString,
        style: Text,
        trim: ellipsis::Trim,
    ) -> gpui::Stateful<Div> {
        use gpui::{AppContext, InteractiveElement, StatefulInteractiveElement};
        let clipped = std::rc::Rc::new(std::cell::Cell::new(false));
        self.single_line(
            style,
            ellipsis::Ellipsis {
                text: text.clone(),
                trim,
                mark: None,
                clipped: Some(clipped.clone()),
            },
        )
        .id(id)
        .tooltip(move |_, cx| {
            if clipped.get() {
                Tooltip::view(self, text.clone(), cx)
            } else {
                cx.new(|_| gpui::Empty).into()
            }
        })
    }

    fn single_line(self, style: Text, label: ellipsis::Ellipsis) -> Div {
        self.metrics
            .text(
                row()
                    .min_w_0()
                    .min_h(self.metrics.line(style))
                    .overflow_hidden(),
                style,
            )
            .child(label)
    }
}

fn row() -> Div {
    div().flex().items_center()
}

fn column() -> Div {
    div().flex().flex_col()
}
