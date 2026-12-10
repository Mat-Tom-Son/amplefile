use super::{Ui, row, tokens::*};
use gpui::{Div, ElementId, Hsla, Rgba, Stateful, div, prelude::*};

/// .fm-scope and .fm-pill, immediately above the search results.
pub struct SearchScope;

impl SearchScope {
    pub fn bar(ui: Ui, line: Rgba) -> Div {
        ui.metrics
            .text(row(), Text::Compact)
            .h(SEARCH_SCOPE_HEIGHT)
            .flex_shrink_0()
            .px(SPACE_18)
            .gap(SPACE_6)
            .border_t(BORDER)
            .border_color(line)
            .text_color(ui.palette.muted)
    }

    pub fn choice(ui: Ui, selected: bool, label: impl Into<gpui::SharedString>) -> Div {
        row()
            .h(SEARCH_PILL_HEIGHT)
            .min_w_0()
            .max_w(SEARCH_SCOPE_MAX)
            .px(SPACE_10)
            .rounded_full()
            .text_color(ui.palette.text)
            .when(selected, |pill| pill.bg(ui.palette.selected))
            .child(ui.ellipsis(label, Text::Compact))
    }
}

/// .fm-best-h and .fm-best-hit, above the ordinary result table.
pub struct BestMatch;

/// .fm-ask-row and its icon, label, and Return hint.
pub struct SearchAsk;

impl SearchAsk {
    pub fn render(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<gpui::SharedString>,
    ) -> Stateful<Div> {
        let accent = Hsla::from(ui.palette.accent);
        row()
            .id(id)
            .tab_index(0)
            .h(ui.metrics.search_ask())
            .mx(SPACE_8)
            .mt(SPACE_6)
            .mb(SPACE_8)
            .px(SPACE_10)
            .gap(SPACE_8)
            .rounded(RADIUS_CONTROL)
            .bg(accent.opacity(0.14))
            .hover(move |button| button.bg(accent.opacity(0.22)))
            .text_color(ui.palette.link)
            .child(super::icons::glyph("sparkle", ICON))
            .child(ui.ellipsis(label, Text::Body).flex_1())
            .child(
                ui.metrics
                    .text(div(), Text::Caption)
                    .flex_shrink_0()
                    .text_color(ui.palette.subtle)
                    .child("Return"),
            )
    }
}

impl BestMatch {
    pub fn heading(ui: Ui) -> Div {
        ui.metrics
            .text(div(), Text::Compact)
            .pt(SPACE_6)
            .pb(SPACE_4)
            .px(SPACE_4)
            .text_color(ui.palette.muted)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child("Best Matches")
    }

    pub fn layout(ui: Ui, selected: bool) -> Div {
        row()
            .w_full()
            .items_start()
            .gap(SPACE_8)
            .px(SPACE_8)
            .py(SPACE_5)
            .rounded(RADIUS_COMPACT)
            .when(selected, |hit| hit.bg(ui.palette.selected))
    }

    pub fn text(
        ui: Ui,
        title: impl Into<gpui::SharedString>,
        location: Option<gpui::SharedString>,
        metadata: Option<Div>,
        excerpt: gpui::SharedString,
    ) -> Div {
        super::column()
            .flex_1()
            .min_w_0()
            .gap(SPACE_1)
            .child(
                row()
                    .items_baseline()
                    .gap(SPACE_8)
                    .child(
                        ui.ellipsis(title, Text::Body)
                            .max_w(gpui::relative(0.6))
                            .font_weight(gpui::FontWeight::MEDIUM),
                    )
                    .children(location.map(|name| {
                        ui.ellipsis(name, Text::Caption)
                            .text_color(ui.palette.subtle)
                    })),
            )
            .children(metadata)
            .when(!excerpt.is_empty(), |content| {
                content.child(
                    ui.metrics
                        .text(div(), Text::Compact)
                        .whitespace_normal()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(ui.palette.muted)
                        .child(excerpt),
                )
            })
    }

    pub fn metadata(ui: Ui, location: Option<String>, fresh: bool, strong: bool) -> Option<Div> {
        (location.is_some() || !fresh || !strong).then(|| {
            ui.metrics
                .text(row(), Text::Caption)
                .min_w_0()
                .gap(SPACE_8)
                .text_color(ui.palette.subtle)
                .children(location.map(|text| ui.ellipsis(text, Text::Caption)))
                .when(!fresh, |meta| {
                    meta.child(div().italic().child("Changed since indexed"))
                })
                .when(!strong, |meta| {
                    meta.child(div().italic().child("Possibly related"))
                })
        })
    }
}
