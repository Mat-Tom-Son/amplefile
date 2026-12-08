//! Presentation of the bounded comparison produced by the shared History reader.
use super::*;
#[path = "history_text.rs"]
mod history_text;
use crate::{appearance::rgb, controls::Button, views::caption};
use gpui::{Div, FontWeight, SharedString, div, uniform_list};
use gpui_component::{Selectable as _, h_flex, v_flex};
use history_text::HistoryText;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Comparison {
    path: PathBuf,
    before: Observation,
    after: Observation,
    change: Change,
    diff: Difference,
    limits: Limits,
    #[serde(skip)]
    lines: Lines,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Observation {
    status: Status,
    reason: Option<String>,
    size_bytes: Option<u64>,
    hash_sha256: Option<String>,
    observed_at: Option<String>,
    captured_at: Option<String>,
    #[serde(default)]
    hash_verified: bool,
    text: Option<HistoryText>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Absent,
    Text,
    Uncaptured,
    Unavailable,
    TooLarge,
    Binary,
}

impl Status {
    fn label(&self) -> &'static str {
        match self {
            Self::Absent => "Not present",
            Self::Text => "Text available",
            Self::Uncaptured => "Not captured",
            Self::Unavailable => "Unavailable",
            Self::TooLarge => "Too large",
            Self::Binary => "Binary content",
        }
    }
}

