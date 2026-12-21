use super::{Ui, button::feedback, column, icons, row, tokens::*};
use gpui::{
    App, Div, ElementId, FontWeight, MouseButton, Pixels, Rgba, ScrollHandle, SharedString,
    Stateful, Styled, Window, div, prelude::*,
};
use std::rc::Rc;

/// .settings-window, .settings-tabs, .settings-content and .settings-page-title.
pub struct SettingsPane {
    pub compact: bool,
    pub inline_about: bool,
    pub content_width: Pixels,
}

impl SettingsPane {
    pub fn layout(viewport: gpui::Size<Pixels>, metrics: Metrics, pages: usize) -> Self {
        let width = (viewport.width - DIALOG_VIEWPORT_INSET).min(SETTINGS_WIDTH);
        let height = (viewport.height - DIALOG_VIEWPORT_INSET).min(SETTINGS_HEIGHT);
        // Include the Settings heading, rail insets and inter-tab gaps. Use
        // one horizontal row when a vertical list would hide destinations.
        let heading = metrics.line(Text::Caption) + SPACE_6 * 2.;
        let rail = SPACE_10
            + SPACE_12
            + heading
            + Self::tab_height(metrics) * pages as f32
            + SPACE_1 * pages.saturating_sub(1) as f32;
        let compact = width < SETTINGS_NARROW_WIDTH || height < rail;
        // The horizontal page rail costs a second header. Keep About's
        // update action and its status together above the fold.
        let body = height - SETTINGS_HEADER_HEIGHT * if compact { 2. } else { 1. };
        let stacked_about = ABOUT_ICON_SIZE
            + metrics.line(Text::Display)
            + metrics.line(Text::Compact) * 3.
            + metrics.line(Text::Settings)
            + metrics.settings_detail_row()
            + SPACE_16 * 3.
            + SPACE_28;
        let content_width = width
            - SPACE_24 * 2.
            - SPACE_10
            - if compact {
                Pixels::ZERO
            } else {
                SETTINGS_RAIL_WIDTH
            };
        Self {
            compact,
            inline_about: body < stacked_about,
            content_width,
        }
    }

    fn tab_height(metrics: Metrics) -> Pixels {
        metrics.nav_row().max(SPACE_28)
    }

    pub fn automation_rail_width(content_width: Pixels) -> Pixels {
        if content_width < SETTINGS_AUTOMATION_SPLIT {
            content_width
        } else {
            SETTINGS_AUTOMATION_SIDEBAR
        }
    }

    pub fn frame(ui: Ui, narrow: bool, panel: Rgba) -> Div {
        ui.metrics
            .text(div().size_full().flex(), Text::Settings)
            .when(narrow, |frame| frame.flex_col())
            .bg(panel)
            .rounded(RADIUS_DIALOG)
            .text_color(ui.palette.text)
    }

