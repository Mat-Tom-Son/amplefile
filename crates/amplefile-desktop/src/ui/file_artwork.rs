//! File artwork from .fm-ic in the released file window.

use super::tokens::BORDER;
use gpui::{
    Bounds, Div, FontWeight, Pixels, Rgba, SharedString, black, canvas, div, fill, point,
    prelude::*, rgb, size, white,
};
use std::path::Path;

#[derive(Clone, Debug)]
pub enum FileArtwork {
    Document { tag: u32, label: SharedString },
    Image,
    Media,
    Package,
}

impl FileArtwork {
    pub fn from_path(path: &Path) -> Self {
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        let extension = extension.to_ascii_uppercase();
        let (tag, label) = match extension.as_str() {
            "PNG" | "JPG" | "JPEG" | "GIF" | "HEIC" | "WEBP" | "SVG" | "TIFF" | "BMP" => {
                return Self::Image;
            }
            "MP4" | "MOV" | "M4V" | "MP3" | "M4A" | "WAV" | "AIFF" => return Self::Media,
            "ZIP" | "GZ" | "TAR" | "DMG" | "PKG" => return Self::Package,
            "PDF" => (0xde4339, "PDF"),
            "DOC" | "DOCX" | "PAGES" | "RTF" | "RTFD" => (0x2f6ddb, extension.as_str()),
            "XLS" | "XLSX" | "CSV" | "TSV" => (0x1e8a4c, extension.as_str()),
            "NUMBERS" => (0x1e8a4c, "NUM"),
            "PPT" | "PPTX" | "KEY" => (0xd9622a, extension.as_str()),
            "HTML" | "HTM" => (0xc2410c, "HTML"),
            "CSS" => (0xc2410c, "CSS"),
            "JSON" | "YAML" | "XML" => (0x0f766e, extension.as_str()),
            "YML" => (0x0f766e, "YAML"),
            "SQLITE" | "DB" => (0x0f766e, "DB"),
            "JS" | "MJS" | "CJS" => (0x6b57c9, "JS"),
            "JSX" | "TS" | "TSX" | "PY" | "RB" | "GO" | "RS" | "SWIFT" | "JAVA" | "C" | "H"
            | "SH" => (0x6b57c9, extension.as_str()),
            "CPP" => (0x6b57c9, "C++"),
            "MARKDOWN" => (0x77777f, "MD"),
            ext if ext.chars().count() <= 5 => (0x77777f, ext),
            _ => (0x77777f, ""),
        };
        Self::Document {
            tag,
            label: label.to_owned().into(),
        }
    }

    pub fn render(&self, em: Pixels, show_label: bool) -> Div {
        match self {
            Self::Document { tag, label } => Self::document(em, *tag, label, show_label),
            Self::Image => Self::image(em, rgb(0x7fb3e0)),
            Self::Media => Self::image(em, rgb(0xa98bd8)),
            Self::Package => div()
                .relative()
                .w(em * 0.98)
                .h(em * 0.78)
                .flex_shrink_0()
                .rounded(em * 0.09)
                .border((em * 0.04).max(BORDER))
                .border_color(black().opacity(0.14))
                .bg(rgb(0xd8c29a))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(em * 0.4)
                        .w(em * 0.14)
                        .h(em * 0.36)
                        .bg(rgb(0xbd9d61)),
                ),
        }
    }

    /// .fm-ic-folder and its tab and highlighted front edge.
    pub fn folder(em: Pixels, tab: Rgba, front: Rgba) -> Div {
        div()
            .relative()
            .w(em * 1.16)
            .h(em * 0.94)
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(em * 0.44)
                    .h(em * 0.16)
                    .rounded(em * 0.07)
                    .bg(tab),
            )
            .child(
                div()
                    .absolute()
                    .top(em * 0.1)
                    .left_0()
                    .w_full()
                    .h(em * 0.84)
                    .rounded(em * 0.08)
                    .bg(tab),
            )
            .child(
                div()
                    .absolute()
                    .top(em * 0.23)
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(em * 0.08)
                    .border_t(em * 0.03)
                    .border_color(white().opacity(0.35))
                    .bg(front),
            )
    }

    fn document(em: Pixels, tag: u32, label: &SharedString, show_label: bool) -> Div {
        let text_size = em * 0.15;
        let rules = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                for index in 0..5 {
                    let origin = bounds.origin + point(em * 0.13, em * (0.16 + 0.1 * index as f32));
                    window.paint_quad(fill(
                        Bounds::new(origin, size(em * 0.48, em * 0.03)),
                        rgb(0xdadae0),
                    ));
                }
            },
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .w(em * 0.76)
            .h(em * 0.98)
            .flex_shrink_0()
            .rounded(em * 0.07)
            .border((em * 0.045).max(BORDER))
            .border_color(rgb(0xc4c4cb))
            .bg(white())
            .child(rules)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(em * 0.12)
                    .h(em * 0.21)
                    .bg(rgb(tag))
                    .overflow_hidden()
                    .when(show_label, |band| {
                        band.text_center()
                            .font_weight(FontWeight::BOLD)
                            .text_size(text_size)
                            .line_height(em * 0.21)
                            .text_color(white())
                            .child(label.clone())
                    }),
            )
    }

    fn image(em: Pixels, tint: Rgba) -> Div {
        div()
            .relative()
            .w(em * 1.1)
            .h(em * 0.84)
            .flex_shrink_0()
            .overflow_hidden()
            .rounded(em * 0.07)
            .bg(tint)
            .border((em * 0.04).max(BORDER))
            .border_color(black().opacity(0.14))
            .child(
                div()
                    .absolute()
                    .right(em * 0.25)
                    .bottom(-em * 0.32)
                    .left(-em * 0.15)
                    .h(em * 0.62)
                    .rounded_full()
                    .bg(white().opacity(0.4)),
            )
            .child(
                div()
                    .absolute()
                    .top(em * 0.13)
                    .right(em * 0.17)
                    .size(em * 0.17)
                    .rounded_full()
                    .bg(white().opacity(0.82)),
            )
    }
}
