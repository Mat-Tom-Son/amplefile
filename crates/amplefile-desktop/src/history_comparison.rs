//! Presentation of the bounded comparison produced by the shared History reader.
use super::*;
use crate::appearance::theme::Color;
use amplefile_desktop::ui::tokens::{
    HISTORY_CODE_ROW_HEIGHT, SPACE_3, SPACE_5, SPACE_6, SPACE_8, SPACE_12,
};
#[path = "history_text.rs"]
mod history_text;
use crate::{appearance::rgb, controls::Button, views::caption};
use gpui::{Div, FontWeight, SharedString, div, uniform_list};
use gpui_component::{Selectable as _, h_flex, v_flex};
pub(super) use history_text::HistoryText;
use serde::Deserialize;

pub(super) const DIFF_VIEW_ROWS: usize = 13;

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

    fn detail_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut status = self.status.label().to_owned();
        if let Some(size) = self.size_bytes {
            status.push_str(&format!(" · {}", places::bytes(size)));
        }
        lines.push(status);
        lines.extend(self.explanation().map(str::to_owned));
        if let Some(time) = &self.observed_at {
            lines.push(format!(
                "Read {}; the file can change afterward.",
                super::version_history::format_date_time(time),
            ));
        }
        if let Some(time) = &self.captured_at {
            lines.push(format!(
                "Saved {}",
                super::version_history::format_date_time(time)
            ));
        }
        if let Some(hash) = &self.hash_sha256 {
            let verification = if self.hash_verified {
                "checked against the bytes read"
            } else {
                "as recorded"
            };
            lines.push(format!("SHA-256 {hash} ({verification})"));
        }
        lines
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
                .and_then(|(_, line)| line.split([',', ' ']).next())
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
            .accessible()
            .on_click(cx.listener(|view, _, _, cx| view.compare(cx)))
    };
    let comparison = match result {
        Ok(comparison) => comparison,
        Err(error) => {
            return v_flex()
                .gap(SPACE_6)
                .child(
                    h_flex()
                        .justify_between()
                        .child("Comparison")
                        .child(retry("Try Again")),
                )
                .child(
                    crate::semantics::Description::new(
                        "compare-error",
                        accesskit::Role::Alert,
                        error.to_string(),
                    )
                    .wrap(caption(error.to_string())),
                );
        }
    };
    let mut body = v_flex().gap(SPACE_8).child(
        h_flex()
            .justify_between()
            .child(
                v_flex()
                    .child(crate::semantics::text(
                        "comparison-result",
                        comparison.change.label(),
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(comparison.change.label()),
                    ))
                    .children(comparison.lines.summary().map(|summary| {
                        crate::semantics::text(
                            "comparison-summary",
                            summary.clone(),
                            caption(summary),
                        )
                    })),
            )
            .child(retry("Compare Again")),
    );
    body = body.children(
        comparison
            .warnings(view.comparison_target.is_some())
            .enumerate()
            .map(|(i, line)| {
                crate::semantics::text(("comparison-warning", i), line.clone(), caption(line))
            }),
    );
    if !comparison.lines.rows.is_empty() {
        let list = uniform_list(
            "line-changes",
            comparison.lines.rows.len(),
            cx.processor(|view, range: std::ops::Range<usize>, _, _| {
                let Some(Ok(comparison)) = &view.comparison_result else {
                    return Vec::new();
                };
                range
                    .filter_map(|i| comparison.lines.rows.get(i).map(|row| (i, row)))
                    .map(|(i, (kind, line))| {
                        let (sign, color) = match kind {
                            Kind::Add => ("+", Some(Color::DiffAdded)),
                            Kind::Remove => ("−", Some(Color::DiffRemoved)),
                            Kind::Gap => ("", Some(Color::DiffGap)),
                            Kind::Same | Kind::Note => ("", None),
                        };
                        crate::semantics::text(
                            ("diff-line", i),
                            comparison.diff_row(i),
                            h_flex()
                                .h(HISTORY_CODE_ROW_HEIGHT)
                                .gap(SPACE_5)
                                .px(SPACE_6)
                                .font_family("monospace")
                                .when_some(color, |row, color| {
                                    row.bg(rgb(color)).text_color(rgb(Color::Text))
                                })
                                .child(div().w(SPACE_12).child(sign))
                                .child(div().whitespace_nowrap().child(line.clone())),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(view.diff_scroll.clone())
        .w_full()
        .h(HISTORY_CODE_ROW_HEIGHT * comparison.lines.rows.len().min(DIFF_VIEW_ROWS) as f32)
        .with_horizontal_sizing_behavior(gpui::ListHorizontalSizingBehavior::Unconstrained);
        body = body.child(list);
    }
    body.child(technical(view, comparison, cx))
}

fn technical(
    view: &super::version_history::VersionHistory,
    comparison: &Comparison,
    cx: &Context<super::version_history::VersionHistory>,
) -> Div {
    let mut details = v_flex().gap(SPACE_8).child(
        Button::new("technical-details")
            .label("Technical Details")
            .accessible()
            .accessible_properties({
                let expanded = view.technical;
                move |node| node.set_expanded(expanded)
            })
            .compact()
            .selected(view.technical)
            .on_click(cx.listener(|view, _, _, cx| view.toggle_technical(cx))),
    );
    if view.technical {
        let saved_target = view.comparison_target.is_some();
        details = details
            .child(crate::semantics::text(
                "comparison-path",
                comparison.path.display().to_string(),
                caption(comparison.path.display().to_string()),
            ))
            .child(
                h_flex().items_start().gap(SPACE_12).children(
                    comparison
                        .observations(saved_target)
                        .map(|(title, observation)| {
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(SPACE_3)
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                                .children(observation.detail_lines().into_iter().enumerate().map(
                                    move |(i, line)| {
                                        crate::semantics::text(
                                            (title, i),
                                            line.clone(),
                                            caption(line),
                                        )
                                    },
                                ))
                        }),
                ),
            )
            .child(crate::semantics::text(
                "comparison-limit",
                comparison.limit_line(),
                caption(comparison.limit_line()),
            ));
        for (source, label, text) in comparison.text_sources(saved_target) {
            let scroll = &view.text_scroll[source as usize];
            details = details.child(
                Button::new(label)
                    .label(label)
                    .accessible()
                    .accessible_properties({
                        let expanded = scroll.is_some();
                        move |node| node.set_expanded(expanded)
                    })
                    .compact()
                    .selected(scroll.is_some())
                    .on_click(cx.listener(move |view, _, _, cx| view.toggle_text(source, cx))),
            );
            if let Some(scroll) = scroll {
                details = details.child(text.render(label, scroll.clone()));
            }
        }
    }
    details
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(super) enum TextSource {
    Saved,
    Target,
    Diff,
}

impl Difference {
    fn warnings(&self) -> impl Iterator<Item = &'static str> {
        let reason = self.reason.as_deref().and_then(|reason| match reason {
            "content_unavailable" => Some("Text is unavailable on one or both sides."),
            "line_limit" => Some("Too many lines for text comparison."),
            "long_line" => Some("A line exceeds the text comparison limit."),
            "computation_limit" => Some("These versions exceed the comparison work limit."),
            _ => None,
        });
        reason.into_iter().chain(
            self.truncated
                .then_some("The text difference is incomplete. Only the first changes are shown."),
        )
    }
}

impl Comparison {
    fn limit_line(&self) -> String {
        format!(
            "Text reads: {} per file. Differences: {} lines, {}.",
            places::bytes(self.limits.max_file_bytes),
            grouped_count(self.limits.max_diff_lines),
            places::bytes(self.limits.max_diff_bytes),
        )
    }

    fn observations(&self, saved_target: bool) -> [(&'static str, &Observation); 2] {
        let after = if saved_target {
            "Other Saved Version"
        } else {
            "Current File"
        };
        [("Saved Version", &self.before), (after, &self.after)]
    }

    fn warnings(&self, saved_target: bool) -> impl Iterator<Item = String> {
        self.observations(saved_target)
            .into_iter()
            .filter_map(|(title, observation)| {
                Some(format!("{title} · {}", observation.explanation()?))
            })
            .chain(self.diff.warnings().map(str::to_owned))
    }

    pub(super) fn text_sources(
        &self,
        saved_target: bool,
    ) -> impl Iterator<Item = (TextSource, &'static str, &HistoryText)> {
        let after = if saved_target {
            "Other Saved Text"
        } else {
            "Current Text"
        };
        [
            (TextSource::Saved, "Saved Text", self.before.text.as_ref()),
            (TextSource::Target, after, self.after.text.as_ref()),
            (TextSource::Diff, "Raw Difference", self.diff.text.as_ref()),
        ]
        .into_iter()
        .filter_map(|(source, label, text)| Some((source, label, text?)))
    }

    pub(super) fn diff_row(&self, index: usize) -> String {
        let (kind, line) = &self.lines.rows[index];
        match kind {
            Kind::Add => format!("Added: {line}"),
            Kind::Remove => format!("Removed: {line}"),
            _ => line.to_string(),
        }
    }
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
