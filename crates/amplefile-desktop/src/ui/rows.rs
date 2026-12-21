use super::{Ui, button::feedback, colors::interpolate_rgba, icons, row, tokens::*};
use gpui::{Div, ElementId, FontWeight, Pixels, SharedString, Stateful, div, prelude::*};

/// .fm-sidebar-heading, including a slot for the .fm-heading-add action.
pub struct SectionHeader;

impl SectionHeader {
    pub fn render(ui: Ui, label: impl Into<SharedString>, action: Option<impl IntoElement>) -> Div {
        let label = label.into();
        let title = div().flex_1().min_w_0().truncate().child(label.clone());
        #[cfg(debug_assertions)]
        let title = sidebar_column_bounds(title, "heading-title", &label.clone().into());
        let header = Self::layout(ui, SPACE_8, title, action);
        #[cfg(debug_assertions)]
        let header = sidebar_column_bounds(header, "heading", &label.into());
        header
    }

    pub fn disclosure(ui: Ui, label: impl IntoElement, action: Option<impl IntoElement>) -> Div {
        Self::disclosure_named(ui, "Chats", label, action)
    }

    pub fn disclosure_named(
        ui: Ui,
        name: impl Into<SharedString>,
        label: impl IntoElement,
        action: Option<impl IntoElement>,
    ) -> Div {
        let header = Self::layout(ui, SPACE_4, label, action);
        #[cfg(debug_assertions)]
        let header = sidebar_column_bounds(header, "heading", &name.into().into());
        #[cfg(not(debug_assertions))]
        let _ = name;
        header
    }

