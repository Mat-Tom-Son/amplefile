use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Read,
    Locked,
    Damaged,
    TooLarge,
    Unavailable,
    TimedOut,
    ReaderEnded,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Passage {
    pub text: String,
    pub location: Value,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct Report {
    pub outcome: Outcome,
    #[serde(default)]
    pub passages: Vec<Passage>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub next_page: Option<u32>,
    #[serde(default)]
    pub recognized: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub try_labels: bool,
}
impl Report {
    pub fn outcome(outcome: Outcome) -> Self {
        Self {
            outcome,
            passages: vec![],
            truncated: false,
            next_page: None,
            recognized: 0,
            try_labels: false,
        }
    }
}
pub const PDF_BYTES: usize = 64 * 1024 * 1024;
pub const DOCUMENT_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_TEXT: usize = 16 * 1024 * 1024;
