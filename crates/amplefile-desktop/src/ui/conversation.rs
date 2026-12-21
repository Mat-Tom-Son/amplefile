use super::{
    Button, ButtonSize, ButtonVariant, Tooltip, Ui,
    button::feedback,
    column, icons,
    motion::{control_transition, ease},
    row,
    tokens::*,
};
use gpui::{
    BoxShadow, Div, ElementId, FontWeight, Pixels, Rgba, SharedString, Stateful, StyleTransition,
    Styled, div, point, prelude::*, relative,
};

/// The file-window .fm-ph and the standalone .popover-header.
#[derive(Clone, Copy)]
pub enum ChatHeader {
    Worker,
    Agent { back: bool },
}

impl ChatHeader {
    pub fn layout(self, ui: Ui) -> Div {
        let header = row().w_full().flex_shrink_0();
        match self {
            Self::Worker => header.h(TOOLBAR_HEIGHT).px(SPACE_12).gap(SPACE_6),
            Self::Agent { back } => header
                .h(AGENT_HEADER_HEIGHT)
                .pl(if back { SPACE_8 } else { SPACE_14 })
                .pr(SPACE_8)
                .gap(SPACE_4)
                .border_b(BORDER)
                .border_color(ui.palette.card_border),
        }
    }

    pub fn title(ui: Ui, title: impl Into<SharedString>) -> Stateful<Div> {
        ui.hinted_label("chat-heading", title, Text::Body)
            .font_weight(FontWeight::SEMIBOLD)
    }

    /// .fm-ph-t opens the Worker's Chat menu.
    pub fn menu_button(
        ui: Ui,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        open: bool,
        caret: impl IntoElement,
    ) -> Stateful<Div> {
        let title = title.into();
        let label = if open {
            ui.ellipsis(title, Text::Body)
                .font_weight(FontWeight::SEMIBOLD)
                .into_any_element()
        } else {
            Self::title(ui, title).into_any_element()
        };
        feedback(
            row()
                .id(id)
                .min_w_0()
                .min_h(ui.metrics.compact_button())
                .px(SPACE_6)
                .py(SPACE_4)
                .gap(SPACE_4)
                .rounded(RADIUS_SMALL)
                .child(label)
                .child(caret),
            ui,
            open.then_some(ui.palette.capsule),
            false,
            Some(0.95),
        )
    }
}

/// .message-list and .popover-transcript, including the person's .message-surface
/// and the metadata that appears on hover or focus.
pub struct Transcript;

impl Transcript {
    pub fn inset(agent: bool) -> Pixels {
        if agent { SPACE_16 } else { SPACE_20 }
    }

    pub fn line(width: Pixels, agent: bool) -> Div {
        column()
            .w(width)
            .flex_shrink_0()
            .mx_auto()
            .px(Self::inset(agent))
            .py(SPACE_7)
    }

    pub fn assistant(line: Div, agent: bool) -> Div {
        line.when(!agent, |line| {
            line.px(Self::inset(agent) + SPACE_2).py(SPACE_7 + SPACE_6)
        })
    }

    pub fn user_bubble(fill: Rgba, paragraph_margin: Pixels) -> Div {
        column()
            .flex_shrink_0()
            .px(SPACE_12)
            .pt(SPACE_7)
            .pb(SPACE_7 + paragraph_margin)
            .rounded(RADIUS_BUBBLE)
            .bg(fill)
    }

    pub fn footer(user: bool, agent: bool) -> Div {
        row()
            .min_h(if agent {
                HEADING_ACTION
            } else {
                CHAT_HEADING_ACTION
            })
            .mt(SPACE_2)
            .gap(SPACE_5)
            .when(user && !agent, |footer| footer.mb(-SPACE_8).gap(SPACE_8))
    }

    pub fn copy(ui: Ui, id: impl Into<ElementId>, agent: bool) -> Stateful<Div> {
        feedback(
            row()
                .id(id)
                .w(MESSAGE_COPY_WIDTH)
                .h(if agent {
                    HEADING_ACTION
                } else {
                    CHAT_HEADING_ACTION
                })
                .justify_center()
                .rounded(RADIUS_SMALL)
                .text_color(ui.palette.subtle),
            ui,
            None,
            false,
            None,
        )
    }
}

/// The .composer-model-menu and .composer-command-menu composer overlays.
#[derive(Clone, Copy)]
pub enum ComposerMenu {
    Models { agent: bool },
    Context,
}

