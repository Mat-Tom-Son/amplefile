use super::{Ui, button::feedback, column, tokens::*};
use gpui::{
    Div, ElementId, FontWeight, Pixels, Rgba, SharedString, Stateful, Styled, div, prelude::*, px,
    relative,
};

/// .appearance-preset and .appearance-preset-swatch.
pub struct PresetSwatch;

impl PresetSwatch {
    pub fn layout(
        ui: Ui,
        label: impl Into<SharedString>,
        selected: bool,
        swatch: impl IntoElement,
    ) -> Div {
        column()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(SPACE_8)
            .pb(SPACE_6)
            .child(swatch)
            .child(
                ui.ellipsis(label, Text::Caption)
                    .text_color(if selected {
                        ui.palette.link
                    } else {
                        ui.palette.muted
                    })
                    .when(selected, |label| label.font_weight(FontWeight::SEMIBOLD)),
            )
    }

    pub fn control(
        ui: Ui,
        id: impl Into<ElementId>,
        canvas: Rgba,
        selected: bool,
    ) -> Stateful<Div> {
        let button = column()
            .id(id)
            .w_full()
            .h(px(75.))
            .p(SPACE_10)
            .rounded(RADIUS_COMPACT)
            .border_0()
            .shadow(if selected {
                vec![gpui::BoxShadow {
                    color: ui.palette.link.into(),
                    offset: gpui::point(Pixels::ZERO, Pixels::ZERO),
                    blur_radius: Pixels::ZERO,
                    spread_radius: SPACE_2,
                }]
            } else {
                Vec::new()
            });
        feedback(button, ui, Some(canvas), false, None)
    }

    pub fn artwork(surface: Rgba, accent: Rgba, ink: Rgba) -> Div {
        let ink = Rgba { a: 0.35, ..ink };
        column()
            .w_full()
            .h_full()
            .p(SPACE_8)
            .gap(SPACE_6)
            .bg(surface)
            .rounded(RADIUS_SMALL)
            .child(
                div()
                    .w(relative(0.55))
                    .h(SPACE_5)
                    .rounded(SPACE_3)
                    .bg(accent),
            )
            .child(div().w(relative(0.85)).h(SPACE_4).rounded(SPACE_3).bg(ink))
            .child(div().w(relative(0.65)).h(SPACE_4).rounded(SPACE_3).bg(ink))
    }
}

/// Geometry of the live .appearance-settings-preview.
pub struct AppearancePreview;

impl AppearancePreview {
    pub const DATE_COLUMN: Pixels = px(128.);
    pub const SIDEBAR: Pixels = px(120.);
    pub const REPLY_COLUMN: Pixels = px(150.);

    /// The content width includes the card padding. Reserve space for the
    /// file glyph and name before offering a secondary column.
    pub fn shows_modified(content: Pixels) -> bool {
        let insets = (SPACE_14 + BORDER + SPACE_4 * 4.) * 2.;
        content >= insets + Self::SIDEBAR + Self::REPLY_COLUMN + px(130.) + Self::DATE_COLUMN
    }

    pub fn layout(ui: Ui, background: Rgba) -> Div {
        div()
            .flex()
            .w_full()
            .min_h(px(166.))
            .flex_shrink_0()
            .min_w_0()
            .gap(SPACE_4)
            .p(SPACE_4)
            .rounded(RADIUS_COMPACT)
            .overflow_hidden()
            .bg(background)
            .text_size(Self::font(ui))
            .line_height(Self::font(ui) + SPACE_4)
            .text_color(ui.palette.text)
    }

    fn font(ui: Ui) -> Pixels {
        (ui.metrics.font(Text::Body) - SPACE_3).clamp(SPACE_10, px(15.))
    }

    pub fn file_height(ui: Ui) -> Pixels {
        Self::font(ui) + SPACE_10
    }

    pub fn file_glyph(ui: Ui) -> Pixels {
        Self::font(ui) + SPACE_2
    }

    pub fn reading_text<S: Styled>(label: S, reading_size: f32) -> S {
        let size = px((reading_size - 3.).clamp(10., 16.));
        label.text_size(size).line_height(size + SPACE_4)
    }
}
