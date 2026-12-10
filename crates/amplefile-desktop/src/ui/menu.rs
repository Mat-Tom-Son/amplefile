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
        viewport_height: Pixels,
        checks: bool,
        inline: bool,
    ) -> Stateful<Div> {
        let mut items = ui
            .metrics
            .text(column(), Text::Body)
            .id(id)
            .when(!inline, |items| items.p(SPACE_5).min_w(Self::MIN_WIDTH))
            .when(checks, |items| items.max_w(px(420.)))
            .max_h(viewport_height - Self::WINDOW_INSET * 2.)
            .overflow_y_scroll();
        items.style().align_items = Some(gpui::AlignItems::Stretch);
        items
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
