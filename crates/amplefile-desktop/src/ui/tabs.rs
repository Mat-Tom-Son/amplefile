use super::{FileArtwork, Ui, row, tokens::*};
use gpui::{Div, ElementId, Pixels, Rgba, Stateful, div, prelude::*, rgb};

/// .fm-tab-bar, .fm-tab-list, .fm-tab, and the circular tab controls.
pub struct FolderTabs;

impl FolderTabs {
    pub fn bar(ui: Ui, line: Rgba) -> Div {
        row()
            .relative()
            .h(TAB_BAR_HEIGHT)
            .flex_shrink_0()
            .gap(SPACE_4)
            .pl(SPACE_5)
            .pr(SPACE_10)
            .border_t(BORDER)
            .border_b(BORDER)
            .border_color(line)
            .bg(ui.palette.stripe)
    }

    pub fn strip(ui: Ui, id: impl Into<ElementId>) -> Stateful<Div> {
        row()
            .id(id)
            .gap(TAB_GAP)
            .min_w_0()
            .h_full()
            .px(SPACE_3)
            .overflow_x_scroll()
            .text_color(ui.palette.muted)
    }

    pub fn tab(selected: bool) -> Div {
        row()
            .relative()
            .flex_initial()
            .flex_basis(TAB_WIDTH)
            .w(TAB_WIDTH)
            .min_w(if selected {
                TAB_ACTIVE_MIN
            } else {
                TAB_INACTIVE_MIN
            })
            .max_w(TAB_WIDTH)
            .h(TAB_HEIGHT)
            .rounded(RADIUS_CONTROL)
    }

    pub fn title(
        ui: Ui,
        label: impl Into<gpui::SharedString>,
        selected: bool,
        compact: bool,
    ) -> Div {
        row()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(SPACE_7)
            .pl(SPACE_9)
            .pr(if compact { SPACE_9 } else { SPACE_4 })
            .text_color(if selected {
                ui.palette.text
            } else {
                ui.palette.muted
            })
            .child(FileArtwork::folder(
                SMALL_ICON,
                rgb(0x4a9de6),
                rgb(0x62b3f4),
            ))
            .child(ui.ellipsis(label, Text::Body))
    }

    pub fn tool(size: Pixels) -> Div {
        row().size(size).justify_center().rounded_full().flex_none()
    }

    pub fn drop_marker(accent: Rgba) -> Div {
        div()
            .absolute()
            .top(SPACE_3)
            .bottom(SPACE_3)
            .w(SPACE_2)
            .rounded_full()
            .bg(accent)
    }
}
