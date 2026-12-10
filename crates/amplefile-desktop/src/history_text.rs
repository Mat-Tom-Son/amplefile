//! Index History text once so the window only shapes visible rows.
use amplefile_desktop::ui::tokens::HISTORY_CODE_ROW_HEIGHT;
use gpui::{
    IntoElement, ListHorizontalSizingBehavior, ParentElement, SharedString, Styled,
    UniformListScrollHandle, div, uniform_list,
};
use serde::{Deserialize, Deserializer};
use std::sync::Arc;

// Keep shaping bounded even when one saved line contains the entire file.
const ROW_BYTES: usize = 4096;
pub(crate) const TEXT_VIEW_ROWS: usize = 15;

#[derive(Clone)]
pub(crate) struct HistoryText {
    source: SharedString,
    starts: Arc<[usize]>,
    widest_row: usize,
}

impl HistoryText {
    fn new(source: String) -> Self {
        let mut starts = Vec::new();
        let mut offset = 0;
        let mut widest = (0, 0);
        for line in source.split_inclusive('\n') {
            let content = line
                .strip_suffix("\r\n")
                .or_else(|| line.strip_suffix('\n'))
                .unwrap_or(line);
            let end_of_content = offset + content.len();
            let mut start = offset;
            loop {
                let mut end_of_row = (start + ROW_BYTES).min(end_of_content);
                while !source.is_char_boundary(end_of_row) {
                    end_of_row -= 1;
                }
                if end_of_row - start > widest.1 {
                    widest = (starts.len(), end_of_row - start);
                }
                starts.push(start);
                if end_of_row == end_of_content {
                    break;
                }
                start = end_of_row;
            }
            offset += line.len();
        }
        starts.push(source.len());
        Self {
            source: source.into(),
            starts: starts.into(),
            widest_row: widest.0,
        }
    }

    pub(super) fn as_str(&self) -> &str {
        self.source.as_str()
    }

    pub(crate) fn row_count(&self) -> usize {
        self.starts.len() - 1
    }

    pub(crate) fn row(&self, index: usize) -> &str {
        let row = &self.as_str()[self.starts[index]..self.starts[index + 1]];
        row.strip_suffix("\r\n")
            .or_else(|| row.strip_suffix('\n'))
            .unwrap_or(row)
    }

    pub(super) fn render(
        &self,
        label: &'static str,
        scroll: UniformListScrollHandle,
    ) -> impl IntoElement + use<> {
        let rows = self.row_count();
        let text = self.clone();
        uniform_list(label, rows, move |visible, _, _| {
            visible
                .map(|i| {
                    let line = text.row(i).to_owned();
                    crate::semantics::text(
                        (label, i),
                        line.clone(),
                        div()
                            .h(HISTORY_CODE_ROW_HEIGHT)
                            .font_family("monospace")
                            .whitespace_nowrap()
                            .child(line),
                    )
                })
                .collect()
        })
        .track_scroll(scroll)
        .with_width_from_item(Some(self.widest_row))
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .flex_shrink_0()
        .w_full()
        .h(HISTORY_CODE_ROW_HEIGHT * rows.clamp(1, TEXT_VIEW_ROWS) as f32)
    }
}

impl<'de> Deserialize<'de> for HistoryText {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        String::deserialize(de).map(Self::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distant_rows_are_addressable_and_huge_unicode_lines_stay_bounded() {
        let long = "a".repeat(ROW_BYTES - 1) + &"🙂".repeat(2 * ROW_BYTES);
        let source = "same\n".repeat(100_000) + "\r\n  indented\n" + &long + "\nfinal";
        let text = HistoryText::new(source);
        assert_eq!(text.row(100_000), "");
        assert_eq!(text.row(100_001), "  indented");
        let last = text.row_count() - 1;
        assert_eq!(text.row(last), "final");
        let chunks: Vec<_> = (100_002..last).map(|i| text.row(i)).collect();
        assert!(chunks.iter().all(|row| row.len() <= ROW_BYTES));
        assert_eq!(chunks.concat(), long);
        assert!(Arc::ptr_eq(&text.starts, &text.clone().starts));
        assert_eq!(text.as_str().as_ptr(), text.clone().as_str().as_ptr());
    }
}
