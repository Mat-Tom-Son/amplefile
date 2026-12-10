use super::{Ui, button::feedback, column, icons, row, tokens::*};
use gpui::{
    Div, ElementId, Entity, FontWeight, Pixels, Rgba, ScrollHandle, SharedString, Stateful, Styled,
    div, prelude::*,
};
use gpui_component::input::{Input, InputState};

/// .fm-card, the shared surface for Info and Automation rows.
pub struct Card;

impl Card {
    pub fn render(ui: Ui, children: impl IntoIterator<Item = impl IntoElement>) -> Div {
        column()
            .min_w_0()
            .overflow_hidden()
            .border(BORDER)
            .border_color(ui.palette.card_border)
            .rounded(RADIUS_CARD)
            .bg(ui.palette.card)
            .children(children)
    }
}

/// .fm-btn.fm-suggest, a full-width suggestion with a single ellipsized label.
pub struct Chip;

impl Chip {
    pub fn render(
        ui: Ui,
        id: impl Into<ElementId>,
        value: impl Into<SharedString>,
        disabled: bool,
    ) -> Stateful<Div> {
        let p = ui.palette;
        let chip = row()
            .id(id)
            .w_full()
            .min_w_0()
            .min_h(ui.metrics.chip())
            .px(SPACE_12)
            .gap(SPACE_7)
            .rounded(RADIUS_CONTROL)
            .shadow(vec![gpui::BoxShadow {
                color: p.card_border.into(),
                offset: gpui::point(Pixels::ZERO, Pixels::ZERO),
                blur_radius: Pixels::ZERO,
                spread_radius: HAIRLINE,
            }])
            .text_color(p.text)
            .child(icons::glyph("suggest-chat", SMALL_ICON).text_color(p.link))
            .child(ui.ellipsis(value, Text::Body).flex_1());
        feedback(chip, ui, Some(p.control), disabled, Some(0.95))
    }

    /// .fm-suggests reserves space for four requests while suggestions load.
    pub fn stack(ui: Ui, reserve: bool) -> Div {
        column().gap(SPACE_6).mb(SPACE_10).when(reserve, |column| {
            column.min_h(ui.metrics.suggestion_stack()).justify_end()
        })
    }
}

/// .text-input-modal, .modal-title and .text-input-modal-footer.
/// The caller owns modal focus and dismissal, and supplies its footer buttons.
pub struct DialogFrame;

impl DialogFrame {
    pub fn shell<S: Styled>(content: S) -> S {
        content.rounded(RADIUS_DIALOG).overflow_hidden().shadow_xl()
    }

    pub fn chrome<S: Styled>(ui: Ui, surface: S) -> S {
        surface
            .rounded(RADIUS_DIALOG)
            .border(BORDER)
            .border_color(ui.palette.card_border)
            .bg(ui.palette.card)
            .text_color(ui.palette.text)
            .overflow_hidden()
            .px(SPACE_20)
            .pt(SPACE_18)
            .pb(SPACE_20)
    }

    /// The default choice in a conflict review owns the Enter action.
    pub fn conflict_focus(ui: Ui, target: Stateful<Div>) -> Stateful<Div> {
        target
            .rounded(RADIUS_COMPACT)
            .focus(move |style| style.border(BORDER).border_color(ui.palette.link))
    }

    pub fn header(
        ui: Ui,
        title: impl IntoElement,
        close: Option<impl IntoElement>,
        compact: bool,
    ) -> Div {
        row()
            .flex_shrink_0()
            .justify_between()
            .gap(SPACE_12)
            .when(!compact, |header| {
                header.min_h(CHAT_HEADING_ACTION).mb(SPACE_14)
            })
            .child(
                ui.metrics
                    .text(div(), Text::Settings)
                    .min_w_0()
                    .when(compact, |title| title.flex_1())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(close)
    }

    pub fn footer() -> Div {
        row()
            .flex_shrink_0()
            .justify_end()
            .mt(SPACE_18)
            .gap(SPACE_8)
    }

    /// .text-input-modal-content and the label above the editable field.
    pub fn fields() -> Div {
        column().gap(SPACE_10)
    }

    pub fn labeled_field(ui: Ui, label: impl IntoElement, input: impl IntoElement) -> Div {
        column()
            .gap(SPACE_6)
            .child(
                ui.metrics
                    .text(div(), Text::Compact)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui.palette.muted)
                    .child(label),
            )
            .child(input)
    }

