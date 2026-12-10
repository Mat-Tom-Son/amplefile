use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId,
    IntoElement, LayoutId, Pixels, ShapedLine, SharedString, Style, TextAlign, TextStyle, Window,
    size,
};
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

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
    fn new(text: &SharedString, mark: Option<Mark>, window: &Window) -> Self {
        let style = window.text_style();
        let rem = window.rem_size();
        let font_size = style.font_size.to_pixels(rem);
        let line_height = style.line_height.to_pixels(style.font_size, rem);
        let text = if text.contains(['\r', '\n']) {
            text.replace(['\r', '\n'], " ").into()
        } else {
            text.clone()
        };
        Self {
            line: Self::shape(&style, font_size, text, mark.as_ref(), window),
            style,
            font_size,
            line_height,
            mark,
        }
    }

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

    fn fit(
        &self,
        width: Pixels,
        trim_start: bool,
        trim_spaces: bool,
        window: &Window,
    ) -> Option<ShapedLine> {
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
                let prefix = &self.line.text[..cut];
                let prefix = if trim_spaces {
                    prefix.trim_end()
                } else {
                    prefix
                };
                (format!("{prefix}…"), prefix.len())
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
        let label = LabelLayout::new(&self.text, self.mark.clone(), window);
        let width = intrinsic_width(label.line.width, window.scale_factor());
        let line_height = label.line_height;
        let layout = window.request_measured_layout(
            Style {
                flex_grow: 1.,
                min_size: size(Pixels::ZERO.into(), Pixels::ZERO.into()),
                ..Style::default()
            },
            move |known, _, _, _| size(known.width.unwrap_or(width), line_height),
        );
        (layout, label)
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
        layout.fit(bounds.size.width, self.trim_start, false, window)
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

/// Wrap the filename once, then shape the second line and its ellipsis
/// together so each line has its own centered origin.
pub(super) struct TileLabel(pub SharedString);

type CaptionLines = [Option<ShapedLine>; 2];

impl LabelLayout {
    fn caption(&self, width: Pixels, window: &Window) -> CaptionLines {
        if self.line.width <= width {
            return [Some(self.line.clone()), None];
        }
        let text = &self.line.text;
        let run = self.style.to_run(text.len());
        // The selected caption also needs this layout, with every wrap point.
        // GPUI shares the wrap cache across clamped and unclamped layouts.
        let wrapped = window.text_system().shape_text(
            text.clone(),
            self.font_size,
            &[run],
            Some(width),
            None,
        );
        let cut = wrapped.ok().and_then(|lines| {
            let line = lines.first()?;
            let boundary = line.wrap_boundaries().first()?;
            let cut = line.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index;
            (cut > 0 && text.is_char_boundary(cut)).then_some(cut)
        });
        let Some(cut) = cut else {
            return [self.fit(width, false, true, window), None];
        };
        let first = Self::shape(
            &self.style,
            self.font_size,
            text[..cut].trim_end().to_owned().into(),
            None,
            window,
        );
        let rest = Self {
            line: Self::shape(
                &self.style,
                self.font_size,
                text[cut..].trim_start().to_owned().into(),
                None,
                window,
            ),
            style: self.style.clone(),
            font_size: self.font_size,
            line_height: self.line_height,
            mark: None,
        };
        [Some(first), rest.fit(width, false, true, window)]
    }
}

pub(super) struct TileLayout {
    label: LabelLayout,
    measured: RefCell<Option<(Pixels, CaptionLines)>>,
}

impl IntoElement for TileLabel {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for TileLabel {
    type RequestLayoutState = Rc<TileLayout>;
    type PrepaintState = CaptionLines;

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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = Rc::new(TileLayout {
            label: LabelLayout::new(&self.0, None, window),
            measured: RefCell::new(None),
        });
        let measure = state.clone();
        let layout =
            window.request_measured_layout(Style::default(), move |known, available, window, _| {
                let intrinsic = measure.label.line.width.ceil();
                let width = known.width.unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(width) => width.min(intrinsic),
                    _ => intrinsic,
                });
                let mut measured = measure.measured.borrow_mut();
                let lines = if let Some((measured_width, lines)) = measured.as_ref()
                    && *measured_width == width
                {
                    lines
                } else {
                    &measured
                        .insert((width, measure.label.caption(width, window)))
                        .1
                };
                size(
                    width,
                    measure.label.line_height * if lines[1].is_some() { 2. } else { 1. },
                )
            });
        (layout, state)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        _: &mut App,
    ) -> CaptionLines {
        state
            .measured
            .borrow_mut()
            .take()
            .filter(|(width, _)| *width == bounds.size.width)
            .map_or_else(
                || state.label.caption(bounds.size.width, window),
                |(_, lines)| lines,
            )
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        lines: &mut CaptionLines,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (index, line) in lines.iter().enumerate() {
            if let Some(line) = line {
                let mut origin = bounds.origin;
                origin.x += (bounds.size.width - line.width).max(Pixels::ZERO) / 2.;
                origin.y += state.label.line_height * index as f32;
                if let Err(error) = line.paint(origin, state.label.line_height, window, cx) {
                    eprintln!("Could not paint a file caption: {error}");
                }
            }
        }
    }
}

/// Reserve one physical pixel for Taffy's independent origin/extent rounding so
/// an unconstrained single-line label never spuriously ellipsizes at fractional
/// display scales such as 1.25x or 1.5x.
fn intrinsic_width(shaped: Pixels, scale_factor: f32) -> Pixels {
    let scale = scale_factor.max(1.);
    gpui::px(((f32::from(shaped) * scale).ceil() + 1.) / scale)
}

#[cfg(test)]
mod tests {
    use super::intrinsic_width;
    use gpui::px;

    #[test]
    fn intrinsic_width_survives_taffy_rounding_at_fractional_scales() {
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            for tenths in [100, 405, 813, 816, 819, 1201] {
                let shaped = px(tenths as f32 / 10.0);
                let requested = intrinsic_width(shaped, scale);
                let requested_phys = f32::from(requested) * scale;
                // Worst-case Taffy physical rounding for any fractional origin.
                for origin_hundredths in 0..100 {
                    let origin = origin_hundredths as f32 / 100.0;
                    let laid_out_phys = (origin + requested_phys).round() - origin.round();
                    let laid_out_logical = laid_out_phys / scale;
                    assert!(
                        laid_out_logical >= f32::from(shaped),
                        "scale={scale} shaped={shaped:?} requested={requested:?} origin={origin} laid_out={laid_out_logical}"
                    );
                }
            }
        }
    }
}
