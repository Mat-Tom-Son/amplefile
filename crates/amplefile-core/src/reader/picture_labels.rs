//! Sparse lettering on photographs. PP-OCR detects regions in the whole
//! picture first, then in overlapping quarter-turn crops when necessary.
use super::{
    contract::{Outcome, Report},
    text_report::TextReport,
};
use image::{GenericImageView, Rgb, RgbImage, imageops};
use rten::Model;
use rten_imageproc::{RetrievalMode, RotatedRect, find_contours, min_area_rect};
use rten_tensor::{AsView, Layout, NdTensor, Tensor};
use std::collections::HashSet;

const MAX_REGIONS: usize = 96;
// PaddleOCR's en_dict.txt, in output-class order after the CTC blank.
const ALPHABET: &[u8] = b"0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~!\"#$%&'()*+,-./ ";

pub struct Labels {
    detector: Model,
    recognizer: Model,
}

impl Labels {
    pub fn open() -> Option<Self> {
        Some(Self {
            detector: Model::load_static_slice(include_bytes!(concat!(
                env!("AMPLEFILE_VERIFIED_READER_MODELS"),
                "/ch_PP-OCRv4_det_infer.onnx"
            )))
            .ok()?,
            recognizer: Model::load_static_slice(include_bytes!(concat!(
                env!("AMPLEFILE_VERIFIED_READER_MODELS"),
                "/en_PP-OCRv4_rec.onnx"
            )))
            .ok()?,
        })
    }

    pub fn read(&self, source: &RgbImage) -> Result<Report, Outcome> {
        let (w, h) = source.dimensions();
        let scale = 3_f32.min(1200. / w.max(h) as f32);
        let width = (w as f32 * scale).round().max(1.) as u32;
        let height = (h as f32 * scale).round().max(1.) as u32;
        let (mut lines, mut truncated) = self.regions(source, width, height, false)?;
        if !lines.iter().any(|line| has_word(line, 3)) && w.min(h) >= 120 {
            let crop_width = width.min(624);
            let crop_height = height.min(624);
            let right = width - crop_width;
            let bottom = height - crop_height;
            let mut seen = lines.iter().cloned().collect::<HashSet<_>>();
            for y in std::iter::once(0).chain((bottom != 0).then_some(bottom)) {
                for x in std::iter::once(0).chain((right != 0).then_some(right)) {
                    // Crop the original directly and resize to inference size
                    // once, as the release does when drawing into its canvas.
                    let left = x * w / width;
                    let top = y * h / height;
                    let end_x = ((x + crop_width) * w).div_ceil(width);
                    let end_y = ((y + crop_height) * h).div_ceil(height);
                    let crop = imageops::crop_imm(source, left, top, end_x - left, end_y - top);
                    let (extra, partial) = self.regions(&*crop, crop_width, crop_height, true)?;
                    truncated |= partial;
                    lines.extend(extra.into_iter().filter(|line| seen.insert(line.clone())));
                }
            }
        }
        let mut text = TextReport::default();
        text.push(&lines.join("\n"));
        let mut report = text.finish();
        report.truncated |= truncated;
        Ok(report)
    }

