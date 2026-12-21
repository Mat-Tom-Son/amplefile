use super::{Ui, row, tokens::*};
use gpui::{Div, ElementId, Pixels, Rgba, Stateful, div, prelude::*};

/// .fm-preview and its fixed header, body, and text styles.
pub struct PreviewFrame;

impl PreviewFrame {
    pub fn overlay(top_chrome: Pixels) -> Div {
        row().absolute().inset_0().top(-top_chrome).justify_center()
    }

    pub fn layout(ui: Ui, viewport: gpui::Size<Pixels>, line: Rgba) -> Div {
        super::column()
            .w(PREVIEW_WIDTH.min(viewport.width - PREVIEW_SIDE_CLEARANCE))
            .h(PREVIEW_HEIGHT.min(viewport.height - PREVIEW_VERTICAL_CLEARANCE))
            .overflow_hidden()
            .rounded(RADIUS_SHEET)
            .border(BORDER)
            .border_color(line)
            .bg(ui.palette.card)
            .shadow(vec![gpui::BoxShadow {
                color: gpui::black().opacity(0.28),
                offset: gpui::point(Pixels::ZERO, PREVIEW_SHADOW_OFFSET),
                blur_radius: PREVIEW_SHADOW_BLUR,
                spread_radius: Pixels::ZERO,
            }])
    }

    pub fn heading(ui: Ui, title: String, line: Rgba) -> Div {
        row()
            .w_full()
            .h(PREVIEW_HEADER_HEIGHT)
            .flex_shrink_0()
            .gap(SPACE_8)
            .pl(SPACE_16)
            .pr(SPACE_8)
            .border_b(BORDER)
            .border_color(line)
            .child(
                ui.ellipsis(title, Text::Body)
                    .flex_1()
                    .font_weight(gpui::FontWeight::SEMIBOLD),
            )
    }

    pub fn body(background: Rgba) -> Div {
        super::column()
            .flex_1()
            .min_h_0()
            .rounded_bl(RADIUS_SHEET - BORDER)
            .rounded_br(RADIUS_SHEET - BORDER)
            .bg(background)
    }

    pub fn text_content(content: impl gpui::IntoElement) -> Div {
        // UniformList applies its own vertical padding twice during layout.
        super::column()
            .flex_1()
            .min_h_0()
            .py(SPACE_14)
            .child(content)
    }

    pub fn text_line(ui: Ui, text: impl Into<gpui::SharedString>, font: gpui::Font) -> Div {
        let font_size = ui.metrics.font(Text::Compact);
        let leading = font_size * 1.5;
        let text = text.into();
        let len = text.len();
        div()
            .h(leading)
            .px(SPACE_18)
            .text_size(font_size)
            .line_height(leading)
            .child(gpui::StyledText::new(text).with_runs(vec![gpui::TextRun {
                len,
                font,
                color: ui.palette.text.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }]))
    }
}

/// .fm-trash-bar and .fm-trash-actions, above the Trash's file table.
pub struct TrashBar;

impl TrashBar {
    pub fn layout() -> Div {
        row()
            .w_full()
            .flex_wrap()
            .gap(SPACE_8)
            .map(|mut bar| {
                bar.style().gap.width = Some(SPACE_16.into());
                bar
            })
            .px(SPACE_16)
            .pt(SPACE_10)
            .pb(SPACE_8)
    }

    pub fn actions() -> Div {
        row().flex_shrink_0().gap(SPACE_6)
    }

    pub fn note(ui: Ui, label: &'static str, wrap: bool) -> Div {
        let note = if wrap {
            ui.metrics
                .text(div(), Text::Compact)
                .whitespace_normal()
                .child(label)
        } else {
            ui.ellipsis(label, Text::Compact)
        };
        note.line_height(ui.metrics.font(Text::Compact) * 1.4)
            .min_w_0()
            .flex_auto()
            .flex_basis(TRASH_NOTE_BASIS)
            .text_color(ui.palette.subtle)
    }

    pub fn columns(width: Pixels) -> [Pixels; 4] {
        let inside = (width - SPACE_16 * 2.).max(Pixels::ZERO);
        if width <= TRASH_COMPACT_WIDTH {
            [
                inside - TRASH_COMPACT_DATE,
                Pixels::ZERO,
                TRASH_COMPACT_DATE,
                Pixels::ZERO,
            ]
        } else if width <= TRASH_NARROW_WIDTH {
            [
                inside - FILE_COMPACT_MODIFIED_COLUMN - FILE_TILE_ART_HEIGHT,
                Pixels::ZERO,
                FILE_COMPACT_MODIFIED_COLUMN,
                FILE_TILE_ART_HEIGHT,
            ]
        } else {
            let flexible = (inside - TRASH_DATE_COLUMN - TRASH_SIZE_COLUMN).max(Pixels::ZERO);
            [
                flexible * 0.52,
                flexible * 0.48,
                TRASH_DATE_COLUMN,
                TRASH_SIZE_COLUMN,
            ]
        }
    }
}

/// Extra space around the folder name in Info. At the smallest size the
/// icon sits on the title line so neither the text nor any control shrinks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FolderHeader {
    pub thumbnail: Option<Pixels>,
    pub summary_gap: Pixels,
    pub section_gap: Pixels,
}

impl FolderHeader {
    pub const FULL: Self = Self {
        thumbnail: Some(INFO_THUMBNAIL_FRAME),
        summary_gap: SPACE_16,
        section_gap: SPACE_20,
    };

    const INLINE: Self = Self {
        thumbnail: None,
        summary_gap: SPACE_8,
        section_gap: SPACE_12,
    };

    fn gaps(self, has_section: bool) -> Pixels {
        self.summary_gap
            + if has_section {
                self.section_gap
            } else {
                Pixels::ZERO
            }
    }

