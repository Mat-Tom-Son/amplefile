//! Layout for the released file window's reusable file-content components.

use super::{ListRow, Ui, row, tokens::*};
use gpui::{Div, ElementId, Pixels, Rgba, Size, Stateful, div, prelude::*};

/// .fm-list-head and .fm-col, shared by file and result tables.
pub struct ColumnHeader;

impl ColumnHeader {
    pub fn bar(ui: Ui, border: Rgba) -> Div {
        row()
            .h(FILE_HEADER_HEIGHT)
            .flex_shrink_0()
            .mx(SPACE_8)
            .px(SPACE_8)
            .border_t(BORDER)
            .border_b(BORDER)
            .border_color(border)
            .text_color(ui.palette.muted)
    }

    pub fn cell(ui: Ui, label: &'static str, trailing: bool) -> Div {
        Self::label(ui, label, trailing, Text::Compact)
    }

    pub fn sort_cell(ui: Ui, label: &'static str, trailing: bool) -> Div {
        Self::label(ui, label, trailing, Text::Body)
    }

    fn label(ui: Ui, label: &'static str, trailing: bool, text: Text) -> Div {
        ui.metrics
            .text(row(), text)
            .min_w_0()
            .h_full()
            .gap(SPACE_3)
            .pr(if trailing { FILE_SIZE_INSET } else { SPACE_10 })
            .when(trailing, |cell| cell.justify_end().text_right())
            .child(ui.ellipsis(label, text))
    }
}

/// .fm-row and .fm-cell, including focused and inactive selection.
pub struct FileRow;

impl FileRow {
    pub fn render(ui: Ui, stripe: bool, selected: bool, focused: bool) -> Div {
        ListRow::render(ui, stripe, selected)
            .gap(Pixels::ZERO)
            .overflow_hidden()
            .when(selected && focused, |row| {
                row.bg(ui.palette.accent).text_color(ui.palette.on_accent)
            })
    }

    pub fn name() -> Div {
        row().gap(SPACE_6).min_w_0()
    }

    pub fn icon() -> Div {
        row().w(FILE_ROW_ICON_SLOT).justify_center().flex_shrink_0()
    }

    pub fn detail(ui: Ui, focused_selection: bool) -> Div {
        div()
            .min_w_0()
            .truncate()
            .pr(SPACE_10)
            .text_color(if focused_selection {
                gpui::Hsla::from(ui.palette.on_accent).opacity(0.9)
            } else {
                ui.palette.muted.into()
            })
    }
}

/// The three-column grid shared by Search and Recents.
pub struct ResultColumns;

impl ResultColumns {
    pub fn search(width: Pixels) -> [Pixels; 3] {
        let inside = (width - SPACE_16 * 2.).max(Pixels::ZERO);
        if width <= SEARCH_COMPACT_WIDTH {
            [inside / 2., inside / 2., Pixels::ZERO]
        } else {
            let name = (inside - RESULT_WHERE_COLUMN) / 2.25;
            [name, name * 1.25, RESULT_WHERE_COLUMN]
        }
    }

    pub fn detail(mut cell: Div) -> Div {
        cell.style().flex_grow = Some(1.25);
        cell.flex_basis(Pixels::ZERO)
    }

    pub fn location(cell: Div) -> Div {
        cell.w(RESULT_WHERE_COLUMN).flex_shrink_0()
    }
}

/// .fm-grid-row, .fm-tile, .fm-tile-icon and .fm-tile-name. A long selected
/// name can extend past its caption without resizing the virtual row.
pub struct FileTile;

impl FileTile {
    pub fn columns(width: Pixels) -> usize {
        ((width - SPACE_16 * 2. + SPACE_6) / (FILE_TILE_COLUMN + SPACE_6))
            .floor()
            .max(1.) as usize
    }

    pub fn stride(width: Pixels, columns: usize) -> Pixels {
        ((width - SPACE_16 * 2. + SPACE_6) * (1. / columns as f32)).max(FILE_TILE_ART_WIDTH)
    }

    pub fn layout(width: Pixels) -> Div {
        super::column()
            .relative()
            .items_center()
            .w(width - SPACE_6)
            .h(FILE_TILE_HEIGHT)
            .flex_shrink_0()
    }

