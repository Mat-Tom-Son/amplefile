use super::{
    Ui, column, icons,
    motion::{CONTROL_PRESS_SCALE, control_transition},
    row,
    tokens::*,
};
use gpui::{
    AnyView, App, AppContext, Bounds, BoxShadow, Corner, Div, ElementId, FontWeight, IntoElement,
    Pixels, Render, Rgba, SharedString, Stateful, Styled, canvas, div, point, prelude::*, px,
    relative,
};

fn shadow(y: Pixels, blur: Pixels, color: Rgba) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: color.into(),
        offset: point(Pixels::ZERO, y),
        blur_radius: blur,
        spread_radius: Pixels::ZERO,
    }]
}

/// .composer-command-menu, shared by the model and Context controls.
pub struct PopoverSurface;

impl PopoverSurface {
    /// Both Settings and the composer use the larger side of the trigger.
    /// Settings measures against the window, the composer against its own pane.
    pub fn placement(
        limits: Bounds<Pixels>,
        trigger: Bounds<Pixels>,
        right: bool,
    ) -> (Corner, Pixels) {
        let top = trigger.top() - limits.top();
        let bottom = limits.bottom() - trigger.bottom();
        let anchor = match (right, top >= bottom) {
            (false, false) => Corner::TopLeft,
            (true, false) => Corner::TopRight,
            (false, true) => Corner::BottomLeft,
            (true, true) => Corner::BottomRight,
        };
        (anchor, top.max(bottom))
    }

    pub const MODEL_WIDTH: Pixels = px(280.);
    pub const CONTEXT_WIDTH: Pixels = px(248.);
    pub const TRIGGER_GAP: Pixels = SPACE_9;
    pub const CONTEXT_ACTION_HEIGHT: Pixels = px(30.);

    pub fn frame<S: Styled>(surface: S, ui: Ui, available: Pixels) -> S {
        surface
            .p(SPACE_6)
            .bg(ui.palette.card)
            .text_color(ui.palette.text)
            .rounded(SPACE_8)
            .shadow(shadow(SPACE_10, px(35.), ui.palette.popover_shadow))
            .max_h((available - SPACE_8).clamp(px(36.), px(460.)))
    }

    /// .composer-context-body and .composer-context-bar.
    pub fn context_body() -> Div {
        column().gap(SPACE_8).px(SPACE_8).pb(SPACE_10)
    }

    pub fn context_line(ui: Ui, text: impl Into<SharedString>, pending: bool) -> Div {
        ui.metrics
            .text(div(), if pending { Text::Body } else { Text::Compact })
            .text_color(ui.palette.muted)
            .child(text.into())
    }

    pub fn context_summary(ui: Ui, percent: f32, text: impl Into<SharedString>) -> Div {
        row()
            .gap(SPACE_8)
            .items_baseline()
            .child(
                div()
                    .text_size(ui.metrics.font(Text::Body) * (21.2 / 13.))
                    .line_height(relative(1.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{percent:.0}%")),
            )
            .child(Self::context_line(ui, text, false))
    }

    pub fn context_bar(ui: Ui, percent: f32, color: Rgba) -> Div {
        div()
            .h(SPACE_6)
            .overflow_hidden()
            .rounded_full()
            .bg(Rgba {
                a: 0.2,
                ..ui.palette.muted
            })
            .child(
                div()
                    .size_full()
                    .w(relative(percent / 100.))
                    .rounded_full()
                    .bg(color),
            )
    }

    /// .conversation-context-meter shows the used fraction as an arc.
    pub fn context_meter(color: Rgba, percent: Option<f32>) -> Div {
        div()
            .size(ICON)
            .rounded_full()
            .border(BORDER)
            .border_color(color)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let Some(percent) = percent.filter(|percent| *percent > 0.) else {
                            return;
                        };
                        let center = bounds.center();
                        let radius = bounds.size.width / 2.;
                        let sweep = std::f32::consts::TAU * percent / 100.;
                        let segments = (percent * 0.24).ceil() as usize;
                        let mut path = gpui::PathBuilder::fill();
                        path.move_to(center);
                        for index in 0..=segments {
                            let angle = sweep * index as f32 / segments as f32
                                - std::f32::consts::FRAC_PI_2;
                            path.line_to(
                                center + point(radius * angle.cos(), radius * angle.sin()),
                            );
                        }
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }

    pub fn heading(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::Compact)
            .pt(SPACE_8)
            .pb(SPACE_3)
            .px(SPACE_10)
            .font_weight(FontWeight::BOLD)
            .text_color(ui.palette.muted)
            .child(label.into())
    }

    pub fn model_list(id: impl Into<ElementId>) -> Stateful<Div> {
        column()
            .id(id)
            .min_h_0()
            .max_h(px(320.))
            .overflow_y_scroll()
    }

    pub fn option(
        ui: Ui,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        status: Option<&'static str>,
        selected: bool,
        active: bool,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .w_full()
            .min_w_0()
            .gap(SPACE_8)
            .px(SPACE_10)
            .py(SPACE_8)
            .rounded(RADIUS_CONTROL)
            .when(selected, |option| option.bg(ui.palette.selected))
            .when(active, |option| option.bg(ui.palette.hover))
            .hover(|style| style.bg(ui.palette.hover))
            .child(ui.ellipsis(title, Text::Body).flex_1())
            .when_some(status, |option, status| {
                option.child(
                    ui.ellipsis(status, Text::Caption)
                        .text_color(ui.palette.muted),
                )
            })
    }
}

/// .model-catalog-trigger, .model-catalog-popover and their shared list.
pub struct ModelCatalog;

impl ModelCatalog {
    pub fn field(ui: Ui, label: impl Into<SharedString>, trigger: impl IntoElement) -> Div {
        ui.metrics
            .text(row(), Text::Body)
            .font_weight(FontWeight::MEDIUM)
            .gap(SPACE_10)
            .mt(SPACE_10)
            .mb(SPACE_8)
            .child(label.into())
            .child(trigger)
    }

