//! PDF Preview, Info and icon thumbnails use the same bounded renderer.
mod viewport;
mod worker;

use super::{File, invalid, io};
use gpui::RenderImage;
use image::{Frame, ImageEncoder, RgbaImage, codecs::png::PngEncoder};
use std::sync::Arc;
pub(super) use worker::Cancellation;
use worker::{MAX_SIDE, Worker};

pub(super) use viewport::{Layout, PdfPreview};
pub(crate) use worker::{ARGUMENT as RENDER_ARGUMENT, run as run_render_worker};

pub(super) struct Document {
    file: File,
    worker: Worker,
    ratios: Vec<f32>,
}

impl Document {
    pub(super) fn open(file: File, cancel: &Cancellation) -> io::Result<Self> {
        let (worker, ratios) = Worker::open(&file, cancel)?;
        Ok(Self {
            file,
            worker,
            ratios,
        })
    }
}

fn render_image(mut rgba: RgbaImage) -> Arc<RenderImage> {
    // GPUI's atlas accepts BGRA.
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([Frame::new(rgba)]))
}

pub(super) fn thumbnail(file: File, side: u32) -> io::Result<Vec<u8>> {
    let cancel = Cancellation::default();
    let rgba = Worker::thumbnail(&file, side.clamp(1, u32::from(MAX_SIDE)) as u16, &cancel)?;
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
