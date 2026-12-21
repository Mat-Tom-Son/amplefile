use ocrs::{ImageSource, OcrEngine, OcrEngineParams, OcrInput};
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
        if let Some(ink) = paper_contrast(pixels, w, h) {
            if let Some(bands) = printed_lines(pixels, w, h, ink) {
                if let Some(text) = read_print(engine, &input, &bands, w, h) {
                    return Some(text);
                }
            } else if let Some(text) = sideways_print(engine, pixels, w, h, ink) {
                return Some(text);
            }
        }
        if !horizontal {
            return engine.get_text(&input).ok();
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

// The detector can split large print into unrelated glyphs. When the page
// has a flat background and clearly separated rows, read them in order.
// If any row is ambiguous, use normal layout detection for the whole page.
fn read_print(
    engine: &OcrEngine,
    input: &OcrInput,
    bands: &[InkBand],
    w: usize,
    h: usize,
) -> Option<String> {
    let regions: Vec<_> = bands.iter().map(|band| vec![band.rect(w, h)]).collect();
    let lines = engine.recognize_text(input, &regions).ok()?;
    if lines.len() != bands.len() {
        return None;
    }
    let mut text = Vec::with_capacity(lines.len());
    for line in lines {
        let line = line?.to_string();
        // Do not take a few stray punctuation marks as evidence of text.
        line.chars().filter(|c| c.is_alphanumeric()).nth(2)?;
        text.push(line);
    }
    Some(text.join("\n"))
}

// Accept a sideways label only when its rows have one clearly aligned
// margin. Centered text, single lines and mixed layouts need the detector.
fn sideways_print(
    engine: &OcrEngine,
    pixels: &[u8],
    w: usize,
    h: usize,
    ink: Ink,
) -> Option<String> {
    if w >= h {
        return None;
    }
    let source = image::ImageBuffer::<image::Luma<u8>, _>::from_raw(w as u32, h as u32, pixels)?;
    let mut page = image::imageops::rotate90(&source);
    let mut rows = printed_lines(&page, h, w, ink)?;
    let first = rows.first()?;
    let tolerance = (first.bottom - first.top) / 2;
    let left = rows
        .iter()
        .all(|row| row.left.abs_diff(first.left) <= tolerance);
    let right = rows
        .iter()
        .all(|row| row.right.abs_diff(first.right) <= tolerance);
    if left == right {
        return None;
    }
    if right {
        image::imageops::rotate180_in_place(&mut page);
        rows = printed_lines(&page, h, w, ink)?;
    }
    let image = ImageSource::from_bytes(&page, (h as u32, w as u32)).ok()?;
    read_print(engine, &engine.prepare_input(image).ok()?, &rows, h, w)
}

#[derive(Clone, Copy)]
struct Ink {
    paper: u8,
    threshold: u8,
}

fn paper_contrast(pixels: &[u8], w: usize, h: usize) -> Option<Ink> {
    if h < 24 || w < 24 {
        return None;
    }
    let mut levels = [0usize; 256];
    for &value in pixels {
        levels[usize::from(value)] += 1;
    }
    let paper = levels.iter().enumerate().max_by_key(|(_, n)| *n)?.0 as u8;
    let mut contrast = 0;
    let mut background = 0;
    for (shade, &count) in levels.iter().enumerate() {
        let distance = paper.abs_diff(shade as u8);
        if distance <= 16 {
            background += count;
        } else if count != 0 {
            contrast = contrast.max(distance);
        }
    }
    if contrast < 50 || background * 5 < pixels.len() * 4 {
        return None;
    }
    Some(Ink {
        paper,
        threshold: contrast / 2,
    })
}

fn printed_lines(pixels: &[u8], w: usize, h: usize, ink: Ink) -> Option<Vec<InkBand>> {
    let ink = |&value: &u8| ink.paper.abs_diff(value) >= ink.threshold;
    let mut lines = Vec::new();
    let mut band: Option<InkBand> = None;
    for (y, row) in pixels.chunks_exact(w).enumerate() {
        let Some(first) = row.iter().position(ink) else {
            continue;
        };
        let right = row.iter().rposition(ink)? + 1;
        // A solid horizontal rule is whitespace between rows.
        if right - first > w / 2 && row[first..right].iter().all(ink) {
            continue;
        }
        if first == 0 || right == w || y == 0 || y + 1 == h {
            return None;
        }
        // Allow small breaks inside glyphs, but never bridge adjacent lines.
        if let Some(current) = &band
            && y - current.bottom > 2
        {
            lines.push(band.take()?);
        }
        let current = band.get_or_insert(InkBand {
            top: y,
            bottom: y,
            left: w,
            right: 0,
        });
        current.left = current.left.min(first);
        current.right = current.right.max(right);
        current.bottom = y + 1;
    }
    lines.push(band?);
    lines
        .iter()
        .all(|line| line.has_glyphs(pixels, w, ink))
        .then_some(lines)
}

struct InkBand {
    top: usize,
    bottom: usize,
    left: usize,
    right: usize,
}

impl InkBand {
    fn has_glyphs(&self, pixels: &[u8], w: usize, ink: impl Fn(&u8) -> bool) -> bool {
        let height = self.bottom - self.top;
        if height < 8 || !(2 * height..=56 * height).contains(&(self.right - self.left)) {
            return false;
        }
        // A solid stroke, a graph or a regular dotted rule can have the
        // proportions of a line. The amount of ink in distinct glyphs varies
        // even in a monospaced font, where their widths can be identical.
        let mut smallest = usize::MAX;
        let mut largest = 0;
        let mut area = 0usize;
        let columns = (self.left..self.right).map(|x| {
            (self.top..self.bottom)
                .filter(|&y| ink(&pixels[y * w + x]))
                .count()
        });
        for count in columns.chain(std::iter::once(0)) {
            if count != 0 {
                area += count;
            } else if area != 0 {
                smallest = smallest.min(area);
                largest = largest.max(area);
                if largest - smallest > height / 2 {
                    return true;
                }
                area = 0;
            }
        }
        false
    }

    fn rect(&self, w: usize, h: usize) -> RotatedRect {
        RotatedRect::from_rect(RectF::from_tlbr(
            self.top.saturating_sub(3) as f32,
            self.left.saturating_sub(3) as f32,
            (self.bottom + 3).min(h) as f32,
            (self.right + 3).min(w) as f32,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{InkBand, paper_contrast};

    fn printed_lines(pixels: &[u8], w: usize, h: usize) -> Option<Vec<InkBand>> {
        super::printed_lines(pixels, w, h, paper_contrast(pixels, w, h)?)
    }

    #[test]
    fn only_well_separated_print_uses_the_line_shortcut() {
        let (w, h) = (260, 96);
        let mut pixels = vec![255; w * h];
        assert!(printed_lines(&pixels, w, h).is_none());
        for top in [16, 58] {
            for y in top..top + 20 {
                if y != top + 3 {
                    for (left, right) in [(12, 24), (31, 48), (64, 76), (89, 108)] {
                        pixels[y * w + left..y * w + right].fill(0);
                    }
                }
            }
        }
        let lines = printed_lines(&pixels, w, h).unwrap();
        assert_eq!(lines.len(), 2);
        assert!(
            lines
                .iter()
                .all(|line| line.left == 12 && line.right == 108)
        );

        let mut margin = pixels.clone();
        margin[w * 22] = 60;
        assert!(printed_lines(&margin, w, h).is_none());

        // An extra mark that cannot be a line makes the whole page ambiguous.
        pixels[w * 48 + 12] = 64;
        assert!(printed_lines(&pixels, w, h).is_none());
    }

    #[test]
    fn solid_bars_and_repeating_marks_use_the_layout_detector() {
        let (w, h) = (260, 96);
        for span in [96, 14] {
            let mut pixels = vec![245; w * h];
            for row in pixels.chunks_exact_mut(w).skip(18).take(24) {
                for x in (18..138).step_by(span + 8) {
                    row[x..x + span].fill(32);
                }
            }
            assert!(printed_lines(&pixels, w, h).is_none());
        }
    }

    #[test]
    fn fixed_width_letters_can_have_different_strokes() {
        let (w, h) = (260, 96);
        let mut pixels = vec![255; w * h];
        for (i, row) in pixels.chunks_exact_mut(w).skip(20).take(24).enumerate() {
            for (x, stroke) in [(24, 3), (54, 6), (84, 4)] {
                row[x..x + if i < 3 { 16 } else { stroke }].fill(0);
            }
        }
        assert_eq!(printed_lines(&pixels, w, h).unwrap().len(), 1);
    }
}
