use ocrs::{ImageSource, OcrEngine, OcrEngineParams};
use rten::Model;
use rten_imageproc::{RectF, RotatedRect};
use std::cell::OnceCell;

#[derive(Default)]
pub struct Ocr(OnceCell<Option<OcrEngine>>);

fn load() -> Option<OcrEngine> {
    let detection_model = Model::load_static_slice(include_bytes!(concat!(
        env!("AMPLEFILE_VERIFIED_READER_MODELS"),
        "/text-detection-ssfbcj81.onnx"
    )))
    .ok()?;
    let recognition_model = Model::load_static_slice(include_bytes!(concat!(
        env!("AMPLEFILE_VERIFIED_READER_MODELS"),
        "/text-rec-checkpoint-s52qdbqt.onnx"
    )))
    .ok()?;
    let params = OcrEngineParams {
        detection_model: Some(detection_model),
        recognition_model: Some(recognition_model),
        ..Default::default()
    };
    OcrEngine::new(params).ok()
}

impl Ocr {
    pub fn recognize(&self, pixels: &[u8], w: usize, h: usize) -> Option<String> {
        self.recognize_text(pixels, w, h, false)
    }

    pub fn recognize_picture(&self, pixels: &[u8], w: usize, h: usize) -> Option<String> {
        self.recognize_text(pixels, w, h, true)
    }

    fn recognize_text(
        &self,
        pixels: &[u8],
        w: usize,
        h: usize,
        horizontal: bool,
    ) -> Option<String> {
        if w == 0 || h == 0 || w.checked_mul(h)? != pixels.len() || pixels.len() > 4_000_000 {
            return None;
        }
        // The models are embedded. Build the graphs only when this request
        // needs OCR, once for all its pages, inside the reader sandbox.
        let engine = self.0.get_or_init(load).as_ref()?;
        let image = ImageSource::from_bytes(pixels, (w as u32, h as u32)).ok()?;
        let input = engine.prepare_input(image).ok()?;
        if !horizontal {
            return engine.get_text(&input).ok();
        }
        if let Some(line) = printed_line(pixels, w, h)
            && let Ok(lines) = engine.recognize_text(&input, &[vec![line]])
            && let Some(line) = lines.into_iter().next().flatten()
        {
            let line = line.to_string();
            if line
                .split(|c: char| !c.is_alphanumeric())
                .any(|word| word.chars().take(3).count() == 3)
            {
                return Some(line);
            }
        }
        let mut words = engine.detect_words(&input).ok()?;
        words.retain(|rect| {
            let long_axis = if rect.width() >= rect.height() {
                rect.up_axis().perpendicular()
            } else {
                rect.up_axis()
            };
            long_axis.y.abs() <= 0.4
                || rect.width().max(rect.height()) < 1.4 * rect.width().min(rect.height())
        });
        let lines = engine.find_text_lines(&input, &words);
        Some(
            engine
                .recognize_text(&input, &lines)
                .ok()?
                .into_iter()
                .flatten()
                .map(|line| line.to_string())
                .collect::<Vec<_>>()
                .join("\n"),
        )
    }
}

// A single line of dark print on white needs no word-detection network.
// Keep the shortcut to short strips with a white margin and a single band
// of ink. Photos and ambiguous layouts use the usual OCRS detector.
fn printed_line(pixels: &[u8], w: usize, h: usize) -> Option<RotatedRect> {
    if h < 24 || w < 4 * h {
        return None;
    }
    let rows = pixels.chunks_exact(w);
    let white = |value: u8| value >= 240;
    if !pixels[..w]
        .iter()
        .chain(&pixels[pixels.len() - w..])
        .copied()
        .all(white)
        || !rows.clone().all(|row| white(row[0]) && white(row[w - 1]))
    {
        return None;
    }
    let (mut left, mut top, mut right, mut bottom, mut light) = (w, h, 0, 0, 0);
    for (y, row) in rows.enumerate() {
        let first = row.iter().position(|&value| value < 128);
        if let Some(first) = first {
            if bottom != 0 && y - bottom > 2 {
                return None;
            }
            left = left.min(first);
            top = top.min(y);
            right = right.max(row.iter().rposition(|&value| value < 128)? + 1);
            bottom = y + 1;
        }
        light += row.iter().filter(|&&value| white(value)).count();
    }
    let width = right.checked_sub(left)?;
    let height = bottom.checked_sub(top)?;
    if height < 12 || !(4 * height..=24 * height).contains(&width) || light * 5 < pixels.len() * 4 {
        return None;
    }
    Some(RotatedRect::from_rect(RectF::from_tlbr(
        top.saturating_sub(3) as f32,
        left.saturating_sub(3) as f32,
        (bottom + 3).min(h) as f32,
        (right + 3).min(w) as f32,
    )))
}
