use super::{Ui, button::feedback, icons, row, tokens::*};
use gpui::{Div, ElementId, FontWeight, Pixels, SharedString, Stateful, div, prelude::*};

#[derive(Clone, Copy, Debug)]
pub enum SectionKind {
    StandardFolders,
    ConnectedFolders,
    Chats,
}

/// .fm-sidebar-heading, including a slot for the .fm-heading-add action.
pub struct SectionHeader;

impl SectionHeader {
    pub fn render(
        ui: Ui,
        kind: SectionKind,
        label: impl IntoElement,
        action: Option<impl IntoElement>,
    ) -> Div {
        let height = match kind {
            SectionKind::StandardFolders => ui.metrics.standard_heading(),
            SectionKind::ConnectedFolders | SectionKind::Chats => ui.metrics.heading(),
        };
        ui.metrics
            .text(row(), Text::Caption)
            .h(height)
            .flex_shrink_0()
            .pt(SPACE_6)
            .pl(SPACE_8)
            .pr(SPACE_2)
            .gap(SPACE_4)
            .text_color(ui.palette.subtle)
            .font_weight(FontWeight::SEMIBOLD)
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children(action)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum NavRowKind {
    Folder { depth: usize },
    Chat { depth: usize },
}

/// .fm-sidebar-item and .fm-chat-row. The selected surface includes the indent.
pub struct NavRow;

impl NavRow {
    pub fn render(
        ui: Ui,
        id: impl Into<ElementId>,
        kind: NavRowKind,
        selected: bool,
    ) -> Stateful<Div> {
        let (height, depth) = match kind {
            NavRowKind::Folder { depth } => (ui.metrics.nav_row(), depth),
            NavRowKind::Chat { depth } => (ui.metrics.chat_row(), depth),
        };
        let base = ui
            .metrics
            .text(row(), Text::Body)
            .id(id)
            .h(height)
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .pl(ui.metrics.nav_gutter(depth))
            .pr(SPACE_8)
            .gap(SPACE_8)
            .rounded(RADIUS_CONTROL)
            .text_color(ui.palette.text);
        feedback(
            base,
            ui,
            selected.then_some(ui.palette.selected),
            false,
            None,
        )
    }

    pub fn icon(child: impl IntoElement) -> Div {
        row()
            .w(ICON_GUTTER)
            .flex_shrink_0()
            .justify_center()
            .child(child)
    }
}

/// Column headers share the release's single-line labels and sort marker.
pub struct ListHeader;

impl ListHeader {
    pub fn layout() -> Div {
        row().h(LIST_HEADER_HEIGHT).px(SPACE_8).mx(SPACE_8)
    }

    pub fn label(ui: Ui, title: &'static str) -> Div {
        ui.ellipsis(title, Text::Compact)
            .text_color(ui.palette.muted)
    }

    pub fn sort_button(
        ui: Ui,
        id: impl Into<ElementId>,
        title: &'static str,
        descending: Option<bool>,
        align_end: bool,
    ) -> Stateful<Div> {
        let heading = row()
            .id(id)
            .h(LIST_HEADER_HEIGHT - BORDER * 2.)
            .gap(SPACE_3)
            .text_color(if descending.is_some() {
                ui.palette.text
            } else {
                ui.palette.muted
            })
            .when(align_end, |heading| heading.justify_end().pr(SPACE_14))
            .child(ui.ellipsis(title, Text::Compact))
            .when_some(descending, |heading, descending| {
                heading.child(icons::glyph(
                    if descending {
                        "chevron-down"
                    } else {
                        "chevron-up"
                    },
                    SPACE_12,
                ))
            });
        feedback(heading, ui, None, false, None)
    }

    pub fn detail_widths(pane: Pixels) -> [Pixels; 3] {
        let available = (pane - SPACE_8 * 4.).max(SPACE_1);
        [
            available * 0.29,
            (available * 0.085).clamp(LIST_SIZE_COLUMN_MIN, LIST_SIZE_COLUMN_MAX),
            available * 0.235,
        ]
    }
}

/// .fm-row, including alternating and selected file-list rows.
pub struct ListRow;

impl ListRow {
    pub fn render(ui: Ui, stripe: bool, selected: bool) -> Div {
        ui.metrics
            .text(row(), Text::Body)
            .w_full()
            .h(ui.metrics.list_row())
            .min_w_0()
            .px(SPACE_8)
            .gap(SPACE_8)
            .rounded(RADIUS_COMPACT)
            .when(stripe, |row| row.bg(ui.palette.stripe))
            .when(selected, |row| row.bg(ui.palette.selected))
    }
}

/// .fm-menu-i, including the focused/hovered and disabled states.
pub struct MenuRow;

impl MenuRow {
    pub fn render(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        enabled: bool,
    ) -> Stateful<Div> {
        let palette = ui.palette;
        row()
            .id(id)
            .w_full()
            .min_h(ui.metrics.menu_row())
            .px(SPACE_10)
            .rounded(RADIUS_SMALL)
            .text_color(if enabled {
                palette.text
            } else {
                palette.subtle
            })
            .when(enabled, |row| {
                row.hover(|style| style.bg(palette.accent).text_color(palette.on_accent))
                    .focus(|style| style.bg(palette.accent).text_color(palette.on_accent))
            })
            .child(ui.ellipsis(label, Text::Body))
    }
}

/// .fm-crow, with the label at the leading edge and an ellipsized value.
pub struct InfoRow;

impl InfoRow {
    pub fn layout(ui: Ui) -> Div {
        ui.metrics
            .text(row(), Text::Body)
            .w_full()
            .min_h(ui.metrics.info_row())
            .gap(SPACE_10)
            .px(SPACE_12)
            .py(SPACE_6)
            .border_b(HAIRLINE)
            .border_color(ui.palette.card_border)
    }

    pub fn render(ui: Ui, label: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
        Self::layout(ui)
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(ui.palette.muted)
                    .child(label.into()),
            )
            .child(ui.ellipsis(value, Text::Body).flex_1().text_right())
    }
}

/// .fm-crow-btn with its .fm-sw and .fm-sw-knob. The row accepts an existing switch
/// element when the surface owns the switch's motion, focus, or accessibility.
pub struct Toggle;

impl Toggle {
    pub fn render(ui: Ui, label: impl Into<SharedString>, switch: impl IntoElement) -> Div {
        InfoRow::layout(ui)
            .child(div().flex_1().min_w_0().child(label.into()))
            .child(switch)
    }