    pub fn rail(
        ui: Ui,
        narrow: bool,
        sidebar: Rgba,
        tabs: impl IntoElement,
        close: impl IntoElement,
    ) -> Div {
        if narrow {
            row()
                .h(SETTINGS_HEADER_HEIGHT)
                .rounded_tl(RADIUS_DIALOG)
                .rounded_tr(RADIUS_DIALOG)
                .px(SPACE_10)
                .gap(SPACE_8)
                .flex_shrink_0()
                .border_b(BORDER)
                .border_color(ui.palette.card_border)
                .bg(sidebar)
                .child(tabs)
                .child(close)
        } else {
            column()
                .w(SETTINGS_RAIL_WIDTH)
                .h_full()
                .rounded_tl(RADIUS_DIALOG)
                .rounded_bl(RADIUS_DIALOG)
                .p(SPACE_10)
                .pb(SPACE_12)
                .flex_shrink_0()
                .border_r(BORDER)
                .border_color(ui.palette.card_border)
                .bg(sidebar)
                .child(
                    ui.metrics
                        .text(div(), Text::Caption)
                        .px(SPACE_8)
                        .py(SPACE_6)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ui.palette.subtle)
                        .child("Settings"),
                )
                .child(tabs)
        }
    }

    pub fn tabs(scroll: &ScrollHandle, narrow: bool) -> Stateful<Div> {
        div()
            .id("settings-nav-pages")
            .track_scroll(scroll)
            .flex()
            .gap(SPACE_1)
            .min_h_0()
            .map(|tabs| {
                if narrow {
                    tabs.flex_1().min_w_0().overflow_x_scroll().items_center()
                } else {
                    tabs.flex_col().h_full().overflow_y_scroll()
                }
            })
    }

    /// .settings-tab and .settings-nav-icon. The Settings view owns roving focus.
    pub fn tab(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        glyph: &'static str,
        selected: bool,
        narrow: bool,
    ) -> Stateful<Div> {
        // Keep every destination on screen in the horizontal layout. The
        // heading below names the current page and each icon has its own
        // accessible label and tooltip. Resizing must not reorder tabs.
        let tab = row()
            .id(id)
            .map(|tab| {
                if narrow {
                    tab.flex_1().min_w(SPACE_20 + SPACE_16).justify_center()
                } else {
                    tab.w_full().flex_shrink_0()
                }
            })
            .h(Self::tab_height(ui.metrics))
            .px(SPACE_8)
            .gap(SPACE_8)
            .rounded(RADIUS_CONTROL)
            .text_color(ui.palette.text)
            .child(
                row()
                    .size(if narrow { SPACE_20 } else { ICON_GUTTER })
                    .flex_shrink_0()
                    .justify_center()
                    .child(
                        icons::glyph(glyph, if narrow { SPACE_18 } else { ICON }).text_color(
                            if narrow && !selected {
                                ui.palette.muted
                            } else {
                                ui.palette.link
                            },
                        ),
                    ),
            )
            .when(!narrow, |tab| tab.child(ui.ellipsis(label, Text::Settings)));
        feedback(
            tab,
            ui,
            selected.then_some(ui.palette.selected),
            false,
            None,
        )
    }

    pub fn tab_focus(ui: Ui, tab: Stateful<Div>) -> Stateful<Div> {
        tab.focus(move |style| style.border(BORDER).border_color(ui.palette.link))
    }

    pub fn body(scroll: &ScrollHandle) -> Stateful<Div> {
        column()
            .id("settings-content")
            .gap(SPACE_18)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .pl(SPACE_24)
            .pr(SPACE_24 + SPACE_10)
            .pt(SPACE_6)
            .pb(SPACE_28)
    }

    pub fn content(
        ui: Ui,
        title: impl Into<SharedString>,
        close: Option<impl IntoElement>,
        body: impl IntoElement,
        scrollbar: impl IntoElement,
    ) -> Div {
        column()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(Self::page_header(ui, title, close))
            .child(
                column()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .child(scrollbar),
            )
    }

    pub fn page_header(
        ui: Ui,
        title: impl Into<SharedString>,
        close: Option<impl IntoElement>,
    ) -> Div {
        row()
            .h(SETTINGS_HEADER_HEIGHT)
            .flex_shrink_0()
            .pl(SPACE_24)
            .pr(SPACE_14)
            .child(
                ui.ellipsis(title, Text::Title)
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_1(),
            )
            .children(close)
    }
}

/// .customize-identity and the independently scrolling .connected-folder-appearance-sections.
pub struct CustomizePane;

impl CustomizePane {
    pub fn identity(ui: Ui) -> Div {
        row()
            .gap(SPACE_16)
            .flex_shrink_0()
            .px(SPACE_24)
            .pt(SPACE_9)
            .pb(SPACE_16)
            .border_b(BORDER)
            .border_color(ui.palette.card_border)
    }

    pub fn folder_preview(icon: impl IntoElement) -> Div {
        row()
            .w(CUSTOMIZE_FOLDER_PREVIEW)
            .flex_shrink_0()
            .justify_center()
            .child(icon)
    }

    pub fn sections(scroll: &ScrollHandle) -> Stateful<Div> {
        super::ListBox::layout("customize-sections", scroll)
            .flex_1()
            .gap(CUSTOMIZE_SECTION_GAP)
            .pl(SPACE_24)
            .pr(SPACE_24 + SCROLLBAR_WIDTH)
            .pt(SPACE_18)
            .pb(SPACE_28)
    }