impl ComposerMenu {
    pub fn width(self) -> Pixels {
        match self {
            Self::Models { agent: false } => MODEL_MENU_WIDTH,
            Self::Models { agent: true } => AGENT_MODEL_MENU_WIDTH,
            Self::Context => CONTEXT_MENU_WIDTH,
        }
    }

    pub fn surface(self, ui: Ui, width: Pixels, height: Pixels, paper: Rgba) -> Stateful<Div> {
        column()
            .id("motion-popover-surface")
            .w(self.width().min(width))
            .max_h(height)
            .overflow_y_scroll()
            .p(SPACE_6)
            .gap(SPACE_4)
            .bg(paper)
            .rounded(RADIUS_SOFT)
            .shadow(vec![
                BoxShadow {
                    color: ui.palette.card_border.into(),
                    offset: point(Pixels::ZERO, Pixels::ZERO),
                    blur_radius: Pixels::ZERO,
                    spread_radius: BORDER,
                },
                BoxShadow {
                    color: gpui::black().opacity(0.16),
                    offset: point(Pixels::ZERO, SPACE_10),
                    blur_radius: POPOVER_SHADOW_BLUR,
                    spread_radius: Pixels::ZERO,
                },
            ])
    }

    pub fn heading(ui: Ui, title: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div().pt(SPACE_8).pb(SPACE_3).px(SPACE_10), Text::Compact)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ui.palette.muted)
            .child(title.into())
    }

    pub fn harness_heading(
        ui: Ui,
        title: impl Into<SharedString>,
        logo: Option<gpui::AnyElement>,
        divider: bool,
    ) -> Div {
        row()
            .w_full()
            .items_center()
            .gap(SPACE_6)
            .when(divider, |el| {
                el.mt(SPACE_4)
                    .pt(SPACE_8)
                    .border_t(BORDER)
                    .border_color(ui.palette.card_border)
            })
            .when(!divider, |el| el.pt(SPACE_8))
            .pb(SPACE_4)
            .px(SPACE_10)
            .children(logo)
            .child(
                ui.metrics
                    .text(div().min_w_0(), Text::Body)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui.palette.text)
                    .child(title.into()),
            )
    }

    pub fn option(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        selected: bool,
    ) -> Stateful<Div> {
        let fill = if selected {
            Some(Rgba {
                a: 0.14,
                ..ui.palette.accent
            })
        } else {
            None
        };
        feedback(
            row()
                .id(id)
                .min_w_0()
                .py(SPACE_8)
                .px(SPACE_10)
                .gap(SPACE_8)
                .rounded(RADIUS_CONTROL)
                .child(ui.hinted_label("model-label", label, Text::Body).flex_1()),
            ui,
            fill,
            false,
            None,
        )
    }

    pub fn usage_bar(ui: Ui, percent: f32, fill: Rgba) -> Div {
        div()
            .h(SPACE_6)
            .bg(Rgba {
                a: 0.20,
                ..ui.palette.muted
            })
            .rounded(RADIUS_CAPSULE)
            .overflow_hidden()
            .child(div().h_full().w(relative(percent / 100.)).bg(fill))
    }
}

/// The .composer-panel-meta and .composer-controls strip and its trigger chips.
pub struct ComposerMeta;

impl ComposerMeta {
    /// The Agent's .composer-action keeps its glyph visible when disabled.
    pub fn agent_command(
        ui: Ui,
        label: &'static str,
        idle_fill: Rgba,
        running: bool,
        enabled: bool,
    ) -> Stateful<Div> {
        row()
            .id("send-stop")
            .justify_center()
            .size(SEND_SIZE)
            .rounded(RADIUS_CAPSULE)
            .text_color(if enabled {
                ui.palette.on_accent
            } else {
                ui.palette.muted
            })
            .bg(if enabled {
                ui.palette.accent
            } else {
                idle_fill
            })
            .when(enabled, |button| {
                button
                    .cursor_default()
                    .hover(move |mut style| {
                        style.paint_brightness = Some(if running { 1.08 } else { 1.06 });
                        style
                    })
                    .when(!running, |button| {
                        button.active(|mut style| {
                            style.paint_brightness = Some(0.92);
                            style
                        })
                    })
            })
            .child(icons::glyph(
                if running { "stop" } else { "send" },
                if running { SPACE_10 } else { SMALL_ICON },
            ))
            .tooltip(move |_, cx| Tooltip::view(ui, label, cx))
    }