    pub fn trigger(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        chevron: impl IntoElement,
    ) -> Stateful<Div> {
        let mut trigger = row()
            .id(id)
            .flex_1()
            .min_w_0()
            .gap(SPACE_10)
            .h(ui.metrics.standard_button())
            .pl(SPACE_12)
            .pr(SPACE_10)
            .rounded(RADIUS_COMPACT)
            .border(BORDER)
            .border_color(ui.palette.field_border)
            .bg(ui.palette.field)
            .hover(|style| style.bg(ui.palette.hover))
            .child(ui.ellipsis(label, Text::Body).flex_1())
            .child(chevron);
        trigger
            .interactivity()
            .set_style_transition(control_transition(
                ui.reduce_motion,
                110,
                Some(CONTROL_PRESS_SCALE),
            ));
        trigger
    }

    pub fn popup(ui: Ui) -> Div {
        column()
            .p(SPACE_6)
            .gap(SPACE_6)
            .rounded(RADIUS_CONTROL)
            .border(BORDER)
            .border_color(ui.palette.field_border)
            .bg(ui.palette.card)
            .shadow(shadow(SPACE_14, px(34.), ui.palette.catalog_shadow))
    }

    pub fn list(id: impl Into<ElementId>) -> Stateful<Div> {
        column()
            .id(id)
            .min_h_0()
            .max_h(px(230.))
            .p(SPACE_2)
            .overflow_y_scroll()
    }

    pub fn heading(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::Compact)
            .pt(SPACE_8)
            .pb(SPACE_4)
            .px(SPACE_10)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ui.palette.muted)
            .child(label.into())
    }

    pub fn option(
        ui: Ui,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        selected: bool,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .w_full()
            .min_w_0()
            .gap(SPACE_12)
            .px(SPACE_10)
            .py(SPACE_8)
            .rounded(RADIUS_COMPACT)
            .hover(|style| style.bg(ui.palette.hover))
            .when(selected, |option| {
                option
                    .bg(ui.palette.selected)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .child(ui.ellipsis(name, Text::Body).flex_1())
            .children(selected.then(|| icons::glyph("check", SPACE_12)))
    }
}

/// .fm-goto-list, .fm-goto-row, .fm-goto-name and .fm-goto-path.
pub struct CompletionList;

impl CompletionList {
    pub const SHEET_WIDTH: Pixels = px(560.);
    pub const SHEET_TOP: Pixels = px(72.);

    pub fn frame(ui: Ui) -> Div {
        column()
            .bg(ui.palette.card)
            .text_color(ui.palette.text)
            .border(HAIRLINE)
            .border_color(ui.palette.line)
            .rounded(RADIUS_SHEET)
            .overflow_hidden()
    }

    pub fn field(ui: Ui) -> Div {
        ui.metrics
            .text(row(), Text::Heading)
            .h(px(52.))
            .flex_shrink_0()
            .gap(SPACE_8)
            .pl(SPACE_18)
            .pr(SPACE_14)
            .border_b(HAIRLINE)
            .border_color(ui.palette.line)
    }

    pub fn clear(ui: Ui, id: impl Into<ElementId>) -> Stateful<Div> {
        row()
            .id(id)
            .size(SPACE_20)
            .flex_shrink_0()
            .justify_center()
            .rounded_full()
            .bg(ui.palette.subtle)
            .text_color(ui.palette.card)
            .child(icons::glyph("close-12", SPACE_10))
    }

    pub fn layout(ui: Ui, id: impl Into<ElementId>) -> Stateful<Div> {
        column()
            .id(id)
            .min_h_0()
            .max_h(px(306.))
            .p(SPACE_6)
            .bg(ui.palette.panel)
            .overflow_y_scroll()
    }

    pub fn option(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        path: impl Into<SharedString>,
        folder: bool,
        selected: bool,
    ) -> Stateful<Div> {
        let scale = ui.metrics.text_scale.factor();
        row()
            .id(id)
            .w_full()
            .h(px(28.) * scale)
            .flex_shrink_0()
            .gap(SPACE_8)
            .px(SPACE_10)
            .rounded(RADIUS_CONTROL)
            .text_color(ui.palette.text)
            .when(selected, |row| {
                row.bg(ui.palette.accent).text_color(ui.palette.on_accent)
            })
            .child(
                icons::glyph(if folder { "folder" } else { "documents" }, ICON * scale).text_color(
                    if selected {
                        ui.palette.on_accent
                    } else {
                        ui.palette.link
                    },
                ),
            )
            .child(
                ui.ellipsis(label, Text::Body)
                    .flex_shrink_0()
                    .max_w(relative(0.45)),
            )
            .child(
                ui.ellipsized(
                    path.into(),
                    Text::Compact,
                    super::ellipsis::Trim::Start,
                    None,
                )
                .flex_1()
                .text_right()
                .text_color(if selected {
                    Rgba {
                        a: 0.8,
                        ..ui.palette.on_accent
                    }
                } else {
                    ui.palette.subtle
                }),
            )
    }

    pub fn message(ui: Ui, text: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::Compact)
            .px(SPACE_10)
            .pt(SPACE_10)
            .pb(SPACE_8)
            .text_color(ui.palette.subtle)
            .child(text.into())
    }
}

