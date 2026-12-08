//! Resource bounds shared by the Engine and Settings → Automations → Limits.
pub const QUESTION_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const QUESTION_CHOICES: usize = 64;
pub(crate) const QUESTION_CHOICE_BYTES: usize = 4 * 1024;
pub const ANSWER_BYTES: usize = 4 * 1024 * 1024;
pub const SUMMARY_BYTES: usize = 4 * 1024 * 1024;
pub const RESULT_DATA_BYTES: usize = 16 * 1024 * 1024;
pub const REQUEST_CONTENT_BYTES: usize = 1024 * 1024;
pub const REQUEST_RETENTION_DAYS: u64 = 30;
pub const RUNNING_JOBS: usize = 256;
pub const COMMAND_BYTES: usize = 1024 * 1024;
pub const OUTPUT_SEGMENT_BYTES: u64 = 512 * 1024 * 1024;
pub const JOB_READ_BYTES: usize = 50 * 1024;
pub const JOB_READ_LINES: usize = 2000;
pub const RUNNING_AUTOMATIONS: usize = 64;
pub const DECLARED_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const RESOLVED_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
pub const PLACEHOLDER_BYTES: usize = 1024 * 1024;
pub const PLACEHOLDER_ITEMS: usize = 10_000;

pub(crate) fn refusal(message: String) -> std::io::Error {
    crate::invalid(format!(
        "{message} Settings → Automations → Limits shows this number."
    ))
}

pub(crate) fn forbidden(c: char) -> bool {
    matches!(c,'\u{0}'..='\u{8}'|'\u{b}'|'\u{c}'|'\u{e}'..='\u{1f}'|'\u{7f}'..='\u{9f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
}

/// The portable Chat and vendor receive the full message. The request graph
/// stores a bounded projection compatible with existing request journals.
pub(crate) fn request_projection(text: &str) -> String {
    project_text(text, REQUEST_CONTENT_BYTES)
}

pub(crate) fn answer_projection(text: &str) -> String {
    project_text(text, ANSWER_BYTES)
}

fn project_text(text: &str, limit: usize) -> String {
    let mut result = String::with_capacity(text.len().min(limit));
    for c in text.chars() {
        let c = match c {
            '\u{b}' | '\u{c}' | '\u{85}' => '\n',
            c if forbidden(c) => char::REPLACEMENT_CHARACTER,
            c => c,
        };
        if result.len() + c.len_utf8() > limit {
            break;
        }
        result.push(c);
    }
    result
}