    pub fn layout() -> Div {
        row().w_full().min_w_0().h(HEADING_ACTION).gap(SPACE_6)
    }

    pub fn place(element: Div) -> Div {
        element.mt(SPACE_6).pl(SPACE_8).pr(SPACE_9).flex_shrink_0()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn model(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        leading: Option<gpui::AnyElement>,
        agent: bool,
        setup: bool,
        open: bool,
        disabled: bool,
    ) -> Stateful<Div> {
        let label = label.into();
        let radius = if setup { RADIUS_CAPSULE } else { RADIUS_SMALL };
        let inset = if setup {
            SPACE_9
        } else if agent {
            SPACE_5
        } else {
            SPACE_6
        };
        let button = row()
            .id(id)
            .min_w_0()
            .max_w_full()
            .min_h(if agent {
                MESSAGE_COPY_WIDTH
            } else {
                HEADING_ACTION
            })
            .px(inset)
            .gap(SPACE_5)
            .rounded(radius)
            .text_color(if setup {
                ui.palette.link
            } else {
                ui.palette.muted
            })
            .font_weight(if setup {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .children(leading)
            .when_else(
                open,
                |button| button.child(ui.ellipsis(label.clone(), Text::Caption)),
                |button| {
                    button.child(ui.hinted_label("selected-model", label.clone(), Text::Caption))
                },
            )
            .when(!setup, |button| {
                button.child(icons::glyph("chevron-down", CARET_ICON))
            });
        feedback(
            button,
            ui,
            if setup {
                Some(Rgba {
                    a: 0.14,
                    ..ui.palette.accent
                })
            } else {
                open.then_some(ui.palette.hover)
            },
            disabled,
            None,
        )
    }

    pub fn context(
        ui: Ui,
        id: impl Into<ElementId>,
        label: &'static str,
        meter: impl IntoElement,
        open: bool,
        hover: Rgba,
    ) -> Stateful<Div> {
        let mut trigger = row()
            .id(id)
            .h(HEADING_ACTION)
            .px(SPACE_3)
            .gap(SPACE_4)
            .flex_shrink_0()
            .rounded(RADIUS_CAPSULE)
            .text_color(ui.palette.muted)
            .font_weight(FontWeight::MEDIUM)
            .child(ui.ellipsis(label, Text::Caption))
            .child(meter)
            .when(open, |trigger| trigger.bg(hover))
            .hover(|style| style.bg(hover));
        trigger
            .interactivity()
            .set_style_transition(StyleTransition {
                easing: ease,
                ..control_transition(ui.reduce_motion, 110, None)
            });
        trigger
    }

    /// .conversation-context-meter svg, a track and the filled fraction of context.
    pub fn meter(ui: Ui, percent: Option<f32>, fill: Rgba) -> Div {
        let color = ui.palette.muted;
        div().size(ICON).flex_shrink_0().child(
            gpui::canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let disk = bounds.dilate(-SPACE_2);
                    window.paint_quad(gpui::quad(
                        disk,
                        disk.size.width / 2.,
                        gpui::transparent_black(),
                        SPACE_2,
                        gpui::Hsla::from(color).opacity(0.55),
                        gpui::BorderStyle::Solid,
                    ));
                    let Some(percent) = percent.filter(|p| *p > 0.) else {
                        return;
                    };
                    let radius = disk.size.width / 2. - SPACE_2;
                    let center = disk.center();
                    let fraction = percent.clamp(0., 100.) / 100.;
                    let steps = (fraction * 24.).ceil() as usize;
                    let mut path = gpui::PathBuilder::fill();
                    path.move_to(center);
                    for i in 0..=steps {
                        let angle = std::f32::consts::TAU * fraction * (i as f32 / steps as f32)
                            - std::f32::consts::FRAC_PI_2;
                        path.line_to(center + point(radius * angle.cos(), radius * angle.sin()));
                    }
                    path.close();
                    if let Ok(path) = path.build() {
                        window.paint_path(path, fill);
                    }
                },
            )
            .size_full(),
        )
    }
}

/// .work-steps-summary and .work-step, used in Worker and Agent transcripts.
pub struct WorkSteps;

impl WorkSteps {
    pub fn summary(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        icon: &'static str,
        disclosure: impl IntoElement,
    ) -> Stateful<Div> {
        feedback(
            row()
                .id(id)
                .min_w_0()
                .min_h(CHAT_HEADING_ACTION)
                .px(SPACE_9)
                .py(SPACE_3)
                .gap(SPACE_6)
                .rounded(RADIUS_DIALOG)
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.palette.muted)
                .child(icons::glyph(icon, SPACE_12))
                .child(ui.hinted_label("summary", label, Text::Compact))
                .child(disclosure),
            ui,
            Some(ui.palette.capsule),
            false,
            None,
        )
    }