/// .toast-stack and .toast, including the leading error edge.
pub struct NoticeCard;

impl NoticeCard {
    pub fn stack(
        left: Pixels,
        right: Pixels,
        cards: impl IntoIterator<Item = impl IntoElement>,
    ) -> Div {
        column()
            .absolute()
            .left(left)
            .right(right)
            .bottom(px(40.))
            .px(SPACE_16)
            .items_center()
            .child(
                column()
                    .w_full()
                    .max_w(px(560.))
                    .items_center()
                    .gap(SPACE_8)
                    .children(cards),
            )
    }

    pub fn layout(
        ui: Ui,
        id: impl Into<ElementId>,
        glyph: &'static str,
        color: Rgba,
        error: bool,
        text: impl Into<SharedString>,
    ) -> Stateful<Div> {
        ui.metrics
            .text(row(), Text::Body)
            .id(id)
            .relative()
            .min_h(px(44.))
            .min_w_0()
            .max_w_full()
            .gap(SPACE_10)
            .pl(SPACE_12)
            .pr(SPACE_8)
            .py(SPACE_8)
            .border(HAIRLINE)
            .border_color(if error {
                Rgba { a: 0.45, ..color }
            } else {
                ui.palette.line
            })
            .bg(ui.palette.card)
            .rounded(RADIUS_DIALOG)
            .shadow(shadow(SPACE_12, px(32.), ui.palette.notice_shadow))
            .overflow_hidden()
            .text_color(ui.palette.text)
            .when(error, |card| {
                card.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(SPACE_3)
                        .bg(color),
                )
            })
            .child(
                row()
                    .size(SPACE_20)
                    .flex_shrink_0()
                    .justify_center()
                    .child(icons::glyph(glyph, SPACE_18).text_color(color)),
            )
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .child(text.into()),
            )
    }
}

/// Pointer tooltips use the geometry of Chromium's native title tooltip.
pub struct Tooltip {
    ui: Ui,
    label: SharedString,
}

impl Tooltip {
    pub fn view(ui: Ui, label: impl Into<SharedString>, cx: &mut App) -> AnyView {
        cx.new(|_| Self {
            ui,
            label: label.into(),
        })
        .into()
    }

    pub fn surface(ui: Ui, label: impl Into<SharedString>) -> Div {
        div()
            .max_w(px(280.))
            .px(SPACE_8)
            .py(SPACE_4)
            .rounded(RADIUS_COMPACT)
            .border(BORDER)
            .border_color(ui.palette.card_border)
            .bg(ui.palette.card)
            .text_color(ui.palette.text)
            .text_size(ui.metrics.font(Text::Caption))
            .line_height(SPACE_16)
            .shadow(shadow(SPACE_4, px(12.), ui.palette.menu_shadow))
            .child(label.into())
    }
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        // Offset cleanly below and right of the pointer so tooltips never sit
        // under the cursor or obstruct nearby click targets.
        div()
            .pl(SPACE_14)
            .pt(SPACE_20)
            .child(Self::surface(self.ui, self.label.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    #[test]
    fn model_popovers_fit_the_larger_side_in_settings_and_an_offset_panel() {
        let rect = |top, height| Bounds {
            origin: point(px(20.), px(top)),
            size: size(px(280.), px(height)),
        };
        let window = rect(0., 632.);
        let panel = rect(340., 292.);
        assert_eq!(
            PopoverSurface::placement(window, rect(500., 28.), true),
            (Corner::BottomRight, px(500.))
        );
        assert_eq!(
            PopoverSurface::placement(window, rect(70., 28.), false),
            (Corner::TopLeft, px(534.))
        );
        assert_eq!(
            PopoverSurface::placement(panel, rect(380., 28.), true),
            (Corner::TopRight, px(224.))
        );
        assert_eq!(
            PopoverSurface::placement(panel, rect(580., 28.), false),
            (Corner::BottomLeft, px(240.))
        );
    }
}