impl Observation {
    fn explanation(&self) -> Option<&'static str> {
        if let Some(reason) = self.reason.as_deref() {
            return Some(match reason {
                "file_size_limit" => "Too large for text comparison.",
                "invalid_utf8" => "Not valid UTF-8 text.",
                "binary_content" => "Binary content; text comparison is unavailable.",
                "outside_capture" => "This path was outside the restore point's coverage.",
                "skipped_too_large" => "History did not capture this oversized file.",
                "skipped_unreadable" => "History could not read this file during capture.",
                "skipped_symbolic_link" => "History did not follow this symbolic link.",
                "skipped_excluded" => "This path was excluded from capture.",
                "skipped_not_downloaded" => "History did not download this online-only file.",
                "not_regular_file" => "This path is not an ordinary file.",
                "missing_blob" => "Saved content is no longer available.",
                "corrupt_blob" => "Saved content failed its integrity check.",
                "unreadable" => "This content could not be read.",
                "changed_during_read" => {
                    "The file changed while it was being read. Compare again for a fresh observation."
                }
                "invalid_checkpoint" => "This restore point could not be read.",
                _ => self.status.label(),
            });
        }
        (!matches!(self.status, Status::Absent | Status::Text)).then(|| self.status.label())
    }

    fn details(&self, title: &'static str) -> Div {
        let mut detail = self.status.label().to_string();
        if let Some(size) = self.size_bytes {
            detail.push_str(&format!(" · {}", places::bytes(size)));
        }
        v_flex()
            .gap(px(3.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(caption(detail))
            .children(self.explanation().map(caption))
            .children(self.observed_at.as_deref().map(|time| {
                caption(format!(
                    "Read {}; the file can change afterward.",
                    super::version_history::format_date_time(time),
                ))
            }))
            .children(self.captured_at.as_deref().map(|time| {
                caption(format!(
                    "Saved {}",
                    super::version_history::format_date_time(time),
                ))
            }))
            .children(self.hash_sha256.as_ref().map(|hash| {
                let verification = if self.hash_verified {
                    "checked against the bytes read"
                } else {
                    "as recorded"
                };
                caption(format!("SHA-256 {hash} ({verification})"))
            }))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Unchanged,
    Added,
    Deleted,
    Modified,
    Unknown,
}

impl Change {
    fn label(&self) -> &'static str {
        match self {
            Self::Unchanged => "No Changes",
            Self::Added => "File Added",
            Self::Deleted => "File Deleted",
            Self::Modified => "File Changed",
            Self::Unknown => "Comparison Incomplete",
        }
    }
}

#[derive(Deserialize)]
struct Difference {
    text: Option<HistoryText>,
    reason: Option<String>,
    truncated: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    max_file_bytes: u64,
    max_diff_lines: u64,
    max_diff_bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Add,
    Remove,
    Same,
    Gap,
    Note,
}

#[derive(Default)]
struct Lines {
    rows: Vec<(Kind, SharedString)>,
    added: usize,
    removed: usize,
}

impl Lines {
    fn parse(text: &str) -> Self {
        let mut result = Self::default();
        let mut in_hunk = false;
        for line in text.split_terminator('\n') {
            if !in_hunk && (line.starts_with("--- ") || line.starts_with("+++ ")) {
                continue;
            }
            let row = if let Some(line_number) = line
                .strip_prefix("@@ -")
                .and_then(|line| line.split_once(" +"))
                .and_then(|(_, line)| line.split(|c: char| c == ',' || c == ' ').next())
                .and_then(|line| line.parse::<u64>().ok())
            {
                in_hunk = true;
                (Kind::Gap, format!("Line {line_number}").into())
            } else if let Some(body) = line.strip_prefix('+') {
                result.added += 1;
                (Kind::Add, body.to_owned().into())
            } else if let Some(body) = line.strip_prefix('-') {
                result.removed += 1;
                (Kind::Remove, body.to_owned().into())
            } else if line.starts_with('\\') {
                (Kind::Note, "No newline at the end of the file".into())
            } else {
                (
                    Kind::Same,
                    line.strip_prefix(' ').unwrap_or(line).to_owned().into(),
                )
            };
            result.rows.push(row);
        }
        result
    }

    fn summary(&self) -> Option<String> {
        (self.added + self.removed != 0).then(|| {
            [(self.added, "added"), (self.removed, "removed")]
                .into_iter()
                .filter(|(count, _)| *count != 0)
                .map(|(count, verb)| {
                    format!(
                        "{count} {} {verb}",
                        if count == 1 { "line" } else { "lines" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
    }
}

pub(super) fn read(
    state: &Path,
    folder: &ConnectedFolder,
    path: &Path,
    from: &str,
    to: Option<&str>,
) -> std::io::Result<Comparison> {
    let value = amplefile_core::compare_history_file(state, folder, path, from, to)?;
    let mut comparison: Comparison = serde_json::from_value(value)?;
    if let Some(text) = &comparison.diff.text {
        comparison.lines = Lines::parse(text.as_str());
    }
    Ok(comparison)
}

pub(super) fn render(
    view: &super::version_history::VersionHistory,
    cx: &Context<super::version_history::VersionHistory>,
) -> Div {
    let Some(result) = &view.comparison_result else {
        return div()
            .font_weight(FontWeight::SEMIBOLD)
            .child("Comparing Versions…");
    };
    let retry = |label| {
        Button::new("retry-comparison")
            .compact()
            .label(label)
            .on_click(cx.listener(|view, _, _, cx| view.compare(cx)))
    };
    let comparison = match result {
        Ok(comparison) => comparison,
        Err(error) => {
            return v_flex()
                .gap(px(6.))
                .child(
                    h_flex()
                        .justify_between()
                        .child("Comparison")
                        .child(retry("Try Again")),
                )
                .child(caption(error.to_string()));
        }
    };
    let after_title = if view.comparison_target.is_some() {
        "Other Saved Version"
    } else {
        "Current File"
    };
    let mut body = v_flex().gap(px(8.)).child(
        h_flex()
            .justify_between()
            .child(
                v_flex()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(comparison.change.label()),
                    )
                    .children(comparison.lines.summary().map(caption)),
            )
            .child(retry("Compare Again")),
    );
    for (title, observation) in [
        ("Saved Version", &comparison.before),
        (after_title, &comparison.after),
    ] {
        if let Some(reason) = observation.explanation() {
            body = body.child(caption(format!("{title} · {reason}")));
        }
    }
    if let Some(reason) = comparison
        .diff
        .reason
        .as_deref()
        .and_then(|reason| match reason {
            "content_unavailable" => Some("Text is unavailable on one or both sides."),
            "line_limit" => Some("Too many lines for text comparison."),
            "long_line" => Some("A line exceeds the text comparison limit."),
            "computation_limit" => Some("These versions exceed the comparison work limit."),
            _ => None,
        })
    {
        body = body.child(caption(reason));
    }
    if comparison.diff.truncated {
        body = body.child(caption(
            "The text difference is incomplete. Only the first changes are shown.",
        ));
    }
    if !comparison.lines.rows.is_empty() {
        let list = uniform_list(
            "line-changes",
            comparison.lines.rows.len(),
            cx.processor(|view, range: std::ops::Range<usize>, _, _| {
                let Some(Ok(comparison)) = &view.comparison_result else {
                    return Vec::new();
                };
                range
                    .filter_map(|i| comparison.lines.rows.get(i))
                    .map(|(kind, line)| {
                        let (sign, color) = match kind {
                            Kind::Add => ("+", Some(0x214734)),
                            Kind::Remove => ("−", Some(0x572c35)),
                            Kind::Gap => ("", Some(0x344359)),
                            Kind::Same | Kind::Note => ("", None),
                        };
                        h_flex()
                            .h(px(22.))
                            .gap(px(5.))
                            .px(px(6.))
                            .font_family("monospace")
                            .when_some(color, |row, color| {
                                row.bg(rgb(color)).text_color(rgb(0xf1f1f3))
                            })
                            .child(div().w(px(12.)).child(sign))
                            .child(div().whitespace_nowrap().child(line.clone()))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .h(px((comparison.lines.rows.len().min(13) * 22) as f32))
        .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained);
        body = body.child(list);
    }
    body.child(technical(view, comparison, after_title, cx))
}

fn technical(
    view: &super::version_history::VersionHistory,
    comparison: &Comparison,
    after_title: &'static str,
    cx: &Context<super::version_history::VersionHistory>,
) -> Div {
    let mut details = v_flex().gap(px(8.)).child(
        Button::new("technical-details")
            .label("Technical Details")
            .compact()
            .selected(view.technical)
            .on_click(cx.listener(|view, _, _, cx| {
                view.technical = !view.technical;
                cx.notify();
            })),
    );
    if view.technical {
        let limits = &comparison.limits;
        details = details
            .child(caption(comparison.path.display().to_string()))
            .child(comparison.before.details("Saved Version"))
            .child(comparison.after.details(after_title))
            .child(caption(format!(
                "Text reads: {} per file. Differences: {} lines, {}.",
                places::bytes(limits.max_file_bytes),
                grouped_count(limits.max_diff_lines),
                places::bytes(limits.max_diff_bytes)
            )));
        let after_text = if view.comparison_target.is_some() {
            "Other Saved Text"
        } else {
            "Current Text"
        };
        for (label, text) in [
            ("Saved Text", comparison.before.text.as_ref()),
            (after_text, comparison.after.text.as_ref()),
            ("Raw Difference", comparison.diff.text.as_ref()),
        ] {
            if let Some(text) = text {
                let text = text.clone();
                details = details.child(Button::new(label).label(label).compact().on_click(
                    move |_, w, cx| {
                        let text = text.clone();
                        crate::dialog::FileDialog::new(label, move || text.render())
                            .width(680.)
                            .show(w, cx);
                    },
                ));
            }
        }
    }
    details
}

fn grouped_count(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::with_capacity(digits.len() + (digits.len() - 1) / 3);
    for (i, digit) in digits.bytes().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(char::from(digit));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_saved_bytes_and_explains_binary_and_oversized_targets() -> std::io::Result<()> {
        use std::fs;
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("Files");
        let state = directory.path().join("state");
        fs::create_dir(&root)?;
        let folder = amplefile_core::Registry::connect(&state, &root)?;
        let path = Path::new("notes.txt");
        let file = root.join(path);
        fs::write(&file, "keep\nfirst\n")?;
        let first = amplefile_core::save_checkpoint(&state, &folder, Some("First"))?
            .checkpoint
            .checkpoint_id;
        fs::write(&file, "keep\nsecond\n")?;
        let second = amplefile_core::save_checkpoint(&state, &folder, Some("Second"))?
            .checkpoint
            .checkpoint_id;
        fs::write(&file, "keep\ncurrent\n")?;

        let live = read(&state, &folder, path, &first, None)?;
        assert_eq!(live.path, path);
        assert!(live.before.captured_at.is_some());
        assert!(live.after.observed_at.is_some());
        assert_eq!(grouped_count(live.limits.max_diff_lines), "200,000");
        assert!(
            live.lines
                .rows
                .iter()
                .any(|(kind, text)| *kind == Kind::Add && text.as_ref() == "current")
        );
        let saved = read(&state, &folder, path, &first, Some(&second))?;
        assert!(
            saved
                .lines
                .rows
                .iter()
                .any(|(kind, text)| *kind == Kind::Add && text.as_ref() == "second")
        );
        assert_eq!(
            saved.before.text.as_ref().map(HistoryText::as_str),
            Some("keep\nfirst\n")
        );
        assert_eq!(
            saved.after.text.as_ref().map(HistoryText::as_str),
            Some("keep\nsecond\n")
        );

        fs::write(&file, b"binary\0content")?;
        let binary = read(&state, &folder, path, &first, None)?;
        assert_eq!(
            binary.after.explanation(),
            Some("Binary content; text comparison is unavailable.")
        );
        assert!(binary.after.hash_verified);
        assert_eq!(binary.after.hash_sha256.as_deref().map(str::len), Some(64));
        assert!(binary.lines.rows.is_empty());
        let size = binary.limits.max_file_bytes + 1;
        fs::File::create(&file)?.set_len(size)?;
        let oversized = read(&state, &folder, path, &first, None)?;
        assert_eq!(
            oversized.after.explanation(),
            Some("Too large for text comparison.")
        );
        assert_eq!(oversized.after.size_bytes, Some(size));
        Ok(())
    }

    #[test]
    fn unified_diff_preserves_literal_headers_and_reports_hunk_starts() {
        let lines = Lines::parse(
            "--- saved\n+++ current\n@@ -4,2 +8,2 @@\n--- old\n+++ new\n  indented\n\\ No newline at end of file\n@@ -20 +30,0 @@\n-last\n",
        );
        let rows: Vec<_> = lines
            .rows
            .iter()
            .map(|(kind, text)| (*kind, text.as_ref()))
            .collect();
        assert_eq!(
            lines.summary().as_deref(),
            Some("1 line added, 2 lines removed")
        );
        assert_eq!(
            rows,
            [
                (Kind::Gap, "Line 8"),
                (Kind::Remove, "-- old"),
                (Kind::Add, "++ new"),
                (Kind::Same, " indented"),
                (Kind::Note, "No newline at the end of the file"),
                (Kind::Gap, "Line 30"),
                (Kind::Remove, "last"),
            ]
        );
    }
}
