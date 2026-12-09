use ocrs::{ImageSource, OcrEngine, OcrEngineParams};
use rten::Model;

pub struct Ocr(OcrEngine);

impl Ocr {
    pub fn open() -> Option<Self> {
        let detection_model = Model::load_static_slice(include_bytes!(
            concat!(env!("AMPLEFILE_VERIFIED_READER_MODELS"), "/text-detection-ssfbcj81.onnx")
        ))
        .ok()?;
        let recognition_model = Model::load_static_slice(include_bytes!(
            concat!(env!("AMPLEFILE_VERIFIED_READER_MODELS"), "/text-rec-checkpoint-s52qdbqt.onnx")
        ))
        .ok()?;
        let params = OcrEngineParams {
            detection_model: Some(detection_model),
            recognition_model: Some(recognition_model),
            ..Default::default()
        };
        OcrEngine::new(params).ok().map(Self)
    }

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
        let image = ImageSource::from_bytes(pixels, (w as u32, h as u32)).ok()?;
        let input = self.0.prepare_input(image).ok()?;
        if !horizontal {
            return self.0.get_text(&input).ok();
        }
        let mut words = self.0.detect_words(&input).ok()?;
        words.retain(|rect| {
            let long_axis = if rect.width() >= rect.height() {
                rect.up_axis().perpendicular()
            } else {
                rect.up_axis()
            };
            long_axis.y.abs() <= 0.4
                || rect.width().max(rect.height()) < 1.4 * rect.width().min(rect.height())
        });
        let lines = self.0.find_text_lines(&input, &words);
        Some(
            self.0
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
