use super::{
    contract::{MAX_TEXT, Outcome, Passage, Report},
    ocr::Ocr,
};
use serde_json::json;
use std::io::Cursor;

#[path = "patterns.rs"]
mod patterns;

fn picture_text(bytes: &[u8], ocr: &mut Ocr) -> Result<String, Outcome> {
    let gray = image::DynamicImage::ImageRgb8(picture_pixels(bytes)?).into_luma8();
    ocr.recognize(&gray, gray.width() as usize, gray.height() as usize)
        .ok_or(Outcome::Unavailable)
}

pub fn picture_pixels(bytes: &[u8]) -> Result<image::RgbImage, Outcome> {
    let image = if bytes.get(4..8) == Some(b"ftyp") {
        image::DynamicImage::ImageLuma8(super::avif::read(bytes)?).into_rgb8()
    } else {
        let reader = || {
            image::ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .map_err(|_| Outcome::Damaged)
        };
        let (width, height) = reader()?.into_dimensions().map_err(|_| Outcome::Damaged)?;
        if u64::from(width) * u64::from(height) > u64::from(super::avif::PIXELS) {
            return Err(Outcome::Damaged);
        }
        let mut reader = reader()?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(128 * 1024 * 1024);
        limits.max_image_width = Some(32_000_000);
        limits.max_image_height = Some(32_000_000);
        reader.limits(limits);
        let rgba = reader.decode().map_err(|_| Outcome::Damaged)?.into_rgba8();
        image::RgbImage::from_fn(width, height, |x, y| {
            let [r, g, b, alpha] = rgba.get_pixel(x, y).0;
            let alpha = u32::from(alpha);
            image::Rgb(
                [r, g, b].map(|c| ((u32::from(c) * alpha + 255 * (255 - alpha)) / 255) as u8),
            )
        })
    };
    let (w, h) = image.dimensions();
    let scale = 1_f64
        .min(2048. / f64::from(w.max(h)))
        .min((4_000_000. / (f64::from(w) * f64::from(h))).sqrt());
    if scale >= 1. {
        return Ok(image);
    }
    Ok(image::imageops::resize(
        &image,
        (f64::from(w) * scale).floor().max(1.) as u32,
        (f64::from(h) * scale).floor().max(1.) as u32,
        image::imageops::FilterType::Triangle,
    ))
}
pub fn picture(bytes: &[u8], ocr: Option<&mut Ocr>) -> Result<Report, Outcome> {
    let ocr = ocr.ok_or(Outcome::Unavailable)?;
    let pixels = picture_pixels(bytes)?;
    let (w, h) = pixels.dimensions();
    let gray = image::DynamicImage::ImageRgb8(pixels).into_luma8();
    if patterns::bare_pattern(&gray, w as usize) {
        // No words to index. A second pass for labels would see the same bars.
        return Ok(Report::outcome(Outcome::Read));
    }
    let text = ocr
        .recognize_picture(&gray, w as usize, h as usize)
        .ok_or(Outcome::Damaged)?;
    let mut report = super::text_report::TextReport::default();
    // Page layout recognizes the invoice or caption as a line. Isolated
    // glyphs from scenery do not suppress the sparse-lettering pass.
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| line.chars().filter(|c| c.is_alphanumeric()).take(2).count() == 2)
    {
        report.push(line);
        report.push("\n");
    }
    let mut report = report.finish();
    report.try_labels = report.passages.is_empty() && w.max(h) >= 48;
    Ok(report)
}
/// Locate full-resolution image directories with the TIFF decoder. Each selected
/// IFD becomes the first image of the in-memory TIFF, so the normal decoder
/// handles its compression, bit depth, orientation and color representation.
pub fn tiff(
    mut bytes: Vec<u8>,
    start: u32,
    budget: usize,
    ocr: Option<&mut Ocr>,
) -> Result<Report, Outcome> {
    use tiff::{decoder::Decoder, tags::Tag};
    let ocr = ocr.ok_or(Outcome::Unavailable)?;
    let mut report = Report::outcome(Outcome::Read);
    let mut pages = vec![];
    {
        let mut decoder =
            Decoder::new(Cursor::new(bytes.as_slice())).map_err(|_| Outcome::Damaged)?;
        let mut page = 0u32;
        for scan in 0..4096 {
            let subtype = decoder
                .find_tag_unsigned::<u32>(Tag::NewSubfileType)
                .map_err(|_| Outcome::Damaged)?
                .unwrap_or(0);
            let legacy = decoder
                .find_tag_unsigned::<u32>(Tag::SubfileType)
                .map_err(|_| Outcome::Damaged)?;
            if subtype & 5 == 0 && legacy != Some(2) {
                page += 1;
                if page >= start {
                    if pages.len() >= budget {
                        report.truncated = true;
                        break;
                    }
                    if pages.len() >= 8 {
                        report.next_page = Some(page);
                        break;
                    }
                    pages.push((page, decoder.ifd_pointer().ok_or(Outcome::Damaged)?.0));
                }
            }
            if !decoder.more_images() {
                break;
            }
            if scan == 4095 {
                report.truncated = true;
                break;
            }
            decoder.next_image().map_err(|_| Outcome::Damaged)?;
        }
        if page == 0 {
            return Err(Outcome::Damaged);
        }
    }
    let le = bytes.get(..2) == Some(b"II");
    let magic: [u8; 2] = bytes
        .get(2..4)
        .and_then(|magic| magic.try_into().ok())
        .ok_or(Outcome::Damaged)?;
    let version = if le {
        u16::from_le_bytes(magic)
    } else {
        u16::from_be_bytes(magic)
    };
    let mut failures = 0;
    for (page, offset) in pages {
        match version {
            42 => {
                let off = u32::try_from(offset).map_err(|_| Outcome::Damaged)?;
                bytes
                    .get_mut(4..8)
                    .ok_or(Outcome::Damaged)?
                    .copy_from_slice(&if le {
                        off.to_le_bytes()
                    } else {
                        off.to_be_bytes()
                    });
            }
            43 => bytes
                .get_mut(8..16)
                .ok_or(Outcome::Damaged)?
                .copy_from_slice(&if le {
                    offset.to_le_bytes()
                } else {
                    offset.to_be_bytes()
                }),
            _ => return Err(Outcome::Damaged),
        }
        report.recognized += 1;
        match picture_text(&bytes, ocr) {
            Ok(text) if !text.trim().is_empty() => report.passages.push(Passage {
                text,
                location: json!({"page":page}),
            }),
            Ok(_) => {}
            Err(_) => {
                failures += 1;
                report.truncated = true;
            }
        }
    }
    if start == 1 && failures > 0 && failures == report.recognized && report.next_page.is_none() {
        return Err(Outcome::Damaged);
    }
    Ok(report)
}