    fn layout(
        ui: Ui,
        inset: gpui::Pixels,
        label: impl IntoElement,
        action: Option<impl IntoElement>,
    ) -> Div {
        ui.metrics
            .text(row(), Text::Caption)
            .w_full()
            .min_w_0()
            .min_h(ui.metrics.heading())
            .flex_shrink_0()
            .pt(SPACE_6)
            .pl(inset)
            .pr(SPACE_2)
            .gap(SPACE_4)
            .text_color(ui.palette.subtle)
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
            .children(action)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum NavRowKind {
    Place { depth: usize },
    Chat { reserve_action: bool },
    ChildChat { depth: usize },
    Footer,
}

/// .fm-sidebar-item, .fm-chat-row and .fm-update-button share a reserved
/// leading gutter, a centered icon column and a flexible label column.
pub struct NavRow;

impl NavRow {
    pub fn render(
        ui: Ui,
        id: impl Into<ElementId>,
        kind: NavRowKind,
        selected: bool,
        icon: impl IntoElement,
        label: Div,
    ) -> Stateful<Div> {
        let (height, gutter, icon_width, gap, end) = match kind {
            NavRowKind::Place { depth } => (
                ui.metrics.nav_row(),
                ui.metrics.nav_gutter(depth),
                ICON_GUTTER,
                NAV_LABEL_GAP,
                NAV_END,
            ),
            NavRowKind::Chat { reserve_action } => (
                ui.metrics.chat_row(),
                NAV_GUTTER,
                ICON_GUTTER,
                NAV_LABEL_GAP,
                if reserve_action {
                    NAV_ACTION_INSET + CHAT_HEADING_ACTION + SPACE_4
                } else {
                    NAV_END
                },
            ),
            NavRowKind::ChildChat { depth } => (
                ui.metrics.chat_row(),
                Self::child_chat_gutter(depth),
                SMALL_ICON,
                SPACE_5,
                SPACE_4,
            ),
            NavRowKind::Footer => (
                ui.metrics.nav_row(),
                NAV_FOOT_GUTTER,
                ICON_GUTTER,
                NAV_LABEL_GAP,
                NAV_END,
            ),
        };
        let id = id.into();
        #[cfg(debug_assertions)]
        let icon = if sidebar_probe_enabled() {
            sidebar_column_bounds(row().flex_shrink_0().child(icon), "glyph", &id)
                .into_any_element()
        } else {
            icon.into_any_element()
        };
        let icon = row()
            .w(icon_width)
            .flex_shrink_0()
            .justify_center()
            .child(icon);
        let label = label.flex_1().min_w_0();
        #[cfg(debug_assertions)]
        let (icon, label) = (
            sidebar_column_bounds(icon, "icon", &id),
            sidebar_column_bounds(label, "title", &id),
        );
        let base = ui
            .metrics
            .text(row(), Text::Body)
            .id(id)
            .h(height)
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .pl(gutter)
            .pr(end)
            .gap(gap)
            .rounded(RADIUS_CONTROL)
            .text_color(ui.palette.text)
            .child(icon)
            .child(label);
        feedback(
            base,
            ui,
            selected.then_some(ui.palette.selected),
            false,
            None,
        )
    }

    /// The caret overlays the leading gutter in the row’s own hit box.
    pub fn caret(child: impl IntoElement, depth: usize) -> Div {
        Self::leading_action(child, NAV_CARET_INSET + NAV_INDENT * depth as f32)
    }

    pub fn branch_caret(child: impl IntoElement, depth: usize) -> Div {
        let inset = if depth == 0 {
            gpui::Pixels::ZERO
        } else {
            Self::child_chat_gutter(depth) - NAV_GUTTER
        };
        Self::leading_action(child, inset)
    }

    fn child_chat_gutter(depth: usize) -> gpui::Pixels {
        NAV_CHILD_CHAT_GUTTER + NAV_CHILD_CHAT_INDENT * depth.saturating_sub(1).min(2) as f32
    }

    fn leading_action(child: impl IntoElement, inset: gpui::Pixels) -> Div {
        row().absolute().top_0().bottom_0().left(inset).child(child)
    }

    /// Row actions align at the trailing edge without claiming label width.
    pub fn action(child: impl IntoElement, inset: gpui::Pixels) -> Div {
        row()
            .absolute()
            .top_0()
            .bottom_0()
            .right(inset)
            .child(child)
    }
}

// The visual harness checks the actual column bounds, including the unused
// label space that is invisible in screenshots and omitted by AT-SPI.
#[cfg(debug_assertions)]
fn sidebar_column_bounds(column: Div, part: &'static str, id: &ElementId) -> Div {
    if !sidebar_probe_enabled() {
        return column;
    }
    let id = format!("{id:?}");
    column.relative().child(
        gpui::canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                eprintln!(
                    "sidebar-layout\t{part}\t{id}\t{}\t{}\t{}\t{}",
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                );
                if part == "heading-title" || part == "heading" {
                    let style = window.text_style();
                    let rgb: gpui::Rgba = style.color.into();
                    eprintln!(
                        "sidebar-style\t{id}\t{}\t{}\t{}\t{}",
                        style.font_weight.0,
                        (rgb.r * 255.).round(),
                        (rgb.g * 255.).round(),
                        (rgb.b * 255.).round(),
                    );
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

#[cfg(debug_assertions)]
fn sidebar_probe_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("AMPLEFILE_VISUAL_SIDEBAR").is_some())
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
        Self::layout(ui, id, enabled)
            .when(enabled, |row| {
                Self::keyboard_focus(ui, Self::pointer_focus(ui, row))
            })
            .child(label.into())
    }

    pub fn layout(ui: Ui, id: impl Into<ElementId>, enabled: bool) -> Stateful<Div> {
        let palette = ui.palette;
        ui.metrics
            .text(row(), Text::Body)
            .id(id)
            .min_h(ui.metrics.menu_row())
            .px(SPACE_10)
            .gap(SPACE_5)
            .rounded(RADIUS_SMALL)
            .text_color(if enabled {
                palette.text
            } else {
                palette.subtle
            })
    }

    pub fn pointer_focus(ui: Ui, row: Stateful<Div>) -> Stateful<Div> {
        row.hover(move |style| style.bg(ui.palette.accent).text_color(ui.palette.on_accent))
    }

    pub fn keyboard_focus(ui: Ui, row: Stateful<Div>) -> Stateful<Div> {
        row.focus(move |style| style.bg(ui.palette.accent).text_color(ui.palette.on_accent))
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

    pub fn track(ui: Ui, progress: f32) -> Div {
        let p = ui.palette;
        Self::track_with_colors(p.selected, p.switch_on, p.switch_thumb, progress)
    }

    pub fn track_with_colors(
        off: gpui::Rgba,
        on: gpui::Rgba,
        thumb: gpui::Rgba,
        progress: f32,
    ) -> Div {
        row()
            .w(SWITCH_WIDTH)
            .h(SWITCH_HEIGHT)
            .flex_shrink_0()
            .px(SWITCH_KNOB_INSET)
            .rounded(RADIUS_CAPSULE)
            .bg(interpolate_rgba(off, on, progress))
            .child(
                div()
                    .size(SWITCH_KNOB)
                    .rounded_full()
                    .shadow_sm()
                    .bg(thumb)
                    .paint_transform(gpui::PaintTransform::new(
                        1.,
                        gpui::point(
                            (SWITCH_WIDTH - SWITCH_KNOB - SWITCH_KNOB_INSET * 2.) * progress,
                            Pixels::ZERO,
                        ),
                        gpui::point(0., 0.),
                    )),
            )
    }
}

/// .fm-update, .fm-update-button and .fm-update-hide, sharing the sidebar row geometry.
pub struct UpdateRow;

impl UpdateRow {
    /// The dismiss button floats above the row on hover or keyboard focus.
    /// Reserve its hit box in both states so the label never jumps under it.
    pub fn with_dismiss_space(row: Stateful<Div>) -> Stateful<Div> {
        row.pr(UPDATE_HIDE_INSET + HEADING_ACTION + SPACE_4)
    }

    pub fn command(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        color: gpui::Rgba,
        disabled: bool,
    ) -> Stateful<Div> {
        NavRow::render(
            ui,
            id,
            NavRowKind::Footer,
            false,
            div().size(UPDATE_DOT).rounded_full().bg(color),
            ui.ellipsis(label, Text::Body),
        )
        .when(disabled, |button| button.text_color(ui.palette.muted))
    }

    pub fn layout(main: impl IntoElement, action: Option<impl IntoElement>) -> Stateful<Div> {
        row()
            .id("app-update-row")
            .group("app-update")
            .relative()
            .w_full()
            .child(main)
            .children(action.map(|action| NavRow::action(action, UPDATE_HIDE_INSET)))
    }

    pub fn hide(ui: Ui, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
        super::IconButton::new(ui, id, label, "update-hide")
            .size(super::IconButtonSize::UpdateHide)
            .build()
            .opacity(0.)
            .group_hover("app-update", |style| style.opacity(1.))
            .in_focus(|style| style.opacity(1.))
    }
}

/// The collapsible disclosure glyph and label within a sidebar SectionHeader.
pub fn section_heading_label(
    ui: Ui,
    title: impl Into<SharedString>,
    caret: impl IntoElement,
    count: Option<impl IntoElement>,
) -> Div {
    let title = title.into();
    let caret = row().flex_shrink_0().child(caret);
    #[cfg(debug_assertions)]
    let caret = sidebar_column_bounds(caret, "heading-chevron", &title.clone().into());
    row()
        .flex_1()
        .min_w_0()
        .min_h(CHAT_HEADING_ACTION)
        .px(SPACE_4)
        .gap(SPACE_4)
        .rounded(RADIUS_CONTROL)
        .text_color(ui.palette.subtle)
        .child(div().min_w_0().whitespace_normal().child(title))
        .child(caret)
        .children(count.map(|count| row().ml_auto().child(count)))
}

/// The .fm-chats-disclosure glyph and label within a SectionHeader.
pub fn chat_heading_label(ui: Ui, caret: impl IntoElement, count: Option<impl IntoElement>) -> Div {
    section_heading_label(ui, "Chats", caret, count)
}