    /// Icon cells fill tracks of at least 38 px, with 4 px between them.
    pub fn icon_grid(viewport: Pixels) -> Div {
        let width = (viewport - DIALOG_VIEWPORT_INSET).min(CUSTOMIZE_WIDTH)
            - SPACE_24 * 2.
            - SCROLLBAR_WIDTH
            - (SPACE_14 + BORDER) * 2.;
        let columns = ((width + SPACE_4) / (CUSTOMIZE_ICON_CELL + SPACE_4))
            .floor()
            .max(1.);
        div().grid().grid_cols(columns as u16).gap(SPACE_4)
    }

    pub fn icon_cell<S: Styled>(button: S) -> S {
        button
            .w_full()
            .h(CUSTOMIZE_ICON_CELL)
            .p_0()
            .rounded(SPACE_8)
    }

    pub fn color_grid() -> Div {
        div().grid().grid_cols(6).gap(SPACE_2).p(SPACE_8)
    }

    pub fn custom_color_pill<S: Styled + FluentBuilder>(ui: Ui, control: S) -> S {
        super::button::secondary_outline(
            ui,
            ui.metrics
                .text(control, Text::Compact)
                .h(CUSTOM_COLOR_HEIGHT)
                .gap(SPACE_8)
                .pl(SPACE_4)
                .pr(SPACE_10)
                .rounded(RADIUS_CONTROL)
                .bg(ui.palette.control)
                .text_color(ui.palette.text)
                .font_weight(FontWeight::MEDIUM),
        )
    }

    pub fn custom_color_dot<S: Styled>(ui: Ui, dot: S, color: Rgba) -> S {
        dot.rounded_full()
            .border(HAIRLINE)
            .border_color(ui.palette.field_border)
            .bg(ui.palette.card)
            .text_color(color)
    }

    pub fn color_control<S: Styled>(ui: Ui, button: S, selected: bool) -> S {
        ui.metrics
            .text(button, Text::Compact)
            .h(CUSTOMIZE_COLOR_HEIGHT)
            .min_w_0()
            .px(SPACE_6)
            .justify_start()
            .rounded(SPACE_8)
            .text_color(if selected {
                ui.palette.text
            } else {
                ui.palette.muted
            })
    }

    pub fn color_option(ui: Ui, label: impl Into<SharedString>, fill: Rgba, selected: bool) -> Div {
        row()
            .min_w_0()
            .gap(SPACE_8)
            .child(
                row()
                    .size(HEADING_ACTION)
                    .flex_shrink_0()
                    .justify_center()
                    .rounded(RADIUS_CAPSULE)
                    .bg(fill)
                    .when(selected, |dot| dot.child(icons::glyph("check", SMALL_ICON))),
            )
            .child(ui.ellipsis(label, Text::Compact))
    }
}

/// .keyboard-shortcut-row and its keycaps.
pub struct ShortcutRow;

impl ShortcutRow {
    pub fn key(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(row(), Text::Caption)
            .min_w(HEADING_ACTION)
            .h(HEADING_ACTION)
            .px(SPACE_5)
            .justify_center()
            .rounded(RADIUS_SMALL)
            .bg(ui.palette.capsule)
            .font_weight(FontWeight::MEDIUM)
            .child(label.into())
    }

    pub fn render(
        ui: Ui,
        label: impl Into<SharedString>,
        keys: impl IntoElement,
        divided: bool,
    ) -> Div {
        ui.metrics
            .text(row(), Text::Settings)
            .min_h(ui.metrics.shortcut_row())
            .px(SPACE_14)
            .py(SPACE_4)
            .gap(SPACE_12)
            .when(divided, |row| {
                row.border_t(BORDER).border_color(ui.palette.card_border)
            })
            .child(div().flex_1().min_w_0().child(label.into()))
            .child(keys)
    }
}

/// A .settings-section heading and its edge-to-edge settings rows.
pub struct SettingsRow;

impl SettingsRow {
    pub fn section(ui: Ui, heading: impl Into<SharedString>, card: impl IntoElement) -> Div {
        column()
            .min_w_0()
            .gap(SPACE_6)
            .child(Self::heading(ui, heading))
            .child(card)
    }

    pub fn layout(ui: Ui, divided: bool) -> Div {
        ui.metrics
            .text(row(), Text::Settings)
            .min_h(ui.metrics.settings_row())
            .justify_between()
            .gap(SPACE_16)
            .px(SPACE_14)
            .py(SPACE_6)
            .bg(ui.palette.card)
            .when(divided, |row| {
                row.border_t(BORDER).border_color(ui.palette.card_border)
            })
    }

