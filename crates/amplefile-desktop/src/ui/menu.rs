use super::{
    Ui, column, icons,
    motion::{FILE_MANAGER_PRESS_SCALE, control_transition},
    row,
    tokens::*,
};
use gpui::{
    BoxShadow, Div, ElementId, Pixels, SharedString, Stateful, Styled, div, point, prelude::*, px,
};

/// The renderer QuickMenu, .fm-menu and its separator and check columns.
pub struct MenuSurface;

impl MenuSurface {
    pub const WINDOW_INSET: Pixels = SPACE_4;
    pub const ANCHOR_GAP: Pixels = SPACE_4;
    pub const BRANCH_INDENT: Pixels = SPACE_12;
    pub const MIN_WIDTH: Pixels = px(228.);

    pub fn frame<S: Styled>(element: S, ui: Ui) -> S {
        let zero = Pixels::ZERO;
        element
            .rounded(RADIUS_CARD)
            .bg(ui.palette.window)
            .shadow(vec![
                BoxShadow {
                    color: ui.palette.menu_shadow.into(),
                    offset: point(zero, SPACE_12),
                    blur_radius: px(34.),
                    spread_radius: zero,
                },
                BoxShadow {
                    color: ui.palette.line.into(),
                    offset: point(zero, zero),
                    blur_radius: zero,
                    spread_radius: HAIRLINE,
                },
            ])
    }

    pub fn items(
        ui: Ui,
        id: impl Into<ElementId>,
        viewport: gpui::Size<Pixels>,
        inline: bool,
    ) -> Stateful<Div> {
        let mut items = ui
            .metrics
            .text(column(), Text::Body)
            .id(id)
            .max_w(Self::width(viewport))
            .when(!inline, |items| {
                items
                    .p(SPACE_5)
                    .min_w(Self::MIN_WIDTH)
                    .max_h(viewport.height - Self::WINDOW_INSET * 2.)
                    .overflow_y_scroll()
            });
        items.style().align_items = Some(gpui::AlignItems::Stretch);
        items
    }

    fn width(viewport: gpui::Size<Pixels>) -> Pixels {
        px(420.).min(viewport.width - Self::WINDOW_INSET * 2.)
    }

    pub fn command_label(ui: Ui, id: impl Into<ElementId>, text: SharedString) -> Stateful<Div> {
        ui.label_with_hint(id, text, Text::Body, super::ellipsis::Trim::Command)
    }

    /// Keep New Chat and its separator stationary. Only whole Chat rows
    /// count towards the scroll viewport, even when a branch expands.
    pub fn chat_list(
        ui: Ui,
        viewport: gpui::Size<Pixels>,
        new_chat: impl IntoElement,
        items: Stateful<Div>,
    ) -> Div {
        let row = ui.metrics.menu_row();
        let margins = SPACE_5 * 2. + SPACE_5 * 2. + BORDER; // padding and one separator
        let composer = COMPOSER_META_HEIGHT + SPACE_32 + SPACE_24;
        let free = viewport.height - TOOLBAR_HEIGHT - composer - margins;
        let visible_rows = ((free / row).floor() - 1.).clamp(1., 16.);
        ui.metrics
            .text(column(), Text::Body)
            .p(SPACE_5)
            .w(Self::width(viewport))
            .child(new_chat)
            .child(Self::separator(ui))
            .child(items.max_h(visible_rows * row).overflow_y_scroll())
    }

    pub fn separator(ui: Ui) -> Div {
        div()
            .h(BORDER)
            .flex_shrink_0()
            .my(SPACE_5)
            .mx(SPACE_8)
            .bg(ui.palette.line)
    }

    pub fn check(checked: bool) -> Div {
        row()
            .w(ICON)
            .flex_shrink_0()
            .children(checked.then(|| icons::glyph("check", SPACE_12)))
    }

    pub fn label(ui: Ui, label: SharedString) -> Div {
        Self::shortcut(ui, label)
            .text_color(ui.palette.muted)
            .px(SPACE_10)
            .py(SPACE_4)
    }

    pub fn shortcut(ui: Ui, label: SharedString) -> Div {
        ui.metrics
            .text(row(), Text::Compact)
            .flex_shrink_0()
            .child(label)
    }

    pub fn trigger(
        ui: Ui,
        id: impl Into<ElementId>,
        label: SharedString,
        expanded: bool,
        select: bool,
    ) -> Stateful<Div> {
        let mut trigger = ui
            .metrics
            .text(row(), Text::Body)
            .id(id)
            .gap(SPACE_4)
            .px(SPACE_7)
            .py(SPACE_4)
            .rounded(RADIUS_COMPACT)
            .child(label)
            .when(select, |trigger| {
                trigger
                    .border(BORDER)
                    .border_color(ui.palette.line)
                    .child(icons::glyph("chevron-down", SPACE_12))
            })
            .when(expanded, |trigger| trigger.bg(ui.palette.hover))
            .hover(|style| style.bg(ui.palette.hover));
        trigger
            .interactivity()
            .set_style_transition(control_transition(
                ui.reduce_motion,
                110,
                select.then_some(FILE_MANAGER_PRESS_SCALE),
            ));
        trigger
    }
}