    /// Preserve the chosen density while three two-line switches fit under
    /// the heading. In shorter panes give up padding before reducing the
    /// number of visible suggestions. Labels keep their full line height.
    pub fn automation_row(viewport: Pixels, metrics: Metrics, count: usize) -> (Pixels, Pixels) {
        let line = metrics.line(Text::Body).ceil();
        let normal = metrics.info_row().ceil();
        let needed = metrics.automation_heading()
            + SPACE_4
            + BORDER
            + (line * 2. + SPACE_12).max(normal) * 3.
            + SPACE_12 * 2.;
        if count >= 3 && viewport > Pixels::ZERO && viewport < needed {
            (
                metrics.standard_button().max(line + SPACE_12).ceil(),
                SPACE_3,
            )
        } else {
            (normal, SPACE_6)
        }
    }

    /// Budget for a wrapped pair of actions and the full Automations heading.
    /// Only yield the extra vertical padding when the Info pane is very short.
    /// Use the viewport, independent of the current animation and thumbnail.
    pub fn tile_height(viewport: Pixels, metrics: Metrics, has_section: bool) -> Pixels {
        if !has_section || viewport <= Pixels::ZERO {
            return metrics.tile();
        }
        let header = SPACE_6
            + BORDER
            + metrics.line(Text::Title)
            + SPACE_3
            + metrics.line(Text::Compact)
            + Self::INLINE.gaps(true);
        let reserved = header + SPACE_8 + metrics.automation_heading() + SPACE_12;
        ((viewport - reserved) / 2.)
            .floor()
            .max(metrics.standard_button())
            .min(metrics.tile())
    }

    /// The page has already been laid out, including any wrapped labels.
    /// Remove exactly the space this layout contributed before choosing the
    /// next one. This keeps the result stable as suggestions arrive or leave.
    pub fn fit(self, viewport: Pixels, page: Pixels, has_section: bool) -> Self {
        if viewport <= Pixels::ZERO || page <= Pixels::ZERO {
            return self;
        }
        let extra = self.gaps(has_section) + self.thumbnail.map_or(Pixels::ZERO, |h| h + SPACE_8);
        let available = (viewport - (page - extra)).floor();
        let regular = available - Self::FULL.gaps(has_section) - SPACE_8;
        if regular >= INFO_FOLDER_MIN_FRAME {
            return Self {
                thumbnail: Some(regular.min(INFO_THUMBNAIL_FRAME)),
                ..Self::FULL
            };
        }
        let small = available - Self::INLINE.gaps(has_section) - SPACE_8;
        Self {
            thumbnail: (small >= SPACE_32).then_some(small.min(INFO_FOLDER_MIN_FRAME)),
            ..Self::INLINE
        }
    }
}

/// .fm-panel-scroll, .fm-info-header, and the selected item's .fm-hd.
pub struct ItemInfo;

impl ItemInfo {
    pub fn tab_trough(width: Pixels, fill: Rgba) -> Div {
        row()
            .relative()
            .w(width)
            .h(INFO_TABS_HEIGHT)
            .bg(fill)
            .rounded(SPACE_8)
            .p(SPACE_2)
    }

    pub fn tab_thumb(ui: Ui, width: Pixels, position: f32) -> Div {
        super::button::secondary_outline(
            ui,
            div()
                .absolute()
                .left(SPACE_2)
                .paint_transform(gpui::PaintTransform::new(
                    1.,
                    gpui::point(width * position, Pixels::ZERO),
                    gpui::point(0., 0.),
                ))
                .top(SPACE_2)
                .bottom(SPACE_2)
                .w(width)
                .rounded(RADIUS_COMPACT)
                .bg(ui.palette.control),
        )
    }

    pub fn scroll(id: impl Into<ElementId>, has_tabs: bool) -> Stateful<Div> {
        super::column()
            .id(id)
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            // .fm-panel-scroll.is-untabbed uses 16 px, including the body's 6 px.
            .when(!has_tabs, |info| info.pt(SPACE_16 - SPACE_6))
    }

    pub fn body() -> Div {
        super::column()
            .w_full()
            .px(SPACE_16)
            .pt(SPACE_6)
            .pb(SPACE_18)
    }

    /// The selected item uses .fm-sec spacing above its details and related files.
    pub fn entry_body() -> Div {
        Self::body().gap(SPACE_20)
    }

    pub fn header(preview: bool) -> Div {
        row()
            .w_full()
            .min_w_0()
            .when(preview, |header| header.flex_col())
            .when(!preview, |header| {
                header.px(SPACE_4).py(SPACE_10).gap(SPACE_12)
            })
    }

    pub fn thumbnail(artwork: impl gpui::IntoElement) -> Div {
        row()
            .w_full()
            .h(INFO_THUMBNAIL_FRAME)
            .justify_center()
            .child(artwork)
    }

    pub fn thumbnail_image(image: gpui::Img) -> Div {
        Self::thumbnail(
            image
                .w_full()
                .h(INFO_THUMBNAIL_HEIGHT)
                .object_fit(gpui::ObjectFit::Contain)
                .rounded(RADIUS_COMPACT),
        )
    }

    pub fn title(ui: Ui, label: impl Into<gpui::SharedString>, preview: bool) -> Div {
        ui.file_label(label, Text::Title, false)
            .w_full()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .when(preview, |title| title.mt(SPACE_8).text_center())
    }

    pub fn summary(ui: Ui, label: impl Into<gpui::SharedString>, preview: bool) -> Div {
        ui.ellipsis(label, Text::Compact)
            .w_full()
            .mt(SPACE_3)
            .text_color(ui.palette.muted)
            .when(preview, |text| text.text_center())
    }
}
