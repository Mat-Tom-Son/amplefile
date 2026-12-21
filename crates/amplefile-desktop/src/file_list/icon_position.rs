//! Keep a visible file in place when Icons gains or loses columns.
//! The scroll handle stores a pixel offset. A row at that offset may
//! contain completely different files after the next layout.
use super::{FileBrowser, ViewMode, tokens};
use gpui::Pixels;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct IconAnchor {
    index: usize,
    /// Top of the row relative to the visible area. Negative for a clipped row.
    top: Pixels,
}

impl IconAnchor {
    pub(super) fn first(index: usize) -> Self {
        Self {
            index,
            top: Pixels::ZERO,
        }
    }

    pub(super) fn index(self) -> usize {
        self.index
    }

    fn capture(
        columns: usize,
        count: usize,
        selected: Option<usize>,
        offset: Pixels,
        height: Pixels,
        previous: Option<Self>,
    ) -> Option<Self> {
        if columns == 0 || count == 0 || height <= Pixels::ZERO {
            return None;
        }
        let stride = tokens::FILE_TILE_STRIDE;
        let top = |index: usize| stride * (index / columns) + offset;
        let visible = |index| index < count && top(index) < height && top(index) > -stride;
        // A selection that was scrolled out of sight must not pull the
        // person back to it. Preserve their current reading position.
        let index = if let Some(index) = selected.filter(|&i| visible(i)) {
            index
        } else if let Some(anchor) = previous
            && visible(anchor.index)
            && (top(anchor.index) - anchor.top).abs() < tokens::HAIRLINE
        {
            // Repeated changes must not round the first file down to a
            // different row each time a pane opens or the window resizes.
            anchor.index
        } else {
            let first = (-offset / stride).floor().max(0.) as usize;
            first.saturating_mul(columns).min(count - 1)
        };
        Some(Self {
            index,
            top: top(index),
        })
    }

    fn offset(self, columns: usize, count: usize) -> Option<Pixels> {
        if self.index >= count || columns == 0 || !f32::from(self.top).is_finite() {
            return None;
        }
        let stride = tokens::FILE_TILE_STRIDE;
        let offset = self.top - stride * (self.index / columns);
        // GPUI clamps the far edge to the actual viewport at prepaint.
        Some(offset.clamp(-(stride * count.div_ceil(columns)), Pixels::ZERO))
    }
}

impl FileBrowser {
    pub(crate) fn visible_icon(&self) -> Option<IconAnchor> {
        if self.mode != ViewMode::Icons {
            return None;
        }
        if self.icon_columns == 0 {
            return self.icon_anchor;
        }
        let handle = self.scroll.0.borrow();
        let viewport = handle.last_item_size?.item.height;
        let selected = self.cursor.filter(|&index| {
            self.entries
                .get(index)
                .is_some_and(|entry| self.selected.contains(&entry.path))
        });
        IconAnchor::capture(
            self.icon_columns,
            self.entries.len(),
            selected,
            handle.base_handle.offset().y,
            viewport,
            self.icon_anchor,
        )
    }

    pub(super) fn reflow_icons(&mut self, columns: usize) {
        if self.icon_columns == columns {
            return;
        }
        let anchor = self.visible_icon();
        self.icon_columns = columns;
        self.icon_anchor = anchor;
        let handle = self.scroll.0.borrow();
        // A pending keyboard, accessibility or view-change scroll wins.
        if handle.deferred_scroll_to_item.is_none()
            && let Some(y) = anchor.and_then(|a| a.offset(columns, self.entries.len()))
        {
            let mut offset = handle.base_handle.offset();
            offset.y = y;
            handle.base_handle.set_offset(offset);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROW: Pixels = tokens::FILE_TILE_STRIDE;

    #[test]
    fn keep_the_selected_photo_at_the_same_height_when_the_panel_folds() {
        let anchor =
            IconAnchor::capture(5, 847, Some(327), -(ROW * 63_usize), ROW * 5_usize, None).unwrap();
        assert_eq!(anchor.index, 327);
        let y = anchor.offset(7, 847).unwrap();
        assert_eq!(y, -(ROW * 44_usize));
        assert_eq!(
            IconAnchor::capture(7, 847, Some(327), y, ROW * 5_usize, None),
            Some(anchor)
        );
        assert_eq!(anchor.offset(5, 847), Some(-(ROW * 63_usize)));
    }

    #[test]
    fn remember_the_same_clipped_file_across_many_widths_and_follow_manual_scroll() {
        let clipped = ROW / 4.;
        let start = -(ROW * 63_usize) - clipped;
        let anchor = IconAnchor::capture(5, 847, Some(3), start, ROW * 5_usize, None).unwrap();
        assert_eq!(
            anchor,
            IconAnchor {
                index: 315,
                top: -clipped
            }
        );
        for width in [7, 4, 2, 6, 3, 1, 5] {
            let y = anchor.offset(width, 847).unwrap();
            assert_eq!(
                IconAnchor::capture(width, 847, None, y, ROW * 5_usize, Some(anchor)),
                Some(anchor)
            );
        }
        let later =
            IconAnchor::capture(5, 847, Some(846), start - ROW, ROW * 5_usize, Some(anchor))
                .unwrap();
        assert_eq!(later.index, 320);
        assert_eq!(later.top, -clipped);
    }

    #[test]
    fn honor_the_visible_edges_and_ignore_empty_or_stale_saved_anchors() {
        assert!(IconAnchor::capture(5, 0, None, Pixels::ZERO, ROW * 5_usize, None).is_none());
        assert!(IconAnchor::capture(0, 10, None, Pixels::ZERO, ROW * 5_usize, None).is_none());
        let anchor = IconAnchor::capture(3, 10, Some(9), -ROW, ROW * 2_usize, None).unwrap();
        assert_eq!(anchor.index, 3); // selected row starts just below the viewport
        assert_eq!(anchor.offset(4, 3), None);
        assert_eq!(
            IconAnchor {
                index: 1,
                top: f32::INFINITY.into()
            }
            .offset(1, 4),
            None
        );
        assert_eq!(IconAnchor::first(9).offset(4, 10), Some(-(ROW * 2_usize)));
    }
}
