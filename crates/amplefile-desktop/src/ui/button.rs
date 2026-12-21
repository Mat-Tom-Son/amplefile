use super::{
    Tooltip,
    motion::{CONTROL_PRESS_SCALE, FILE_MANAGER_PRESS_SCALE, control_transition},
};
use super::{Ui, icons, row, tokens::*};
use gpui::{
    Div, ElementId, FontWeight, IntoElement, Pixels, Rgba, SharedString, Stateful, Styled,
    prelude::*,
};

pub fn secondary_outline<S: Styled + FluentBuilder>(ui: Ui, control: S) -> S {
    control.when(ui.palette.secondary_outline.a > 0., |control| {
        let ink = ui.palette.secondary_outline.into();
        control.shadow(vec![
            gpui::BoxShadow {
                color: ink,
                offset: gpui::point(Pixels::ZERO, Pixels::ZERO),
                blur_radius: Pixels::ZERO,
                spread_radius: HAIRLINE,
            },
            gpui::BoxShadow {
                color: ink,
                offset: gpui::point(Pixels::ZERO, SPACE_1),
                blur_radius: SPACE_2,
                spread_radius: Pixels::ZERO,
            },
        ])
    })
}

#[derive(Clone, Copy, Debug)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Plain,
    Link,
    Danger,
    Tool,
}

#[derive(Clone, Copy, Debug)]
pub enum ButtonSize {
    Compact,
    Standard,
    Dialog,
    Settings,
    Tile,
    Link,
    CompactLink,
    Notice,
    WorkAnswer,
}

impl ButtonSize {
    /// Typography and sizing shared with toolkit-backed commands.
    pub fn style<S: Styled + FluentBuilder>(self, ui: Ui, control: S) -> S {
        let (height, padding, gap, radius, text) = self.geometry(ui.metrics);
        ui.metrics
            .text(control, text)
            .min_w_0()
            .h(height)
            .when(matches!(self, Self::Dialog), |button| {
                button.min_w(DIALOG_BUTTON_WIDTH)
            })
            .flex_shrink_0()
            .px(padding)
            .gap(gap)
            .rounded(radius)
            .font_weight(FontWeight::MEDIUM)
    }

    fn geometry(self, m: Metrics) -> (Pixels, Pixels, Pixels, Pixels, Text) {
        match self {
            Self::Compact => (
                m.compact_button(),
                SPACE_10,
                SPACE_7,
                RADIUS_COMPACT,
                Text::Compact,
            ),
            Self::Dialog => (
                m.standard_button(),
                SPACE_12,
                SPACE_6,
                RADIUS_CONTROL,
                Text::Settings,
            ),
            Self::Standard => (
                m.standard_button(),
                SPACE_12,
                SPACE_7,
                RADIUS_CONTROL,
                Text::Emphasis,
            ),
            Self::Settings => (
                m.settings_button(),
                SPACE_12,
                SPACE_6,
                RADIUS_CONTROL,
                Text::Settings,
            ),
            Self::Tile => (m.tile(), SPACE_7, SPACE_4, RADIUS_CARD, Text::Emphasis),
            Self::Link => (
                m.line(Text::Body) + SPACE_6,
                SPACE_6,
                SPACE_4,
                RADIUS_SMALL,
                Text::Body,
            ),
            Self::CompactLink => (
                m.line(Text::Caption) + SPACE_6,
                SPACE_6,
                SPACE_4,
                RADIUS_SMALL,
                Text::Caption,
            ),
            Self::Notice => (
                m.control(26., Text::Emphasis),
                SPACE_12,
                SPACE_6,
                RADIUS_CONTROL,
                Text::Emphasis,
            ),
            Self::WorkAnswer => (
                SEARCH_TOOL_WIDTH.max(m.line(Text::Body) + SPACE_8 * 2.),
                SPACE_12,
                SPACE_6,
                RADIUS_CONTROL,
                Text::Body,
            ),
        }
    }
}

/// The text command used by .fm-btn, .fm-btn.is-small, .ui-control and .fm-info-tile.
pub struct Button {
    ui: Ui,
    id: ElementId,
    label: SharedString,
    leading: Option<gpui::AnyElement>,
    size: ButtonSize,
    variant: ButtonVariant,
    disabled: bool,
    fill_row: bool,
    tooltip: Option<SharedString>,
}