    pub fn line(ui: Ui, icon: &'static str, content: impl IntoElement) -> Div {
        row()
            .min_w_0()
            .items_start()
            .gap(SPACE_8)
            .py(SPACE_4)
            .child(
                icons::glyph(icon, ICON)
                    .mt(SPACE_2)
                    .text_color(ui.palette.muted),
            )
            .child(div().flex_1().min_w_0().child(content))
    }

    pub fn label(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.ellipsis(label, Text::Compact)
            .font_weight(FontWeight::MEDIUM)
    }

    pub fn disclosure(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl IntoElement,
        chevron: impl IntoElement,
    ) -> Stateful<Div> {
        feedback(
            row()
                .id(id)
                .min_w_0()
                .w_full()
                .min_h(CHAT_HEADING_ACTION)
                .gap(SPACE_6)
                .pr(SPACE_4)
                .rounded(RADIUS_SMALL)
                .child(div().min_w_0().flex_1().child(label))
                .child(chevron),
            ui,
            None,
            false,
            None,
        )
    }

    /// .work-step-target.file retains its place beside the verb.
    pub fn file_link(
        ui: Ui,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
    ) -> Stateful<Div> {
        feedback(
            row()
                .id(id)
                .min_w_0()
                .rounded(RADIUS_TIGHT)
                .text_color(ui.palette.link)
                .max_w_full()
                .child(ui.file_label(title, Text::Compact, false)),
            ui,
            None,
            false,
            None,
        )
    }
}

/// .work-question and its answer controls.
pub struct WorkQuestion;

impl WorkQuestion {
    pub fn layout(accent: Rgba) -> Div {
        column()
            .w_full()
            .my(SPACE_14)
            .pl(SPACE_14)
            .gap(SPACE_9)
            .border_l(SPACE_2)
            .border_color(accent)
    }

    pub fn field_group() -> Div {
        column().min_w_0().gap(SPACE_8)
    }

    pub fn prompt(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::QuestionPrompt)
            .font_weight(FontWeight::MEDIUM)
            .child(label.into())
    }

    pub fn origin(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::QuestionOrigin)
            .opacity(WORK_QUESTION_ORIGIN_OPACITY)
            .child(label.into())
    }

    /// .work-question-field > small uses the document's small-text size.
    pub fn heading(ui: Ui, label: impl Into<SharedString>) -> Div {
        ui.metrics
            .text(div(), Text::QuestionHeading)
            .child(label.into())
    }

    /// Give option text a real wrapping width. A selected answer needs a
    /// visible mark, including when its outline is also showing focus.
    pub fn choice(
        ui: Ui,
        id: impl Into<ElementId>,
        selected: Option<bool>,
        multiple: bool,
        disabled: bool,
        text: Div,
    ) -> Stateful<Div> {
        let active = selected == Some(true);
        let fill = Rgba {
            a: if active { 0.13 } else { 0.05 },
            ..ui.palette.accent
        };
        let outline = if active {
            ui.palette.accent
        } else {
            ui.palette.secondary_outline
        };
        let option = row()
            .id(id)
            .w_full()
            .min_w_0()
            .items_start()
            .min_h(QUESTION_OPTION_HEIGHT)
            .px(SPACE_10)
            .py(SPACE_8)
            .gap(SPACE_8)
            .rounded(RADIUS_SOFT)
            .border(BORDER)
            .border_color(outline)
            .when_some(selected, |option, checked| {
                let mark = row()
                    .mt(((ui.metrics.line(Text::Body) - SMALL_ICON) / 2.).max(Pixels::ZERO))
                    .flex_shrink_0()
                    .size(SMALL_ICON)
                    .justify_center()
                    .rounded(if multiple {
                        RADIUS_TIGHT
                    } else {
                        RADIUS_CAPSULE
                    })
                    .border(BORDER)
                    .border_color(if checked {
                        ui.palette.accent
                    } else {
                        ui.palette.muted
                    })
                    .when(checked, |mark| {
                        mark.bg(ui.palette.accent).when_else(
                            multiple,
                            |mark| {
                                mark.child(
                                    icons::glyph("check", SPACE_12)
                                        .text_color(ui.palette.on_accent),
                                )
                            },
                            |mark| {
                                mark.child(
                                    div()
                                        .size(SPACE_6)
                                        .rounded(RADIUS_CAPSULE)
                                        .bg(ui.palette.on_accent),
                                )
                            },
                        )
                    });
                option.child(mark)
            })
            .child(text.min_w_0().flex_1());
        feedback(option, ui, Some(fill), disabled, None)
    }

    /// .work-primary-button uses the Work accent at the disabled opacity.
    pub fn answer(
        ui: Ui,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        disabled: bool,
    ) -> impl IntoElement<Element = Stateful<Div>> {
        Button::new(ui, id, label)
            .size(ButtonSize::WorkAnswer)
            .variant(ButtonVariant::Primary)
            .disabled(disabled)
            .build()
    }

    pub fn field_input<T: Styled>(ui: Ui, input: T) -> T {
        ui.metrics
            .text(input, Text::QuestionInput)
            .items_start()
            .p_0()
    }

    pub fn field(ui: Ui) -> Div {
        div()
            .w_full()
            .min_h(QUESTION_FIELD_HEIGHT)
            .py(SPACE_10)
            .px(SPACE_12)
            .border(BORDER)
            .rounded(RADIUS_DIALOG)
            .bg(ui.palette.field)
            .border_color(ui.palette.field_border)
    }
}