    fn regions(
        &self,
        image: &impl GenericImageView<Pixel = Rgb<u8>>,
        w: u32,
        h: u32,
        rotated: bool,
    ) -> Result<(Vec<String>, bool), Outcome> {
        let scale = 1_f32.min((400_000. / (w as f32 * h as f32)).sqrt());
        let bound = |n: u32| ((n as f32 * scale / 32.).round().max(1.) as u32) * 32;
        let (mut width, mut height) = (bound(w), bound(h));
        // Keep the inference tensor within the same pixel budget after
        // snapping both dimensions to the detector's stride.
        while width * height > 400_000 {
            if width >= height {
                width -= 32;
            } else {
                height -= 32;
            }
        }
        let image = imageops::resize(image, width, height, imageops::FilterType::Triangle);
        let image = if rotated {
            imageops::rotate90(&image)
        } else {
            image
        };
        let input = tensor(&image, [0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);
        let mask = self
            .detector
            .run_one(input.into(), None)
            .ok()
            .and_then(|v| v.into_tensor::<f32>())
            .ok_or(Outcome::Damaged)?;
        let [1, 1, h, w] = mask.shape() else {
            return Err(Outcome::Damaged);
        };
        let mask =
            NdTensor::from_data([*h, *w], mask.iter().map(|&p| p > 0.30).collect::<Vec<_>>());
        let contours = find_contours(mask.view(), RetrievalMode::External);
        let mut regions = contours.iter().filter_map(|points| {
            let points = points
                .iter()
                .map(|point| point.to_f32())
                .collect::<Vec<_>>();
            let rect = min_area_rect(&points)?;
            let (w, h) = (rect.width(), rect.height());
            if w.min(h) < 3. {
                return None;
            }
            let padding = 1.5 * w * h / (w + h);
            Some(rect.expanded(padding, padding))
        });
        let mut lines = Vec::new();
        for rect in regions.by_ref().take(MAX_REGIONS) {
            let crop = line_image(&image, rect);
            let input = tensor(&crop, [0.5; 3], [0.5; 3]);
            let result = self
                .recognizer
                .run_one(input.into(), None)
                .ok()
                .and_then(|v| v.into_tensor::<f32>())
                .ok_or(Outcome::Damaged)?;
            if let Some((line, confidence)) = decode(&result)
                && confidence >= 0.80
                && has_word(&line, 2)
            {
                lines.push(line);
            }
        }
        if !lines.iter().any(|line| has_word(line, 3))
            && lines
                .join(" ")
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|word| word.len() >= 2)
                .take(2)
                .count()
                < 2
        {
            lines.clear();
        }
        Ok((lines, regions.next().is_some()))
    }
}

fn has_word(text: &str, length: usize) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word.len() >= length)
}

fn line_image(image: &RgbImage, rect: RotatedRect) -> RgbImage {
    let up = rect.up_axis();
    let across = up.perpendicular();
    let (w, h, mut x) = if rect.width() > rect.height() {
        (rect.width(), rect.height(), across)
    } else {
        (rect.height(), rect.width(), up)
    };
    // Like the release, rotate tall crops counterclockwise for recognition.
    if if x.x.abs() >= x.y.abs() {
        x.x < 0.
    } else {
        x.y < 0.
    } {
        x = x * -1.;
    }
    let y = x.perpendicular() * -1.;
    let center = rect.center();
    let width = (48. * w / h).floor().clamp(1., 4096.) as u32;
    RgbImage::from_fn(width, 48, |col, row| {
        let dx = (col as f32 / width as f32 - 0.5) * w;
        let dy = (row as f32 / 48. - 0.5) * h;
        imageops::interpolate_bilinear(
            image,
            center.x + dx * x.x + dy * y.x,
            center.y + dx * x.y + dy * y.y,
        )
        .unwrap_or(Rgb([255; 3]))
    })
}

fn tensor(image: &RgbImage, mean: [f32; 3], deviation: [f32; 3]) -> Tensor<f32> {
    let (w, h) = image.dimensions();
    let mut values = Vec::with_capacity((w * h * 3) as usize);
    for channel in (0..3).rev() {
        values.extend(
            image.pixels().map(|pixel| {
                (f32::from(pixel[channel]) / 255. - mean[channel]) / deviation[channel]
            }),
        );
    }
    Tensor::from_data(&[1, 3, h as usize, w as usize], values)
}

fn decode(predictions: &Tensor<f32>) -> Option<(String, f32)> {
    let [1, _, classes] = predictions.shape() else {
        return None;
    };
    // PP-OCRv4 has a spare output class after this English dictionary.
    if *classes < ALPHABET.len() + 1 {
        return None;
    }
    let mut last = 0;
    let mut text = String::new();
    let mut confidence = 0.;
    let mut count = 0;
    for step in predictions.data()?.chunks_exact(*classes) {
        let (class, &score) = step.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        if class != 0 && class != last {
            if let Some(&character) = ALPHABET.get(class - 1) {
                text.push(char::from(character));
            }
            confidence += score;
            count += 1;
        }
        last = class;
    }
    (count > 0).then(|| (text.trim().into(), confidence / count as f32))
}