    pub fn artwork(ui: Ui, selected: bool) -> Div {
        row()
            .justify_center()
            .w(FILE_TILE_ART_WIDTH)
            .h(FILE_TILE_ART_HEIGHT)
            .mt(SPACE_4)
            .rounded(RADIUS_CARD)
            .when(selected, |art| art.bg(ui.palette.selected))
    }

    pub fn position_artwork(art: Div, stride: Pixels, size: Size<Pixels>) -> Div {
        art.absolute()
            .left((stride - SPACE_6 - size.width) / 2.)
            .top(SPACE_4 + (FILE_TILE_ART_HEIGHT - size.height) / 2.)
    }

    pub fn caption_position() -> Div {
        Self::position_caption(row()).justify_center()
    }

    pub fn position_caption(caption: Div) -> Div {
        caption
            .absolute()
            .top(SPACE_4 + FILE_TILE_ART_HEIGHT + SPACE_6)
            .left(SPACE_2)
            .right(SPACE_2)
    }

    pub fn caption(ui: Ui, selected: bool, focused: bool) -> Div {
        div()
            .min_w_0()
            .max_w_full()
            .text_center()
            .text_size(ui.metrics.font(Text::Compact))
            .line_height(SPACE_16)
            .px(SPACE_4)
            .py(SPACE_1)
            .rounded(SPACE_4)
            .whitespace_normal()
            .when(!selected, |name| name.line_clamp(2).text_ellipsis())
            .when(selected, |name| {
                if focused {
                    name.bg(ui.palette.accent).text_color(ui.palette.on_accent)
                } else {
                    name.bg(ui.palette.selected)
                }
            })
    }
}

/// .fm-pathbar, .fm-crumbs, .fm-crumb, and .fm-goto-button.
pub struct PathBar;

impl PathBar {
    pub fn layout(ui: Ui, border: Rgba) -> Div {
        ui.metrics
            .text(row(), Text::Caption)
            .flex_shrink_0()
            .h(PATH_BAR_HEIGHT)
            .w_full()
            .gap(SPACE_2)
            .px(SPACE_14)
            .border_t(BORDER)
            .border_color(border)
            .text_color(ui.palette.muted)
    }

    pub fn trail() -> Div {
        row().flex_1().min_w_0().overflow_hidden()
    }

    pub fn go_to(ui: Ui, id: impl Into<ElementId>) -> Stateful<Div> {
        row()
            .id(id)
            .tab_index(0)
            .size(PATH_GO_TO_SIZE)
            .ml(-SPACE_6)
            .mr(SPACE_4)
            .justify_center()
            .flex_shrink_0()
            .rounded(RADIUS_SMALL)
            .border_1()
            .border_color(gpui::transparent_black())
            .focus(move |button| button.border_color(ui.palette.link))
            .hover(move |button| button.bg(ui.palette.hover).text_color(ui.palette.text))
            .child(super::icons::glyph("folder-open", PATH_GO_TO_ICON))
    }

    pub fn segment(
        ui: Ui,
        id: impl Into<ElementId>,
        label: String,
        width: Pixels,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .tab_index(0)
            .min_w_0()
            .max_w(width)
            .px(SPACE_4)
            .py(SPACE_2)
            .rounded(SPACE_4)
            .hover(move |button| button.bg(ui.palette.hover).text_color(ui.palette.text))
            .focus(move |button| button.bg(ui.palette.hover).text_color(ui.palette.text))
            .child(ui.ellipsis(label, Text::Caption))
    }

    pub fn label(ui: Ui, label: String) -> Div {
        ui.ellipsis(label, Text::Caption).px(SPACE_4).py(SPACE_2)
    }

    pub fn separator() -> impl gpui::IntoElement {
        super::icons::glyph("chevron", PATH_SEPARATOR_ICON)
            .flex_shrink_0()
            .opacity(0.55)
    }
}

/// .fm-empty, the file window's loading, empty, and error content.
pub struct EmptyFiles;

impl EmptyFiles {
    pub fn layout(ui: Ui) -> Div {
        ui.metrics
            .text(super::column(), Text::Body)
            .w_full()
            .items_center()
            .gap(SPACE_8)
            .px(SPACE_20)
            .py(FILE_EMPTY_INSET)
            .text_center()
            .text_color(ui.palette.subtle)
    }
}