/// .child-work-row and .child-breadcrumb keep the relationship visible inside a Chat.
pub struct ChildChatRow;

impl ChildChatRow {
    pub fn render(
        ui: Ui,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        state: impl Into<SharedString>,
        elapsed: Option<SharedString>,
    ) -> Stateful<Div> {
        let state = state.into();
        let attention = state.as_str() == "Question";
        let ink = if attention {
            ui.palette.link
        } else {
            ui.palette.muted
        };
        feedback(
            row()
                .id(id)
                .w_full()
                .min_w_0()
                .px(SPACE_4)
                .py(SPACE_5)
                .gap(SPACE_8)
                .rounded(RADIUS_SMALL)
                .child(icons::glyph("branch-fork", ICON).text_color(ui.palette.muted))
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap(SPACE_2)
                        .child(
                            ui.hinted_label("child-title", title, Text::Compact)
                                .w_full()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(
                            ui.ellipsis(detail, Text::Caption)
                                .text_color(ui.palette.muted),
                        ),
                )
                .child(
                    column()
                        .items_end()
                        .gap(SPACE_2)
                        .child(
                            ui.ellipsis(state, Text::Compact)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink),
                        )
                        .children(elapsed.map(|time| {
                            ui.ellipsis(time, Text::Caption)
                                .text_color(ui.palette.muted)
                        })),
                )
                .child(icons::glyph("chevron", SPACE_12).text_color(ink)),
            ui,
            attention.then_some(Rgba {
                a: 0.08,
                ..ui.palette.accent
            }),
            false,
            None,
        )
    }

    pub fn breadcrumb(
        ui: Ui,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
    ) -> Stateful<Div> {
        feedback(
            row()
                .id(id)
                .min_w_0()
                .min_h(ui.metrics.compact_button())
                .pl(SPACE_2)
                .pr(SPACE_5)
                .gap(SPACE_2)
                .rounded(RADIUS_SMALL)
                .text_color(ui.palette.muted)
                .child(icons::glyph("back", SMALL_ICON))
                .child(ui.hinted_label("child-parent-title", title, Text::Compact)),
            ui,
            None,
            false,
            None,
        )
    }
}

/// .generated-image constrains the intrinsic aspect ratio inside the transcript.
pub struct ChatPicture;

impl ChatPicture {
    pub fn frame(ui: Ui, available: Pixels, ratio: Option<f32>) -> Div {
        let mut width = available.min(GENERATED_PICTURE_WIDTH);
        let height = if let Some(ratio) = ratio {
            width = width.min(GENERATED_PICTURE_HEIGHT * ratio);
            width / ratio
        } else {
            PICTURE_PLACEHOLDER_HEIGHT
        };
        div()
            .w(width)
            .h(height)
            .mt(SPACE_10)
            .flex_shrink_0()
            .border(BORDER)
            .border_color(ui.palette.card_border)
            .bg(ui.palette.card)
            .rounded(RADIUS_SOFT)
            .overflow_hidden()
    }
}
