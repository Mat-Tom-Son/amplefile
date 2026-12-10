use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, IntoElement,
    LayoutId, Pixels, ShapedLine, SharedString, Style, TextAlign, TextStyle, Window, size,
};
use std::ops::Range;

#[derive(Clone)]
pub(super) struct Mark {
    pub range: Range<usize>,
    pub color: Hsla,
}

/// Fit the shaped label to its final width. Measuring the intrinsic width
/// first lets flexbox allocate space without turning an intrinsic measurement
/// into a cached, clipped paint result.
pub(super) struct Ellipsis {
    pub text: SharedString,
    pub trim_start: bool,
    pub mark: Option<Mark>,
}

impl IntoElement for Ellipsis {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

pub(super) struct LabelLayout {
    line: ShapedLine,
    style: TextStyle,
    font_size: Pixels,
    line_height: Pixels,
    mark: Option<Mark>,
}

impl LabelLayout {
    fn shape(
        style: &TextStyle,
        font_size: Pixels,
        text: SharedString,
        mark: Option<&Mark>,
        window: &Window,
    ) -> ShapedLine {
        let Some(mark) = mark else {
            let run = style.to_run(text.len());
            return window
                .text_system()
                .shape_line(text, font_size, &[run], None);
        };
        let mut selected = style.to_run(mark.range.len());
        selected.background_color = Some(mark.color);
        let runs = [
            style.to_run(mark.range.start),
            selected,
            style.to_run(text.len() - mark.range.end),
        ];
        let runs: Vec<_> = runs.into_iter().filter(|run| run.len > 0).collect();
        window
            .text_system()
            .shape_line(text, font_size, &runs, None)
    }

    fn fit(&self, width: Pixels, trim_start: bool, window: &Window) -> Option<ShapedLine> {
        if self.line.width <= width {
            return Some(self.line.clone());
        }
        let ellipsis = Self::shape(&self.style, self.font_size, "…".into(), None, window);
        if ellipsis.width > width {
            return None;
        }

        // A shaped glyph carries its UTF-8 cluster offset. Keeping complete
        // clusters preserves ligatures and combining sequences at the cut.
        let mut cuts: Vec<_> = self
            .line
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| glyph.index)
            .filter(|index| *index != 0 && self.line.text.is_char_boundary(*index))
            .collect();
        cuts.sort_unstable();
        cuts.dedup();
        if trim_start {
            cuts.reverse();
        }

        // Shape the retained text together with its ellipsis. Kerning,
        // fallback glyphs, and bidirectional text can change the fit.
        let mut fitted = ellipsis;
        let mut best_len = 0;
        let _ = cuts.partition_point(|&cut| {
            let (text, len) = if trim_start {
                (
                    format!("…{}", &self.line.text[cut..]),
                    self.line.text.len() - cut,
                )
            } else {
                (format!("{}…", &self.line.text[..cut]), cut)
            };
            let mark = self.mark.as_ref().and_then(|mark| {
                let range = if trim_start {
                    let prefix = "…".len();
                    (mark.range.start.saturating_sub(cut) + prefix)
                        ..(mark.range.end.saturating_sub(cut) + prefix)
                } else {
                    mark.range.start.min(cut)..mark.range.end.min(cut)
                };
                (!range.is_empty()).then_some(Mark {
                    range,
                    color: mark.color,
                })
            });
            let line = Self::shape(
                &self.style,
                self.font_size,
                text.into(),
                mark.as_ref(),
                window,
            );
            if line.width <= width {
                if len > best_len {
                    best_len = len;
                    fitted = line;
                }
                true
            } else {
                false
            }
        });
        Some(fitted)
    }
}

impl Element for Ellipsis {
    type RequestLayoutState = LabelLayout;
    type PrepaintState = Option<ShapedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, LabelLayout) {
        let style = window.text_style();
        let rem = window.rem_size();
        let font_size = style.font_size.to_pixels(rem);
        let line_height = style.line_height.to_pixels(style.font_size, rem);
        let text = if self.text.contains(['\r', '\n']) {
            self.text.replace(['\r', '\n'], " ").into()
        } else {
            self.text.clone()
        };
        let line = LabelLayout::shape(&style, font_size, text, self.mark.as_ref(), window);
        let width = line.width.ceil();
        let layout = window.request_measured_layout(
            Style {
                flex_grow: 1.,
                min_size: size(Pixels::ZERO.into(), Pixels::ZERO.into()),
                ..Style::default()
            },
            move |known, _, _, _| size(known.width.unwrap_or(width), line_height),
        );
        (
            layout,
            LabelLayout {
                line,
                style,
                font_size,
                line_height,
                mark: self.mark.clone(),
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut LabelLayout,
        window: &mut Window,
        _: &mut App,
    ) -> Option<ShapedLine> {
        layout.fit(bounds.size.width, self.trim_start, window)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut LabelLayout,
        line: &mut Option<ShapedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(line) = line {
            let mut origin = bounds.origin;
            let room = bounds.size.width - line.width;
            origin.x += match layout.style.text_align {
                TextAlign::Left => Pixels::ZERO,
                TextAlign::Center => room / 2.,
                TextAlign::Right => room,
            };
            if layout.mark.is_some() {
                let _ = line.paint_background(origin, layout.line_height, window, cx);
            }
            if let Err(error) = line.paint(origin, layout.line_height, window, cx) {
                eprintln!("Could not paint a control label: {error}");
            }
        }
    }
}
