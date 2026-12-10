//! A converter's text is searchable but carries no original source coordinates.
use super::contract::{MAX_TEXT, Outcome, Passage, Report};
use serde_json::json;

#[derive(Default)]
pub struct TextReport {
    text: String,
    truncated: bool,
}

impl TextReport {
    pub fn push(&mut self, text: &str) {
        let keep = text.floor_char_boundary((MAX_TEXT - self.text.len()).min(text.len()));
        self.text.push_str(&text[..keep]);
        self.truncated |= keep < text.len();
    }

    pub fn truncated(&self) -> bool {
        self.truncated
    }

    pub fn mark_truncated(&mut self) {
        self.truncated = true;
    }

    pub fn paragraph(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with("\n\n") {
            self.push(if self.text.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            });
        }
    }

    pub fn finish(self) -> Report {
        let mut report = Report::outcome(Outcome::Read);
        report.truncated = self.truncated;
        let text = self.text.trim();
        if !text.is_empty() {
            report.passages.push(Passage {
                text: text.to_owned(),
                location: json!({}),
            });
        }
        report
    }
}
