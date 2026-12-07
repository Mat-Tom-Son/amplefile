use super::{
    contract::{MAX_TEXT, Outcome, Passage, Report},
    ocr::Ocr,
};
use serde_json::json;
use std::io::Cursor;

pub fn picture(bytes: &[u8], tiff: bool, ocr: Option<&mut Ocr>) -> Result<Report, Outcome> {
    let ocr = ocr.ok_or(Outcome::Unavailable)?;
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| Outcome::Damaged)?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| {
        if matches!(e, image::ImageError::Limits(_)) {
            Outcome::TooLarge
        } else {
            Outcome::Damaged
        }
    })?;
    let scaled = if image.width().max(image.height()) > 2000 {
        image.thumbnail(2000, 2000)
    } else {
        image
    };
    let gray = scaled.to_luma8();
    let text = ocr
        .recognize(&gray, gray.width() as usize, gray.height() as usize)
        .ok_or(Outcome::Unavailable)?;
    let mut result = Report::outcome(Outcome::Read);
    // image decodes the first TIFF frame only. Mark conservatively until all IFDs are supported.
    result.truncated = tiff;
    if !text.trim().is_empty() {
        result.passages.push(Passage {
            text,
            location: if tiff {
                json!({"page":1})
            } else {
                json!({"part":1})
            },
        });
    }
    Ok(result)
}

fn recognize_page(
    pdf: &hayro::hayro_syntax::Pdf,
    i: usize,
    cache: &hayro::RenderCache,
    ocr: &mut Ocr,
) -> Option<String> {
    let page = pdf.pages().get(i)?;
    let (w, h) = page.render_dimensions();
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return None;
    }
    let scale = 2.5_f32.min(1999. / w.max(h));
    let settings = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: hayro::vello_cpu::color::palette::css::WHITE,
    };
    let pixmap = hayro::render(
        page,
        cache,
        &Default::default(),
        &Default::default(),
        &settings,
    );
    let gray: Vec<_> = pixmap
        .data_as_u8_slice()
        .chunks_exact(4)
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
    let mut result = Report::outcome(Outcome::Read);
    result.truncated = pages.len() > 500;
    let mut raster = None;
    let cache = hayro::RenderCache::new();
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
                    .and_then(|pdf| recognize_page(pdf, (n - 1) as usize, &cache, ocr))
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
    Ok(result)
}
