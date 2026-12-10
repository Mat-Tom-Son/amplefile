//! Rows, cells and code share the same shaped text used for selection and clicks.
use super::document::Column;
use super::*;
use crate::appearance as style;
use crate::appearance::theme::Color;
use gpui::{Div, ObjectFit};
use markdown::mdast::AlignKind;

pub(super) fn flow(
    sections: &[Section],
    blocks: &[Block],
    text: &mut std::vec::IntoIter<StyledText>,
    width: f32,
    copy_button: &mut impl FnMut(usize) -> AnyElement,
) -> Div {
    let size = style::reading_size();
    let mut root = div()
        .flex()
        .flex_col()
        .w(gpui::Pixels::from(width))
        .flex_shrink_0();
    let mut previous_list = false;
    for (i, section) in sections.iter().enumerate() {
        let in_list = matches!(section, Section::Paragraph(index) if blocks[*index].depth > 0);
        let gap = if i == 0 {
            0.
        } else if in_list && previous_list {
            size * 0.35
        } else {
            style::paragraph_gap()
        };
        let element = match section {
            Section::Paragraph(index) => {
                let b = &blocks[*index];
                let indent = (b.depth as f32 * size * 1.25).min(width / 2.);
                let mut row = div()
                    .relative()
                    .flex_shrink_0()
                    .pl(gpui::Pixels::from(indent));
                if let Some(marker) = &b.marker {
                    row = row.child(
                        div()
                            .absolute()
                            .left(gpui::Pixels::from((indent - size * 0.95).max(0.)))
                            .text_color(style::rgb(Color::TextMuted))
                            .child(marker.clone()),
                    );
                }
                row.child(
                    div()
                        .w(gpui::Pixels::from(width - indent))
                        .when(b.heading > 0, |d| {
                            d.text_size(gpui::Pixels::from(
                                size * if b.heading == 1 { 1.5 } else { 1.16 },
                            ))
                        })
                        .children(text.next()),
                )
            }
            Section::Code {
                index,
                label,
                wraps,
            } => {
                let inset = (blocks[*index].depth as f32 * size * 1.3).min(width / 2.);
                let toolbar = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pl(SPACE_12)
                    .pr(SPACE_7)
                    .h(SEARCH_TOOL_WIDTH)
                    .cursor_default()
                    .bg(style::rgb(Color::Button))
                    .border_b_1()
                    .border_color(style::rgb(Color::Border))
                    .text_size(crate::appearance::ui().metrics.font(Text::Caption))
                    .text_color(style::rgb(Color::TextMuted))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(label.clone())
                    .child(copy_button(*index));
                div().pl(gpui::Pixels::from(inset)).child(
                    div()
                        .w(gpui::Pixels::from(width - inset))
                        .rounded(RADIUS_SOFT)
                        .overflow_hidden()
                        .border_1()
                        .border_color(style::rgb(Color::Border))
                        .bg(style::rgb(Color::Stripe))
                        .child(toolbar)
                        .child(
                            div()
                                .id(("fenced-code", *index))
                                .w_full()
                                .overflow_x_scroll()
                                .px(SPACE_12)
                                .py(SPACE_9)
                                .when(!*wraps, |d| d.whitespace_nowrap())
                                .font_family(style::code_family())
                                .children(text.next()),
                        ),
                )
            }
            Section::Quote(children) => div()
                .pl(SPACE_12)
                .border_l_2()
                .border_color(style::rgb(Color::QuoteBorder))
                .child(flow(
                    children,
                    blocks,
                    text,
                    (width - 14.).max(1.),
                    copy_button,
                )),
            Section::Rule => div().h(BORDER).bg(style::rgb(Color::ProseRule)),
            Section::Table { rows, columns } => table(rows, columns, text, width),
            Section::EmbeddedImage(image) => div().child(
                gpui::img(image.clone())
                    .max_w(gpui::Pixels::from(width))
                    .max_h(PROSE_IMAGE_HEIGHT)
                    .object_fit(ObjectFit::Contain),
            ),
        };
        root = root.child(element.mt(gpui::Pixels::from(gap)));
        previous_list = in_list;
    }
    root
}

fn table(
    rows: &[Range<usize>],
    columns: &[Column],
    text: &mut std::vec::IntoIter<StyledText>,
    width: f32,
) -> Div {
    let size = style::reading_size() * 0.92;
    let pad = 9.;
    // Size columns for their longest word. A wide table scrolls within the reply.
    let widths: Vec<_> = columns
        .iter()
        .map(|c| (c.longest_word as f32 * size * 0.62 + 2. * pad).clamp(52., 240.))
        .collect();
    let free = (width - 2. - widths.iter().sum::<f32>()).max(0.) / columns.len().max(1) as f32;
    let mut body = div().flex().flex_col().w(gpui::Pixels::from(
        widths.iter().sum::<f32>() + free * columns.len() as f32,
    ));
    for (row_index, row) in rows.iter().enumerate() {
        let mut line = div()
            .flex()
            .items_start()
            .when(row_index == 0, |d| d.bg(style::rgb(Color::Button)))
            .when(row_index > 0, |d| {
                d.border_t_1().border_color(style::rgb(Color::Border))
            });
        for (j, _) in row.clone().enumerate() {
            let cell = div()
                .flex_none()
                .w(gpui::Pixels::from(widths[j] + free))
                .px(gpui::Pixels::from(pad))
                .py(SPACE_5)
                .text_size(gpui::Pixels::from(size))
                .line_height(gpui::Pixels::from(size * 1.4))
                .flex()
                .map(|d| match columns[j].align {
                    AlignKind::Right => d.justify_end(),
                    AlignKind::Center => d.justify_center(),
                    _ => d,
                })
                .children(text.next());
            line = line.child(cell);
        }
        body = body.child(line);
    }
    let first = rows.first().map_or(0, |r| r.start);
    div()
        .w(gpui::Pixels::from(width))
        .overflow_hidden()
        .rounded(RADIUS_SOFT)
        .border_1()
        .border_color(style::rgb(Color::Border))
        .child(
            div()
                .id(("markdown-table", first))
                .overflow_x_scroll()
                .w_full()
                .child(body),
        )
}