impl Button {
    pub fn new(ui: Ui, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            ui,
            id: id.into(),
            label: label.into(),
            leading: None,
            size: ButtonSize::Standard,
            variant: ButtonVariant::Secondary,
            disabled: false,
            fill_row: false,
            tooltip: None,
        }
    }

    pub fn icon(self, icon: &'static str) -> Self {
        let glyph = icons::glyph(icon, ICON).when(matches!(self.size, ButtonSize::Tile), |glyph| {
            glyph.text_color(self.ui.palette.muted)
        });
        self.leading(glyph)
    }

    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn fill_row(mut self) -> Self {
        self.fill_row = true;
        self
    }

    pub fn tooltip(mut self, label: impl Into<SharedString>) -> Self {
        self.tooltip = Some(label.into());
        self
    }

    /// Build the command with the selected size and the UI's text metrics.
    pub fn build(self) -> impl IntoElement<Element = Stateful<Div>> {
        let ui = self.ui;
        let p = self.ui.palette;
        let (height, _, _, _, text) = self.size.geometry(self.ui.metrics);
        let tile = matches!(self.size, ButtonSize::Tile);
        // Info tiles wrap as a group. Use each full label as its flex basis
        // so the pair only shares a row when both controls actually fit.
        let label = if tile {
            gpui::div().whitespace_nowrap().child(self.label)
        } else {
            self.ui.ellipsis(self.label, text)
        };
        let (foreground, fill) = match self.variant {
            ButtonVariant::Primary => (p.on_accent, Some(p.accent)),
            ButtonVariant::Danger => (p.danger, Some(p.control)),
            ButtonVariant::Plain => (p.text, None),
            ButtonVariant::Link => (p.link, None),
            ButtonVariant::Tool => (p.muted, None),
            ButtonVariant::Secondary if tile => (p.text, Some(p.card)),
            ButtonVariant::Secondary => (p.text, Some(p.control)),
        };
        let button = self
            .size
            .style(self.ui, row().id(self.id))
            .h_auto()
            .min_h(height)
            .when(self.fill_row, |button| {
                if tile {
                    button.flex_grow()
                } else {
                    button.flex_1()
                }
            })
            .justify_center()
            .text_color(foreground)
            .font_weight(if matches!(self.variant, ButtonVariant::Link) {
                FontWeight::SEMIBOLD
            } else if tile || matches!(self.size, ButtonSize::WorkAnswer) {
                FontWeight::NORMAL
            } else {
                FontWeight::MEDIUM
            })
            .when(tile, |button| {
                button.border(BORDER).border_color(p.card_border)
            })
            .when(
                !tile
                    && matches!(
                        self.variant,
                        ButtonVariant::Secondary | ButtonVariant::Danger
                    ),
                |button| secondary_outline(ui, button),
            )
            .children(self.leading)
            .child(label)
            .when_some(self.tooltip, |button, label| {
                button.tooltip(move |_, cx| Tooltip::view(ui, label.clone(), cx))
            });
        if tile {
            return tile_feedback(button, ui, fill, self.disabled);
        }
        let scale = match self.size {
            ButtonSize::Compact | ButtonSize::Standard => FILE_MANAGER_PRESS_SCALE,
            _ => CONTROL_PRESS_SCALE,
        };
        feedback(button, ui, fill, self.disabled, Some(scale)).when(
            self.disabled && matches!(self.size, ButtonSize::WorkAnswer),
            |button| button.opacity(WORK_ANSWER_DISABLED_OPACITY),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum IconButtonSize {
    Tool,
    SearchClear,
    Heading,
    UpdateHide,
    ChatHeading,
    DialogClose,
    SettingsClose,
    PathClear,
    NoticeClose,
    Send,
}

impl IconButtonSize {
    fn geometry(self) -> (Pixels, Pixels, Pixels, Pixels) {
        match self {
            Self::Tool => (TOOL_WIDTH, TOOL_HEIGHT, ICON, RADIUS_CAPSULE),
            Self::SearchClear => (
                SEARCH_CLEAR_SIZE,
                SEARCH_CLEAR_SIZE,
                SPACE_10,
                RADIUS_CAPSULE,
            ),
            Self::Heading => (HEADING_ACTION, HEADING_ACTION, SMALL_ICON, RADIUS_SMALL),
            Self::UpdateHide => (HEADING_ACTION, HEADING_ACTION, SPACE_10, RADIUS_SMALL),
            Self::ChatHeading => (
                CHAT_HEADING_ACTION,
                CHAT_HEADING_ACTION,
                SMALL_ICON,
                RADIUS_SMALL,
            ),
            Self::Send => (SEND_SIZE, SEND_SIZE, SMALL_ICON, RADIUS_CAPSULE),
            Self::DialogClose => (
                CHAT_HEADING_ACTION,
                CHAT_HEADING_ACTION,
                SPACE_12,
                RADIUS_CAPSULE,
            ),
            Self::SettingsClose => (TOOL_WIDTH, TOOL_HEIGHT, SMALL_ICON, RADIUS_CONTROL),
            Self::PathClear => (HEADING_ACTION, HEADING_ACTION, SPACE_10, RADIUS_CAPSULE),
            Self::NoticeClose => (NOTICE_CLOSE, NOTICE_CLOSE, SMALL_ICON, RADIUS_CAPSULE),
        }
    }
}

/// Icon-only commands from .fm-tool, .fm-capbtn, .fm-search and .fm-heading-add.
pub struct IconButton {
    ui: Ui,
    id: ElementId,
    label: SharedString,
    glyph: &'static str,
    size: IconButtonSize,
    selected: bool,
    disabled: bool,
}

impl IconButton {
    pub fn new(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        glyph: &'static str,
    ) -> Self {
        Self {
            ui,
            id: id.into(),
            label: label.into(),
            glyph,
            size: IconButtonSize::Tool,
            selected: false,
            disabled: false,
        }
    }

    pub fn size(mut self, size: IconButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn build(self) -> Stateful<Div> {
        self.build_with_tooltip(true)
    }

    pub fn build_with_tooltip(self, show_tooltip: bool) -> Stateful<Div> {
        let ui = self.ui;
        let p = ui.palette;
        let (width, height, icon, radius) = self.size.geometry();
        let foreground = match self.size {
            IconButtonSize::Send if self.selected => p.on_accent,
            _ if self.selected => p.text,
            IconButtonSize::Heading | IconButtonSize::ChatHeading => p.subtle,
            IconButtonSize::PathClear => p.card,
            IconButtonSize::NoticeClose => p.subtle,
            _ => p.muted,
        };
        let fill = if matches!(self.size, IconButtonSize::Send) {
            Some(if self.selected { p.accent } else { p.selected })
        } else if matches!(self.size, IconButtonSize::PathClear) {
            Some(p.subtle)
        } else if self.selected || matches!(self.size, IconButtonSize::SearchClear) {
            Some(p.selected)
        } else if matches!(self.size, IconButtonSize::DialogClose) {
            Some(p.capsule)
        } else {
            None
        };
        let label = self.label;
        let button = row()
            .id(self.id)
            .w(width)
            .h(height)
            .flex_shrink_0()
            .justify_center()
            .rounded(radius)
            .text_color(foreground)
            .child(icons::glyph(self.glyph, icon))
            .when(show_tooltip, |button| {
                button.tooltip(move |_, cx| Tooltip::view(ui, label.clone(), cx))
            });
        let scale = match self.size {
            IconButtonSize::Send | IconButtonSize::NoticeClose | IconButtonSize::SettingsClose => {
                CONTROL_PRESS_SCALE
            }
            _ => FILE_MANAGER_PRESS_SCALE,
        };
        feedback(button, ui, fill, self.disabled, Some(scale))
            .when(matches!(self.size, IconButtonSize::Send), |button| {
                button.opacity(1.)
            })
    }
}

/// The .fm-capsule toolbar group, with 3 px inset and a 2 px inter-control gap.
pub struct ToolGroup;

impl ToolGroup {
    pub fn render(ui: Ui, controls: impl IntoIterator<Item = impl IntoElement>) -> Div {
        row()
            .h(TOOL_GROUP_HEIGHT)
            .flex_shrink_0()
            .px(SPACE_3)
            .gap(SPACE_2)
            .rounded(RADIUS_CAPSULE)
            .bg(ui.palette.capsule)
            .children(controls)
    }
}

fn tile_feedback(
    mut element: Stateful<Div>,
    ui: Ui,
    fill: Option<Rgba>,
    disabled: bool,
) -> Stateful<Div> {
    if let Some(fill) = fill {
        element = element.bg(fill);
    }
    if disabled {
        return element.opacity(0.35);
    }

    let mut transition = control_transition(ui.reduce_motion, 110, Some(0.97));
    if let Some(press) = &mut transition.press {
        press.down = press.up;
    }
    element.interactivity().set_style_transition(transition);
    element.hover(|style| style.bg(tint(ui, fill, 0.06)))
}

fn tint(ui: Ui, fill: Option<Rgba>, alpha: f32) -> Rgba {
    let overlay = Rgba {
        a: alpha,
        ..ui.palette.text
    };
    fill.map_or(overlay, |fill| fill.blend(overlay))
}

pub(super) fn feedback(
    mut element: Stateful<Div>,
    ui: Ui,
    fill: Option<Rgba>,
    disabled: bool,
    press: Option<f32>,
) -> Stateful<Div> {
    if let Some(fill) = fill {
        element = element.bg(fill);
    }
    if disabled {
        return element.opacity(0.35);
    }

    element
        .interactivity()
        .set_style_transition(control_transition(ui.reduce_motion, 110, press));
    element
        .hover(|style| style.bg(tint(ui, fill, 0.10)))
        .active(|style| style.bg(tint(ui, fill, 0.19)))
}