    /// .about-card and .limits-rows are shorter than rows with controls.
    pub fn detail(ui: Ui, divided: bool) -> Div {
        Self::layout(ui, divided).min_h(ui.metrics.settings_detail_row())
    }

    pub fn heading(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::Compact)
            .px(SPACE_4)
            .min_h(ICON_GUTTER)
            .font_weight(FontWeight::SEMIBOLD)
            .child(label.into())
    }

    pub fn description(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::Description)
            .text_color(ui.palette.muted)
            .child(label.into())
    }

    /// .settings-list-row and its label, details and .settings-actions.
    pub fn list_item(
        ui: Ui,
        label: impl Into<SharedString>,
        details: impl IntoElement,
        actions: impl IntoElement,
        divided: bool,
    ) -> Div {
        Self::layout(ui, divided)
            .gap(SPACE_12)
            .py(SPACE_9)
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(SPACE_1)
                    .child(div().font_weight(FontWeight::MEDIUM).child(label.into()))
                    .child(details),
            )
            .child(actions)
    }

    /// The .settings-list starts below the top inset of its enclosing section.
    pub fn list_panel(ui: Ui, card: Div) -> Div {
        let inset = SPACE_18 + SPACE_28 * (ui.metrics.text_scale.factor() - 1.);
        super::Card::render(ui, [card]).pt(inset)
    }

    pub fn list_details() -> Div {
        column().gap(SPACE_1)
    }

    pub fn list_note(ui: Ui, text: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::Caption)
            .text_color(ui.palette.muted)
            .child(text.into())
    }

    pub fn list_actions() -> Div {
        row().flex_shrink_0().gap(SPACE_8)
    }

    pub fn render(
        ui: Ui,
        label: impl Into<SharedString>,
        description: Option<SharedString>,
        control: impl IntoElement,
        divided: bool,
    ) -> Div {
        Self::layout(ui, divided)
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(SPACE_1)
                    .child(label.into())
                    .children(description.map(|description| Self::description(ui, description))),
            )
            .child(control)
    }
}

/// .connect-ai, .connect-harness-row and .connect-harness-help.
pub struct ProviderChoice;

impl ProviderChoice {
    pub fn body() -> Div {
        column().pt(SPACE_14 + SPACE_3).gap(SPACE_16)
    }

    pub fn hint(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::Settings)
            .text_color(ui.palette.muted)
            .child(label.into())
    }

    pub fn button(
        ui: Ui,
        id: impl Into<ElementId>,
        divided: bool,
        disabled: bool,
    ) -> Stateful<Div> {
        let button = row()
            .id(id)
            .w_full()
            .min_h(CONNECT_AI_MODEL_HEIGHT)
            .justify_between()
            .gap(SPACE_12)
            .px(SPACE_14)
            .py(SPACE_9)
            .when(divided, |row| {
                row.border_t(BORDER).border_color(ui.palette.card_border)
            });
        feedback(button, ui, None, disabled, None)
    }

    pub fn label(
        ui: Ui,
        title: impl Into<SharedString>,
        status: impl Into<SharedString>,
        ready_ink: Option<Rgba>,
    ) -> Div {
        column()
            .gap(SPACE_2)
            .min_w_0()
            .child(
                ui.ellipsis(title, Text::Title)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                row()
                    .gap(SPACE_4)
                    .when_some(ready_ink, |line, ink| {
                        line.child(icons::glyph("check", SMALL_ICON).text_color(ink))
                    })
                    .child(
                        ui.ellipsis(status, Text::Settings)
                            .text_color(ready_ink.unwrap_or(ui.palette.muted)),
                    ),
            )
    }

    pub fn details(ui: Ui, text: impl Into<SharedString>, actions: impl IntoElement) -> Div {
        column().px(SPACE_14).pb(SPACE_10).gap(SPACE_6).child(
            row()
                .justify_between()
                .gap(SPACE_12)
                .child(Self::hint(ui, text).flex_1().min_w_0())
                .child(actions),
        )
    }
}

/// The .settings-tab-panel select and .model-catalog-trigger affordance.
pub struct Select;

