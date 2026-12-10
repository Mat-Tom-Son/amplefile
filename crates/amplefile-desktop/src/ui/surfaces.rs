use super::{Ui, button::feedback, column, icons, row, tokens::*};
use gpui::{
    Div, ElementId, Entity, FontWeight, Pixels, Rgba, SharedString, Stateful, div, prelude::*,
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
    pub fn render(
        ui: Ui,
        title: impl Into<SharedString>,
        close: impl IntoElement,
        body: impl IntoElement,
        footer: impl IntoIterator<Item = impl IntoElement>,
    ) -> Div {
        column()
            .w(DIALOG_WIDTH)
            .max_w_full()
            .rounded(RADIUS_DIALOG)
            .border(BORDER)
            .border_color(ui.palette.card_border)
            .bg(ui.palette.card)
            .text_color(ui.palette.text)
            .overflow_hidden()
            .px(SPACE_20)
            .pt(SPACE_18)
            .pb(SPACE_20)
            .child(
                row()
                    .justify_between()
                    .gap(SPACE_12)
                    .mb(SPACE_14)
                    .child(
                        ui.ellipsis(title, Text::Emphasis)
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1(),
                    )
                    .child(close),
            )
            .child(body)
            .child(
                row()
                    .justify_end()
                    .mt(SPACE_18)
                    .gap(SPACE_8)
                    .children(footer),
            )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FieldKind {
    Settings,
    Dialog,
    Message,
}

/// .settings-field and .fm-field (also .composer-input-shell).
pub struct Field;

impl Field {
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
