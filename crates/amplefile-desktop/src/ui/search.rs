use super::{Ui, row, tokens::*};
use gpui::{Div, ElementId, Hsla, Rgba, SharedString, Stateful, div, prelude::*};
use std::ops::Range;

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

/// .fm-col-match mark in an ordinary text result.
pub struct SearchMatch;

impl SearchMatch {
    pub fn render(ui: Ui, excerpt: impl Into<SharedString>, query: &str, selected: bool) -> Div {
        let excerpt = excerpt.into();
        let mark = match_range(&excerpt, query).map(|range| super::ellipsis::Mark {
            range,
            color: if selected {
                gpui::white().opacity(0.3)
            } else {
                Hsla::from(gpui::rgb(super::colors::SEARCH_MATCH)).opacity(0.42)
            },
        });
        ui.ellipsized(excerpt, Text::Body, super::ellipsis::Trim::End, mark)
    }
}

fn match_range(excerpt: &str, query: &str) -> Option<Range<usize>> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    let start = excerpt.to_lowercase().find(&query)?;
    let end = start + query.len();
    // A lowercase expansion can occupy more bytes than the displayed character.
    let mut folded_offset = 0;
    let mut displayed = None;
    for (offset, character) in excerpt.char_indices() {
        folded_offset += character.to_lowercase().map(char::len_utf8).sum::<usize>();
        if folded_offset > start {
            let from = *displayed.get_or_insert(offset);
            if folded_offset >= end {
                return Some(from..offset + character.len_utf8());
            }
        }
    }
    None
}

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
            .w_full()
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

#[cfg(test)]
mod tests {
    use super::match_range;

    #[test]
    fn marks_the_original_spelling_after_utf8_and_case_expansions() {
        for (excerpt, query, expected) in [
            (
                "…The plot has Twelve Samples.",
                "twelve samples",
                Some("Twelve Samples"),
            ),
            (
                "İstanbul and field notes",
                " FIELD NOTES ",
                Some("field notes"),
            ),
            ("Notes from İPEK", "i", Some("İ")),
            ("A literal [note]", "[note]", Some("[note]")),
            ("No Match", "missing", None),
            ("No Match", " ", None),
        ] {
            assert_eq!(
                match_range(excerpt, query).map(|range| &excerpt[range]),
                expected
            );
        }
    }
}
