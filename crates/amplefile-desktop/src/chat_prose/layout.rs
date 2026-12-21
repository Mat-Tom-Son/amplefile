//! Rows, cells and code share the same shaped text used for selection and clicks.
use super::*;
use crate::appearance as style;
use crate::appearance::theme::Color;
use gpui::{Div, ObjectFit};
use markdown::mdast::AlignKind;

/// Layout follows the same font runs as the selectable text.
pub(super) struct Measures {
    indents: Vec<f32>,
    cells: Vec<CellWidth>,
}

#[derive(Clone, Copy, Default)]
struct CellWidth {
    word: f32,
    line: f32,
}

const TABLE_PAD: f32 = 8.;
const MIN_TABLE_PAD: f32 = 4.;

fn table_size() -> f32 {
    style::reading_size() * 0.92
}

impl Measures {
    pub(super) fn new(document: &Document, window: &Window) -> Self {
        let size = style::reading_size();
        let mut text = window.text_style();
        text.font_family = style::reading_family();
        let indents = list_indents(document, size, |marker| {
            let run = text.to_run(marker.len());
            f32::from(
                window
                    .text_system()
                    .layout_line(marker, Pixels::from(size), &[run], None)
                    .width,
            )
        });
        Self {
            indents,
            cells: Vec::new(),
        }
    }

    pub(super) fn measure_cell(
        &mut self,
        i: usize,
        text: &str,
        runs: &[gpui::TextRun],
        window: &Window,
    ) {
        let line = window
            .text_system()
            .layout_line(text, Pixels::from(table_size()), runs, None);
        let width = f32::from(line.width);
        let mut start = None;
        let mut word = 0_f32;
        for glyph in line.runs.iter().flat_map(|run| &run.glyphs) {
            let x = f32::from(glyph.position.x);
            if text
                .get(glyph.index..)
                .and_then(|s| s.chars().next())
                .is_some_and(char::is_whitespace)
            {
                if let Some(left) = start.take() {
                    word = word.max(x - left);
                }
            } else {
                start.get_or_insert(x);
            }
        }
        if let Some(left) = start {
            word = word.max(width - left);
        }
        self.cells.resize(i + 1, CellWidth::default());
        self.cells[i] = CellWidth { word, line: width };
    }
}

