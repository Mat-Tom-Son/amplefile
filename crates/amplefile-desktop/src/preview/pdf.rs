//! PDF pages are parsed and rasterized on background workers. The list keeps
//! only a small window of page bitmaps, including their GPU atlas entries.
use super::*;
use gpui::{ListAlignment, ListState, RenderImage, list};
use hayro::{PixmapSettings, RenderCache, hayro_syntax::Pdf};
use image::{Frame, ImageEncoder, RgbaImage, codecs::png::PngEncoder};
use std::collections::VecDeque;

const FILE_LIMIT: u64 = 200 * 1024 * 1024;
const PAGE_SIDE: u32 = 1200;
const CACHED_PAGES: usize = 12;

pub(super) struct Document {
    pdf: Pdf,
    ratios: Vec<f32>,
}

impl Document {
    pub(super) fn open(file: File) -> io::Result<Self> {
        if file.metadata()?.len() > FILE_LIMIT {
            return Err(invalid("This PDF is too large to preview."));
        }
        let mut bytes = Vec::new();
        file.take(FILE_LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > FILE_LIMIT {
            return Err(invalid("This PDF is too large to preview."));
        }
        let pdf = std::panic::catch_unwind(|| Pdf::new(bytes))
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| invalid("This PDF could not be displayed."))?;
        let ratios = pdf
            .pages()
            .iter()
            .map(|page| {
                let (w, h) = page.render_dimensions();
                if w.is_finite() && w > 0. && h.is_finite() && h > 0. {
                    (h / w).clamp(0.05, 20.)
                } else {
                    1.
                }
            })
            .collect::<Vec<_>>();
        if ratios.is_empty() {
            return Err(invalid("This PDF has no pages to display."));
        }
        Ok(Self { pdf, ratios })
    }

    fn raster(&self, index: usize, side: u32) -> io::Result<RgbaImage> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.raster_page(index, side)
        }))
        .unwrap_or_else(|_| Err(invalid("This PDF page could not be displayed.")))
    }

    fn raster_page(&self, index: usize, side: u32) -> io::Result<RgbaImage> {
        let page = &self.pdf.pages()[index];
        let (width, height) = page.render_dimensions();
        if !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0. {
            return Err(invalid("This PDF page has an invalid size."));
        }
        let scale = side as f32 / width.max(height);
        let settings = PixmapSettings {
            x_scale: scale.max(1. / width),
            y_scale: scale.max(1. / height),
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        };
        // A fresh interpreter cache bounds retained fonts, outlines and glyphs
        // while scrolling through documents with many distinct page resources.
        let pixmap = hayro::render(
            page,
            &RenderCache::new(),
            &Default::default(),
            &Default::default(),
            &settings,
        );
        RgbaImage::from_raw(
            u32::from(pixmap.width()),
            u32::from(pixmap.height()),
            pixmap.data_as_u8_slice().to_vec(),
        )
        .ok_or_else(|| invalid("This PDF page could not be displayed."))
    }
}

fn render_page(document: &Document, index: usize) -> io::Result<Arc<RenderImage>> {
    let mut rgba = document.raster(index, PAGE_SIDE)?;
    // GPUI's atlas accepts BGRA.
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new([Frame::new(rgba)])))
}