    pub fn paragraph(ui: Ui, body: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::DialogParagraph)
            .mb(SPACE_4)
            .text_color(ui.palette.muted)
            .child(body.into())
    }

    /// .fm-clash-items details align their labels before the file metadata.
    pub fn conflict_item(
        ui: Ui,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Div {
        row()
            .items_start()
            .gap(SPACE_10)
            .child(
                ui.metrics
                    .text(div(), Text::Compact)
                    .flex_shrink_0()
                    .w(CONFLICT_ITEM_LABEL_WIDTH)
                    .text_color(ui.palette.muted)
                    .child(label.into()),
            )
            .child(div().min_w_0().flex_1().child(value.into()))
    }

    pub fn render(
        ui: Ui,
        title: impl Into<SharedString>,
        close: impl IntoElement,
        body: impl IntoElement,
        footer: impl IntoIterator<Item = impl IntoElement>,
    ) -> Div {
        Self::chrome(ui, column().w(DIALOG_WIDTH).max_w_full())
            .child(Self::header(ui, title.into(), Some(close), false))
            .child(body)
            .child(Self::footer().children(footer))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FieldKind {
    Settings,
    Dialog,
    Message,
    Path,
    Customize,
    Multiline,
}

/// .settings-field and .fm-field (also .composer-input-shell).
pub struct Field;

impl Field {
    /// Geometry for editable controls whose own element paints the border.
    pub fn input<S: Styled + FluentBuilder>(ui: Ui, kind: FieldKind, input: S) -> S {
        let (height, radius) = match kind {
            FieldKind::Settings => (ui.metrics.settings_field(), RADIUS_CONTROL),
            FieldKind::Dialog => (ui.metrics.dialog_field(), RADIUS_CONTROL),
            FieldKind::Message => (ui.metrics.message_field(), RADIUS_MESSAGE),
            FieldKind::Customize => (CUSTOMIZE_FIELD_HEIGHT, RADIUS_CONTROL),
            FieldKind::Multiline => (
                ui.metrics.line(Text::DialogParagraph) * 3. + (SPACE_7 + BORDER) * 2.,
                RADIUS_CONTROL,
            ),
            FieldKind::Path => {
                return ui
                    .metrics
                    .text(input, Text::Heading)
                    .h(PATH_SHEET_FIELD_HEIGHT - BORDER)
                    .p_0();
            }
        };
        ui.metrics
            .text(
                input,
                if matches!(kind, FieldKind::Multiline) {
                    Text::DialogParagraph
                } else {
                    Text::Settings
                },
            )
            .w_full()
            .min_h(height)
            .when(!matches!(kind, FieldKind::Multiline), |input| {
                input.h(height)
            })
            .px(SPACE_10)
            .py(match kind {
                FieldKind::Multiline => SPACE_7,
                FieldKind::Dialog => Pixels::ZERO,
                _ => SPACE_4,
            })
            .rounded(radius)
            .bg(ui.palette.field)
            .border_color(ui.palette.field_border)
            .text_color(ui.palette.text)
    }

    pub fn focused<S: Styled>(ui: Ui, input: S) -> S {
        input
            .border_color(ui.palette.accent)
            .shadow(vec![gpui::BoxShadow {
                color: Rgba {
                    a: 0.2,
                    ..ui.palette.accent
                }
                .into(),
                offset: gpui::point(Pixels::ZERO, Pixels::ZERO),
                blur_radius: Pixels::ZERO,
                spread_radius: SPACE_3,
            }])
    }

    /// The toolbar search capsule expands around the same editable control.
    pub fn toolbar_search(
        ui: Ui,
        id: impl Into<ElementId>,
        expanded: bool,
        focus: f32,
        ring_opacity: f32,
    ) -> Stateful<Div> {
        let p = ui.palette;
        let fill = p.capsule.blend(Rgba {
            a: focus,
            ..p.field
        });
        let capsule = row()
            .id(id)
            .h(SEARCH_FIELD_HEIGHT)
            .min_w(SEARCH_TOOL_WIDTH)
            .rounded(RADIUS_CAPSULE)
            .bg(fill)
            .when(expanded, |field| field.w(SEARCH_EXPANDED_WIDTH))
            .when(!expanded, |field| {
                feedback(
                    field.w(SEARCH_TOOL_WIDTH).flex_shrink_0(),
                    ui,
                    Some(fill),
                    false,
                    None,
                )
            });
        capsule.when(focus > 0., |field| {
            field
                .inset_outline(
                    BORDER * focus,
                    Rgba {
                        a: focus,
                        ..p.accent
                    },
                )
                .shadow(vec![gpui::BoxShadow {
                    color: Rgba {
                        a: ring_opacity * focus,
                        ..p.accent
                    }
                    .into(),
                    offset: gpui::point(Pixels::ZERO, Pixels::ZERO),
                    blur_radius: Pixels::ZERO,
                    spread_radius: SPACE_3 * focus,
                }])
        })
    }

    pub fn toolbar_search_input(ui: Ui, state: &Entity<InputState>) -> Input {
        Input::new(state)
            .flex_1()
            .min_w_0()
            .min_h(SEARCH_FIELD_HEIGHT)
            .px(SPACE_9)
            .prefix(icons::glyph("search", ICON).text_color(ui.palette.muted))
            .appearance(false)
    }

    pub fn render(
        ui: Ui,
        kind: FieldKind,
        input: impl IntoElement,
        action: Option<impl IntoElement>,
    ) -> Div {
        Self::layout(ui, kind)
            .child(div().min_w_0().flex_1().child(input))
            .children(action)
    }

    pub fn layout(ui: Ui, kind: FieldKind) -> Div {
        if matches!(kind, FieldKind::Path) {
            return row()
                .h(PATH_SHEET_FIELD_HEIGHT)
                .flex_shrink_0()
                .pl(SPACE_18)
                .pr(SPACE_14)
                .gap(SPACE_8)
                .border_b(BORDER)
                .border_color(ui.palette.card_border);
        }
        let field = row()
            .w_full()
            .min_w_0()
            .border(BORDER)
            .border_color(ui.palette.field_border)
            .bg(ui.palette.field)
            .text_color(ui.palette.text);
        match kind {
            FieldKind::Settings => field
                .min_h(ui.metrics.settings_field())
                .rounded(RADIUS_CONTROL)
                .px(SPACE_10)
                .py(SPACE_4),
            FieldKind::Dialog => field
                .min_h(ui.metrics.dialog_field())
                .rounded(RADIUS_COMPACT)
                .px(SPACE_10),
            FieldKind::Message => field
                .items_end()
                .min_h(ui.metrics.message_field())
                .rounded(RADIUS_MESSAGE)
                .pl(SPACE_14)
                .pr(SPACE_4)
                .py(SPACE_4)
                .gap(SPACE_6),
            FieldKind::Path => field,
            FieldKind::Customize | FieldKind::Multiline => field
                .min_h(CUSTOMIZE_FIELD_HEIGHT)
                .rounded(RADIUS_CONTROL)
                .px(SPACE_10)
                .py(SPACE_4),
        }
    }

    /// The Info input and Chat textarea have different minimum heights and leading.
    pub fn composer_entry(ui: Ui, transcript: bool) -> (Pixels, Pixels) {
        if transcript {
            (SEND_SIZE, HEADING_ACTION)
        } else {
            (ui.metrics.message_entry(), ui.metrics.line(Text::Body))
        }
    }

    /// The width available to the message input beside Send.
    pub fn composer_text_width(panel: Pixels) -> Pixels {
        (panel - SPACE_12 * 2. - SPACE_14 - SPACE_4 - SPACE_6 - SEND_SIZE - BORDER * 3.)
            .max(SPACE_1)
    }

    pub fn composer() -> Div {
        column()
            .w_full()
            .min_w_0()
            .pt(SPACE_12)
            .px(SPACE_12)
            .pb(SPACE_6)
    }
}

/// .fm-goto, .fm-goto-list, .fm-goto-row and .fm-goto-message.
pub struct PathSheetFrame;

impl PathSheetFrame {
    pub fn layout(ui: Ui, height: Pixels) -> Div {
        column()
            .max_h((height - PATH_SHEET_SCROLL_CLEARANCE).min(PATH_SHEET_MAX_HEIGHT))
            .border(BORDER)
            .border_color(ui.palette.card_border)
            .rounded(RADIUS_SHEET)
            .bg(ui.palette.card)
            .overflow_hidden()
    }

    pub fn list(id: impl Into<ElementId>, scroll: &ScrollHandle, panel: Rgba) -> Stateful<Div> {
        ListBox::layout(id, scroll).p(SPACE_6).bg(panel)
    }

    /// .fm-goto-row .fm-ic uses a 16 px em before the text scale.
    pub fn icon_size(ui: Ui, folder: bool) -> gpui::Size<Pixels> {
        let em = ICON * ui.metrics.text_scale.factor();
        if folder {
            gpui::size(em * 1.16, em * 0.84)
        } else {
            gpui::size(em * 0.76, em * 0.98)
        }
    }

    pub fn option(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        path: impl Into<SharedString>,
        glyph: impl IntoElement,
        selected: bool,
    ) -> Stateful<Div> {
        let foreground = if selected {
            ui.palette.on_accent
        } else {
            ui.palette.text
        };
        let secondary = if selected {
            Rgba {
                a: 0.8,
                ..foreground
            }
        } else {
            ui.palette.subtle
        };
        feedback(
            row()
                .id(id)
                .w_full()
                .h(ui.metrics.completion_row())
                .flex_shrink_0()
                .gap(SPACE_8)
                .px(SPACE_10)
                .rounded(RADIUS_CONTROL)
                .text_color(foreground)
                .child(glyph)
                .child(ui.ellipsis(label, Text::Body).max_w(gpui::relative(0.45)))
                .child(ui.path_label(path).flex_1().text_color(secondary)),
            ui,
            selected.then_some(ui.palette.accent),
            false,
            None,
        )
    }

    pub fn message(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::Compact)
            .flex_shrink_0()
            .px(SPACE_10)
            .pt(SPACE_10)
            .pb(SPACE_8)
            .text_color(ui.palette.subtle)
            .child(label.into())
    }
}

/// Scrollable list with a caller-owned selection and keyboard policy.
pub struct ListBox;

impl ListBox {
    pub fn scrollable(id: impl Into<ElementId>) -> Stateful<Div> {
        column().id(id).min_h_0().overflow_y_scroll()
    }

    pub fn layout(id: impl Into<ElementId>, scroll: &ScrollHandle) -> Stateful<Div> {
        Self::scrollable(id).track_scroll(scroll)
    }
}
