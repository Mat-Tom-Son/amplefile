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

#[derive(Debug)]
pub enum LimitProblem {
    Question,
    QuestionChoices,
    ChoiceText,
    AnswerFile,
    ResultSummary,
    ResultData,
    RunningJobs,
    JobCommand { bytes: usize },
}

impl std::fmt::Display for LimitProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Question => write!(
                f,
                "A question may be at most {} KB of text.",
                QUESTION_BYTES / 1024
            )?,
            Self::QuestionChoices => write!(
                f,
                "A question may offer at most {QUESTION_CHOICES} choices."
            )?,
            Self::ChoiceText => write!(
                f,
                "Each choice may be at most {} KB of text.",
                QUESTION_CHOICE_BYTES / 1024
            )?,
            Self::AnswerFile => write!(
                f,
                "An answer may be at most {} KB of text.",
                ANSWER_BYTES / 1024
            )?,
            Self::ResultSummary => write!(
                f,
                "A result summary may be at most {} KB of text.",
                SUMMARY_BYTES / 1024
            )?,
            Self::ResultData => write!(
                f,
                "Result details may be at most {} KB of JSON.",
                RESULT_DATA_BYTES / 1024
            )?,
            Self::RunningJobs => write!(
                f,
                "{RUNNING_JOBS} background jobs are already running on this computer, the most AmpleFile runs at once. Stop one or wait for one to finish."
            )?,
            Self::JobCommand { bytes } => write!(
                f,
                "A background job's command can be at most {} KiB; this one is {} KiB.",
                COMMAND_BYTES / 1024,
                bytes.div_ceil(1024),
            )?,
        }
        f.write_str(" Settings → Automations → Limits shows this number.")
    }
}

impl std::error::Error for LimitProblem {}

impl From<LimitProblem> for crate::EngineError {
    fn from(problem: LimitProblem) -> Self {
        Self::Refused(Box::new(problem))
    }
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