/// Lists at the same depth can have very different markers. Reserve one
/// column per list, then add its parent's inset in document order.
fn list_indents(doc: &Document, size: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<f32> {
    let mut indents = vec![size * 1.25; doc.list_parents.len() + 1];
    indents[0] = 0.;
    for block in &doc.blocks {
        if let Some(marker) = &block.marker {
            indents[block.list] = indents[block.list].max(measure(marker).ceil() + size * 0.45);
        }
    }
    for (i, &parent) in doc.list_parents.iter().enumerate() {
        indents[i + 1] += indents[parent];
    }
    indents
}

pub(super) fn flow(
    sections: &[Section],
    blocks: &[Block],
    metrics: &Measures,
    text: &mut std::vec::IntoIter<StyledText>,
    width: f32,
    copy_button: &mut impl FnMut(usize) -> gpui::AnyElement,
) -> Div {
    let size = style::reading_size();
    let mut root = div()
        .flex()
        .flex_col()
        .w(gpui::Pixels::from(width))
        .flex_shrink_0();
    let mut previous_list = false;
    for (i, section) in sections.iter().enumerate() {
        let in_list = matches!(section, Section::Paragraph(index) if blocks[*index].list != 0);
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
                let indent = metrics.indents[b.list].min(width / 2.);
                let mut row = div()
                    .relative()
                    .flex_shrink_0()
                    .pl(gpui::Pixels::from(indent));
                if let Some(marker) = &b.marker {
                    row = row.child(
                        div()
                            .absolute()
                            .left(Pixels::ZERO)
                            .w(Pixels::from((indent - size * 0.45).max(0.)))
                            .text_right()
                            .truncate()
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
                let inset = metrics.indents[blocks[*index].list].min(width / 2.);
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
                        .child(WideBlock {
                            id: ("fenced-code", *index),
                            edge: style::rgb(Color::Stripe),
                            body: div()
                                .px(SPACE_12)
                                .py(SPACE_9)
                                .font_family(style::code_family())
                                .map(|body| {
                                    let content = text.next();
                                    if *wraps {
                                        body.children(content)
                                    } else {
                                        // The scroller measures its direct children. A flex-none
                                        // row gives it the actual longest shaped line, not just
                                        // the clipped width of the reading column.
                                        body.flex().child(
                                            div().flex_none().whitespace_nowrap().children(content),
                                        )
                                    }
                                }),
                        }),
                )
            }
            Section::Quote(children) => div()
                .pl(SPACE_12)
                .border_l_2()
                .border_color(style::rgb(Color::QuoteBorder))
                .child(flow(
                    children,
                    blocks,
                    metrics,
                    text,
                    (width - 14.).max(1.),
                    copy_button,
                )),
            Section::Rule => div().h(BORDER).bg(style::rgb(Color::ProseRule)),
            Section::Table { rows, columns } => table(rows, columns, &metrics.cells, text, width),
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

struct TableFit {
    widths: Vec<f32>,
    padding: f32,
}

/// Keep the reading size and fit whole words. Borrow a little space from
/// the gutters when that avoids sideways scrolling. For genuinely wide
/// tables keep the full spacing, since they scroll either way.
fn fit_columns(columns: &[CellWidth], available: f32) -> TableFit {
    // A very long URL or code fragment must not dominate the entire table.
    let content = |width: f32| width.ceil().clamp(32., 224.);
    let min_text: f32 = columns.iter().map(|c| content(c.word)).sum();
    let room = (available - min_text) / (columns.len().max(1) * 2) as f32;
    let padding = if room >= MIN_TABLE_PAD {
        room.floor().min(TABLE_PAD)
    } else {
        TABLE_PAD
    };
    // Share any remaining space in proportion to the text that would wrap.
    let padded = |value: f32| content(value) + 2. * padding;
    let mut widths: Vec<_> = columns.iter().map(|c| padded(c.word)).collect();
    let spare = (available - widths.iter().sum::<f32>()).max(0.);
    let needed: f32 = columns
        .iter()
        .zip(&widths)
        .map(|(c, min)| padded(c.line) - min)
        .sum();
    let extra = (spare - needed).max(0.) / columns.len().max(1) as f32;
    let fraction = if needed > 0. {
        (spare / needed).min(1.)
    } else {
        0.
    };
    for (col, width) in columns.iter().zip(&mut widths) {
        *width += extra + (padded(col.line) - *width) * fraction;
    }
    TableFit { widths, padding }
}

fn table(
    rows: &[Range<usize>],
    columns: &[AlignKind],
    cells: &[CellWidth],
    text: &mut std::vec::IntoIter<StyledText>,
    width: f32,
) -> Div {
    let size = table_size();
    let mut desired = vec![CellWidth::default(); columns.len()];
    for row in rows {
        for (column, cell) in desired.iter_mut().zip(&cells[row.clone()]) {
            column.word = column.word.max(cell.word);
            column.line = column.line.max(cell.line);
        }
    }
    let TableFit { widths, padding } = fit_columns(&desired, (width - 2.).max(0.));
    let mut body = div()
        .flex()
        .flex_col()
        .w(Pixels::from(widths.iter().sum::<f32>()));
    for (row_index, row) in rows.iter().enumerate() {
        let mut line = div()
            .flex()
            .items_start()
            .when(row_index == 0, |d| d.bg(style::rgb(Color::Button)))
            .when(row_index > 0, |d| {
                d.border_t_1().border_color(style::rgb(Color::Border))
            });
        for (j, _) in row.clone().enumerate() {
            // Constrain the text block itself. A bare flex text child
            // otherwise paints its intrinsic line into the next column.
            let content = div()
                .w(Pixels::from(widths[j] - 2. * padding))
                .map(|d| match columns[j] {
                    AlignKind::Right => d.text_right(),
                    AlignKind::Center => d.text_center(),
                    _ => d,
                })
                .children(text.next());
            let cell = div()
                .flex_none()
                .overflow_hidden()
                .w(Pixels::from(widths[j]))
                .px(Pixels::from(padding))
                .py(SPACE_5)
                .text_size(Pixels::from(size))
                .line_height(Pixels::from(size * 1.4))
                .child(content);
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
        .child(WideBlock {
            id: ("markdown-table", first),
            edge: style::rgb(Color::Panel),
            body: div().child(body),
        })
}

/// Keep horizontal motion local to the block. Draw overflow cues after
/// layout, without putting hit targets over selectable text or links.
#[derive(IntoElement)]
struct WideBlock {
    id: (&'static str, usize),
    edge: gpui::Rgba,
    body: Div,
}

impl gpui::RenderOnce for WideBlock {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui::{
            Bounds, ScrollHandle, canvas, fill, linear_color_stop, linear_gradient, point, size,
        };
        let scroll = w
            .use_keyed_state(self.id, cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let edge = self.edge;
        div()
            .relative()
            .w_full()
            .child(
                self.body
                    .id(self.id)
                    .w_full()
                    .overflow_x_scroll()
                    .track_scroll(&scroll),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let x = -scroll.offset().x;
                        let remaining = scroll.max_offset().width - x;
                        let width = SPACE_24.min(bounds.size.width * 0.2);
                        for (amount, start, angle) in [
                            (x, bounds.left(), 270.),
                            (remaining, bounds.right() - width, 90.),
                        ] {
                            if amount <= SPACE_1 {
                                continue;
                            }
                            let color = linear_color_stop(edge, 1.);
                            let gradient = linear_gradient(
                                angle,
                                linear_color_stop(edge, 0.).opacity(0.),
                                color.opacity((amount / SPACE_8).min(1.)),
                            );
                            w.paint_quad(fill(
                                Bounds::new(
                                    point(start, bounds.top()),
                                    size(width, bounds.size.height),
                                ),
                                gradient,
                            ));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_and_independent_lists_reserve_their_own_markers() {
        let doc = parse(
            "99. One\n    - Nested\n100. Two\n\nNext list\n\n- Three",
            None,
        );
        let x = list_indents(&doc, 14., |s| if s == "100." { 29.8 } else { 8. });
        assert_eq!(doc.list_parents, [0, 1, 0]);
        assert_eq!(x[0], 0.);
        assert!(x[1] >= 36.);
        assert!(x[2] >= x[1] + 14.);
        assert!(x[3] < x[1]);
    }

    #[test]
    fn table_gutters_make_room_for_a_fourth_column_without_squeezing_text() {
        let columns = [54., 49., 46., 71.].map(|word| CellWidth {
            word,
            line: word + 24.,
        });
        for (available, padding) in [(320., 8.), (262., 5.), (252., 4.), (212., 8.)] {
            let fit = fit_columns(&columns, available);
            assert_eq!(fit.padding, padding);
            for (column, width) in columns.iter().zip(&fit.widths) {
                assert!(*width >= column.word + 2. * padding);
            }
            let actual: f32 = fit.widths.iter().sum();
            if available < 252. {
                assert!(actual > available);
            } else {
                assert!((actual - available).abs() < 0.01);
            }
        }
    }

    #[test]
    fn columns_fit_available_space_or_scroll_and_do_not_collapse() {
        let cells = [
            CellWidth {
                word: 28.,
                line: 35.,
            },
            CellWidth {
                word: 55.,
                line: 119.,
            },
        ];
        for width in [124., 160., 300.] {
            let sizes = fit_columns(&cells, width).widths;
            assert!((sizes.iter().sum::<f32>() - width).abs() < 0.01);
            assert!(sizes[1] > sizes[0]);
        }
        assert_eq!(fit_columns(&cells, 70.).widths, [48., 71.]);
        assert_eq!(
            fit_columns(
                &[CellWidth {
                    word: 1350.,
                    line: 1760.
                }],
                120.
            )
            .widths,
            [240.]
        );
    }
}