impl Select {
    pub fn content_width(width: Pixels) -> Pixels {
        width - SPACE_10 * 2.
    }

    pub fn style<S: Styled>(ui: Ui, control: S) -> S {
        ui.metrics
            .text(control, Text::Settings)
            .min_w_0()
            .max_w_full()
            .h(ui.metrics.settings_button())
            .px(SPACE_10)
            .justify_start()
            .rounded(RADIUS_CONTROL)
            .bg(ui.palette.control)
            .text_color(ui.palette.text)
    }

    pub fn label(ui: Ui, value: impl Into<SharedString>) -> Div {
        Self::label_with_secondary_text(ui, value, None)
    }

    pub fn label_with_secondary_text(
        ui: Ui,
        value: impl Into<SharedString>,
        detail: Option<SharedString>,
    ) -> Div {
        // The kit wraps children in an intrinsic-width label. Honor the
        // width supplied by the selector before shaping long model names,
        // and reserve the arrow's space outside the two text runs.
        row()
            .flex_auto()
            .min_w_0()
            .overflow_hidden()
            .gap(SPACE_8)
            .child(
                row()
                    .min_w_0()
                    .flex_1()
                    .gap(SPACE_10)
                    .child(ui.ellipsis(value, Text::Settings))
                    .children(detail.map(|detail| {
                        ui.ellipsis(detail, Text::Caption)
                            .max_w(gpui::relative(0.45))
                            .text_color(ui.palette.muted)
                            .flex_shrink_0()
                    })),
            )
            .child(icons::glyph("model-arrows", CARET_ICON).text_color(ui.palette.muted))
    }

    pub fn focus_target(ui: Ui, trigger: Stateful<Div>) -> Stateful<Div> {
        trigger
            .rounded(RADIUS_CONTROL)
            .focus(move |style| style.border(BORDER).border_color(ui.palette.link))
    }
}

/// .ai-models-provider-item and .model-catalog-trigger aligned in two columns.
#[derive(Clone, Copy)]
pub struct ModelColumns {
    label: Pixels,
    picker: Pixels,
    compact: bool,
}

impl ModelColumns {
    fn reset_width(metrics: Metrics) -> Pixels {
        // Allow six em for “Use Default” plus the compact button's padding.
        metrics.font(Text::Compact) * 6. + (SPACE_10 + BORDER) * 2.
    }

    pub fn for_width(width: Pixels, metrics: Metrics) -> Self {
        let available = width - (BORDER + SPACE_14) * 2. - SPACE_16;
        let reset = Self::reset_width(metrics) + SPACE_8;
        let compact = available - width * 0.29 < SETTINGS_MODEL_PICKER_MIN_WIDTH + reset;
        let label = width * if compact { 0.34 } else { 0.29 };
        let picker = if compact {
            available - label
        } else {
            (width * 0.505).min(available - label - reset)
        };
        Self {
            label,
            picker: picker.max(Pixels::ZERO),
            compact,
        }
    }

    pub fn picker_width(self) -> Pixels {
        self.picker
    }

    pub fn label(self) -> Div {
        column()
            .w(self.label)
            .pr(SPACE_16)
            .min_w_0()
            .flex_shrink_0()
            .gap(SPACE_1)
    }

    pub fn row(self, ui: Ui, divided: bool) -> Div {
        SettingsRow::layout(ui, divided)
            .justify_start()
            .py(SPACE_9)
            .min_h(ui.metrics.settings_row() + SPACE_8)
    }

    pub fn controls(self) -> Div {
        div()
            .flex()
            .gap(if self.compact { SPACE_4 } else { SPACE_8 })
            .min_w_0()
            .map(|controls| {
                if self.compact {
                    controls.flex_col().items_start()
                } else {
                    controls.items_center()
                }
            })
    }
}

/// .theme-segmented-control and its selected .active button.
pub struct SegmentedControl;

impl SegmentedControl {
    pub fn layout(ui: Ui) -> Div {
        row()
            .max_w_full()
            .p(SPACE_2)
            .rounded(SPACE_8)
            .bg(ui.palette.capsule)
    }

    pub fn segment<S: Styled + FluentBuilder>(ui: Ui, segment: S, selected: bool) -> S {
        ui.metrics
            .text(segment, Text::Settings)
            .h(ui.metrics.compact_button())
            .px(SPACE_12)
            .rounded(RADIUS_COMPACT)
            .font_weight(FontWeight::MEDIUM)
            .when(selected, |segment| segment.bg(ui.palette.control))
    }
}