    pub fn track(ui: Ui, checked: bool) -> Div {
        row()
            .w(SWITCH_WIDTH)
            .h(SWITCH_HEIGHT)
            .flex_shrink_0()
            .px(SPACE_2)
            .rounded(RADIUS_CAPSULE)
            .bg(if checked {
                ui.palette.switch_on
            } else {
                ui.palette.selected
            })
            .when(checked, |track| track.justify_end())
            .child(
                div()
                    .size(SWITCH_KNOB)
                    .rounded_full()
                    .bg(ui.palette.switch_thumb),
            )
    }
}

/// .fm-update, .fm-update-button and .fm-update-hide, sharing the sidebar row geometry.
pub struct UpdateRow;

impl UpdateRow {
    pub fn command(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        color: gpui::Rgba,
        disabled: bool,
    ) -> Stateful<Div> {
        let button = row()
            .id(id)
            .w_full()
            .h(ui.metrics.nav_row())
            .pr(SPACE_8 + HEADING_ACTION)
            .pl(SPACE_7)
            .gap(SPACE_8)
            .rounded(RADIUS_CONTROL)
            .text_color(if disabled {
                ui.palette.muted
            } else {
                ui.palette.text
            })
            .child(NavRow::icon(
                div().size(UPDATE_DOT).rounded_full().bg(color),
            ))
            .child(ui.ellipsis(label, Text::Body).flex_1());
        if disabled {
            button
        } else {
            feedback(button, ui, None, false, None)
        }
    }

    pub fn layout(main: impl IntoElement, action: Option<impl IntoElement>) -> Stateful<Div> {
        row()
            .id("app-update-row")
            .group("app-update")
            .relative()
            .w_full()
            .child(main)
            .children(action.map(|action| {
                row()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(UPDATE_HIDE_INSET)
                    .child(action)
            }))
    }

    pub fn hide(ui: Ui, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
        super::IconButton::new(ui, id, label, "close")
            .size(super::IconButtonSize::Heading)
            .build()
            .opacity(0.)
            .group_hover("app-update", |style| style.opacity(1.))
            .in_focus(|style| style.opacity(1.))
    }
}

/// The .fm-chats-disclosure glyph and label within a SectionHeader.
pub fn chat_heading_label(ui: Ui, caret: impl IntoElement, count: Option<impl IntoElement>) -> Div {
    row()
        .min_h(CHAT_HEADING_ACTION)
        .gap(SPACE_4)
        .text_color(ui.palette.subtle)
        .child(caret)
        .child("Chats")
        .children(count)
}