fn recognize_page(pdf: &hayro::hayro_syntax::Pdf, i: usize, ocr: &mut Ocr) -> Option<String> {
    let page = pdf.pages().get(i)?;
    let (w, h) = page.render_dimensions();
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return None;
    }
    // OCRS pads or resizes detection to a fixed input size. Oversampling
    // the PDF raster also lengthens recognition work on wide scan lines.
    let scale = 2.5_f32.min(1024. / w.max(h));
    let settings = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
    };
    let pixmap = hayro::render(
        page,
        &hayro::RenderCache::new(),
        &Default::default(),
        &Default::default(),
        &settings,
    );
    let gray: Vec<_> = pixmap
        .data_as_u8_slice()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| ((77 * u32::from(p[0]) + 150 * u32::from(p[1]) + 29 * u32::from(p[2])) >> 8) as u8)
        .collect();
    ocr.recognize(&gray, pixmap.width() as usize, pixmap.height() as usize)
}

pub fn pdf(
    bytes: Vec<u8>,
    start: u32,
    pictures: bool,
    budget: usize,
    mut ocr: Option<&mut Ocr>,
) -> Result<Report, Outcome> {
    let mut doc = lopdf::Document::load_mem(&bytes).map_err(|_| Outcome::Damaged)?;
    if doc.is_encrypted() && doc.decrypt("").is_err() {
        return Err(Outcome::Locked);
    }
    let pages = doc.get_pages();
    if pages.is_empty() || start == 0 {
        return Err(Outcome::Damaged);
    }
    let end = (pages.len() as u32).min(500);
    if start > end {
        return Err(Outcome::Damaged);
    }
    let mut result = Report::outcome(Outcome::Read);
    let mut missing_ocr = false;
    result.truncated = pages.len() > 500;
    let mut raster = None;
    let mut bytes = Some(bytes);
    let mut characters = 0;
    for (&n, &id) in pages.range(start..=end) {
        let mut text = String::new();
        let extracted = pdf_extract::output_doc_page(
            &doc,
            &mut pdf_extract::PlainTextOutput::new(&mut text),
            n,
        )
        .is_ok();
        if !extracted {
            result.truncated = true
        }
        if pictures
            && (text.trim().is_empty() || doc.get_page_images(id).is_ok_and(|i| !i.is_empty()))
        {
            if result.recognized >= budget {
                result.truncated = true
            } else if result.recognized >= 8 {
                result.next_page = Some(n);
                break;
            } else if let Some(ocr) = ocr.as_deref_mut() {
                if let Some(bytes) = bytes.take() {
                    raster = hayro::hayro_syntax::Pdf::new(bytes).ok();
                }
                result.recognized += 1;
                match raster
                    .as_ref()
                    .and_then(|pdf| recognize_page(pdf, (n - 1) as usize, ocr))
                {
                    Some(extra) => {
                        let unique: Vec<_> = extra
                            .lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty() && !text.contains(line))
                            .collect();
                        if !unique.is_empty() {
                            text.push('\n');
                            text.push_str(&unique.join("\n"));
                        }
                    }
                    None => result.truncated = true,
                }
            } else {
                missing_ocr = true;
                result.truncated = true;
            }
        }
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let remain = MAX_TEXT - characters;
        let mut take = text.len().min(remain);
        while !text.is_char_boundary(take) {
            take -= 1
        }
        if take > 0 {
            result.passages.push(Passage {
                text: text[..take].into(),
                location: json!({"page":n}),
            });
        }
        characters += take;
        if take < text.len() {
            result.truncated = true;
            break;
        }
    }
    if missing_ocr && result.passages.is_empty() {
        return Err(Outcome::Unavailable);
    }
    Ok(result)
}