/// The compact numeric field in .recently-deleted-retention.
pub struct NumberField;

impl NumberField {
    pub fn input<S: Styled>(ui: Ui, input: S) -> S {
        ui.metrics
            .text(input, Text::Compact)
            .min_w_0()
            .w(SETTINGS_RETENTION_WIDTH)
            .h(SETTINGS_RETENTION_HEIGHT)
            .pl(SPACE_7)
            .pr(ICON)
            .rounded(RADIUS_COMPACT)
            .bg(ui.palette.field)
            .border_color(ui.palette.field_border)
    }

    pub fn render(
        ui: Ui,
        input: impl IntoElement,
        disabled: bool,
        on_step: impl Fn(&i64, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let on_step = Rc::new(on_step);
        let key_step = on_step.clone();
        row()
            .id("number-field")
            .group("number-field")
            .relative()
            .flex_shrink_0()
            .child(input)
            .when(!disabled, |field| {
                field
                    .capture_key_down(move |event, window, cx| {
                        let step = match event.keystroke.key.as_ref() {
                            "up" => 1,
                            "down" => -1,
                            _ => return,
                        };
                        key_step(&step, window, cx);
                        cx.stop_propagation();
                    })
                    .child(
                        column()
                            .id("number-field-steps")
                            .absolute()
                            .right(SPACE_2)
                            .top(SPACE_4)
                            .rounded(RADIUS_SMALL)
                            .bg(ui.palette.control)
                            .opacity(0.)
                            .group_hover("number-field", |style| style.opacity(1.))
                            .children([(1, "chevron-up"), (-1, "chevron-down")].map(
                                |(step, icon)| {
                                    let on_step = on_step.clone();
                                    row()
                                        .id(icon)
                                        .h(SPACE_12)
                                        .w(SMALL_ICON)
                                        .justify_center()
                                        .hover(move |style| style.bg(ui.palette.hover))
                                        .child(icons::glyph(icon, CARET_ICON))
                                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                            on_step(&step, window, cx);
                                            cx.stop_propagation();
                                        })
                                },
                            )),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::AppearancePreview;
    use gpui::{px, size};

    #[test]
    fn model_reset_stays_within_the_card_at_every_supported_width() {
        for scale in [
            TextScale::Compact,
            TextScale::Standard,
            TextScale::Comfortable,
            TextScale::Large,
        ] {
            let metrics = Metrics {
                text_scale: scale,
                density: Density::Spacious,
            };
            for width in 446..=822 {
                let width = px(width as f32);
                let columns = ModelColumns::for_width(width, metrics);
                let mut used = (BORDER + SPACE_14) * 2. + SPACE_16 + columns.label + columns.picker;
                if !columns.compact {
                    used += SPACE_8 + ModelColumns::reset_width(metrics);
                }
                assert!(used <= width + px(0.01));
                assert!(columns.picker >= SETTINGS_MODEL_PICKER_MIN_WIDTH);
            }
        }
    }

    #[test]
    fn settings_keep_all_pages_reachable_and_drop_secondary_preview_details_first() {
        let large = Metrics {
            text_scale: TextScale::Large,
            density: Density::Spacious,
        };
        for pages in [10, 11] {
            let short = SettingsPane::layout(size(px(1024.), px(420.)), large, pages);
            let narrow = SettingsPane::layout(size(px(740.), px(720.)), large, pages);
            let wide = SettingsPane::layout(size(px(1024.), px(720.)), large, pages);
            assert!(short.compact && narrow.compact && !wide.compact);
            assert!(short.inline_about);
            assert!(!narrow.inline_about && !wide.inline_about);
            assert_eq!(
                short.content_width,
                wide.content_width + SETTINGS_RAIL_WIDTH
            );
            assert!(AppearancePreview::shows_modified(wide.content_width));
            let split = SettingsPane::layout(
                size(SETTINGS_NARROW_WIDTH + DIALOG_VIEWPORT_INSET, px(720.)),
                large,
                pages,
            );
            assert!(!split.compact && !AppearancePreview::shows_modified(split.content_width));
        }
    }
}