pub(super) fn thumbnail(file: File, side: u32) -> io::Result<Vec<u8>> {
    let rgba = Document::open(file)?.raster(0, side)?;
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(
            &rgba,
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(invalid)?;
    Ok(bytes)
}

pub(super) struct PdfPreview {
    document: Arc<Document>,
    pages: VecDeque<(usize, Option<Arc<RenderImage>>)>,
    list: ListState,
    rendering: bool,
    width: gpui::Pixels,
}

impl PdfPreview {
    pub(super) fn new(document: Document, cx: &mut Context<Self>) -> Self {
        cx.on_release(|view, cx| {
            for (_, page) in view.pages.drain(..) {
                if let Some(page) = page {
                    cx.drop_image(page, None);
                }
            }
        })
        .detach();
        Self {
            list: ListState::new(document.ratios.len(), ListAlignment::Top, px(40.)),
            document: Arc::new(document),
            pages: VecDeque::with_capacity(CACHED_PAGES),
            rendering: false,
            width: px(0.),
        }
    }

    fn load_page(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.rendering {
            return;
        }
        self.rendering = true;
        let document = self.document.clone();
        let render = cx.background_executor().spawn(async move {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render_page(&document, index)
            }))
            .ok()
            .and_then(Result::ok)
        });
        cx.spawn(async move |view, cx| {
            let page = render.await;
            let _ = view.update(cx, |view, cx| {
                view.rendering = false;
                if view.pages.len() == CACHED_PAGES
                    && let Some((_, Some(evicted))) = view.pages.pop_front()
                {
                    cx.drop_image(evicted, None);
                }
                view.pages.push_back((index, page));
                cx.notify();
            });
        })
        .detach();
    }

    fn row(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) -> Div {
        let ratio = self.document.ratios[index];
        let width = self.width.min(px(1060.) / ratio);
        let height = width * ratio;
        let mut page = div()
            .w(width)
            .h(height)
            .bg(gpui::white())
            .text_color(gpui::black())
            .flex()
            .items_center()
            .justify_center();
        if let Some(slot) = self.pages.iter().position(|(i, _)| *i == index)
            && let Some(entry) = self.pages.remove(slot)
        {
            page = match &entry.1 {
                Some(image) => page.child(img(image.clone()).size_full()),
                None => page.child("This PDF page could not be displayed."),
            };
            self.pages.push_back(entry);
        } else {
            self.load_page(index, cx);
        }
        let min_row = window.viewport_size().height / (CACHED_PAGES - 3) as f32;
        div()
            .w_full()
            .h((height + px(12.)).max(min_row))
            .flex()
            .items_center()
            .justify_center()
            .child(page)
    }
}

impl Render for PdfPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = (window.viewport_size().width - px(134.)).clamp(px(100.), px(760.));
        if self.width != width {
            let top = self.list.logical_scroll_top();
            self.list.reset(self.document.ratios.len());
            self.list.scroll_to(top);
            self.width = width;
        }
        list(
            self.list.clone(),
            cx.processor(|view, index, window, cx| view.row(index, window, cx).into_any_element()),
        )
        .flex_1()
        .min_h_0()
        .w_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};

    #[test]
    fn preview_and_thumbnail_render_color_and_distinct_pages() -> io::Result<()> {
        let mut file = tempfile::tempfile()?;
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Contents 5 0 R >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 6 0 R >>",
            "<< /Length 26 >>\nstream\n1 0 0 rg 0 0 100 200 re f\nendstream",
            "<< /Length 26 >>\nstream\n0 1 0 rg 0 0 200 100 re f\nendstream",
        ];
        writeln!(file, "%PDF-1.4")?;
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(file.stream_position()?);
            writeln!(file, "{} 0 obj\n{object}\nendobj", i + 1)?;
        }
        let xref = file.stream_position()?;
        writeln!(file, "xref\n0 7\n0000000000 65535 f ")?;
        for offset in offsets {
            writeln!(file, "{offset:010} 00000 n ")?;
        }
        writeln!(
            file,
            "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
        )?;
        file.rewind()?;
        let document = Document::open(file.try_clone()?)?;
        assert_eq!(document.ratios, [2., 0.5]);
        let first = render_page(&document, 0)?;
        let second = render_page(&document, 1)?;
        assert_eq!(&first.as_bytes(0).expect("page")[..4], &[0, 0, 255, 255]);
        assert_eq!(&second.as_bytes(0).expect("page")[..4], &[0, 255, 0, 255]);
        file.rewind()?;
        let preview = thumbnail(file, 160)?;
        let decoded = image::load_from_memory(&preview)
            .map_err(invalid)?
            .into_rgba8();
        assert_eq!(decoded.dimensions(), (80, 160));
        assert_eq!(decoded.get_pixel(40, 80).0, [255, 0, 0, 255]);
        Ok(())
    }
}
