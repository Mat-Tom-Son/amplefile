// AmpleFile addition. See PATCHES.md.
//! Keep cursor movement and deletion on extended grapheme boundaries, even
//! across Rope chunks. Do not copy a long draft for each arrow or Backspace.
use ropey::Rope;
use std::ops::Range;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

fn query<T>(
    text: &Rope,
    offset: usize,
    operation: impl Fn(&mut GraphemeCursor, &str, usize) -> Result<T, GraphemeIncomplete>,
) -> Option<T> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let mut cursor = GraphemeCursor::new(offset, text.len(), true);
    let (mut chunk, mut start) = text.chunk(offset);
    loop {
        match operation(&mut cursor, chunk, start) {
            Ok(result) => return Some(result),
            Err(GraphemeIncomplete::PrevChunk) => {
                (chunk, start) = text.chunk(start.checked_sub(1)?);
            }
            Err(GraphemeIncomplete::NextChunk) if start + chunk.len() < text.len() => {
                (chunk, start) = text.chunk(start + chunk.len());
            }
            Err(GraphemeIncomplete::PreContext(end)) => {
                let (context, base) = text.chunk(end.checked_sub(1)?);
                cursor.provide_context(context.get(..end - base)?, base);
            }
            Err(_) => return None,
        }
    }
}

/// UTF-8 byte offset of the cluster preceding an insertion position.
pub fn previous(text: &Rope, offset: usize) -> usize {
    let offset = text.ceil_char_boundary(offset.min(text.len()));
    query(text, offset, GraphemeCursor::prev_boundary)
        .flatten()
        .unwrap_or(offset)
}

/// UTF-8 byte offset immediately after the next cluster.
pub fn next(text: &Rope, offset: usize) -> usize {
    let offset = text.floor_char_boundary(offset.min(text.len()));
    query(text, offset, GraphemeCursor::next_boundary)
        .flatten()
        .unwrap_or(offset)
}

/// Whether a UTF-8 byte offset can be used for a selection endpoint.
pub fn boundary(text: &Rope, offset: usize) -> bool {
    offset == 0
        || offset == text.len()
        || query(text, offset, GraphemeCursor::is_boundary).unwrap_or(false)
}

/// Hit testing and preferred byte columns can land inside a scalar or cluster.
/// An exact boundary stays put, including the end of a line or the document.
pub fn floor(text: &Rope, offset: usize) -> usize {
    let offset = offset.min(text.len());
    if boundary(text, offset) {
        offset
    } else {
        previous(text, offset)
    }
}

/// Snap only the final selection, never the replacement range. Inserting a
/// joiner or deleting a separator can form a cluster across either edit edge.
/// A caret advances past that cluster. A selection keeps all selected text.
pub fn committed_selection(text: &Rope, range: Range<usize>) -> Range<usize> {
    let end = range.end.min(text.len());
    let end = if boundary(text, end) {
        end
    } else {
        next(text, end)
    };
    let start = if range.is_empty() {
        end
    } else {
        floor(text, range.start)
    };
    start..end
}

/// The marked-text selection from AppKit is in UTF-16 units relative to the
/// replacement string, including when it replaces a previous composition.
pub fn marked_selection(text: &str, range: Range<usize>) -> Range<usize> {
    let byte = |target| {
        let mut units = 0;
        for (i, ch) in text.char_indices() {
            units += ch.len_utf16();
            if units > target {
                return i;
            }
        }
        text.len()
    };
    byte(range.start)..byte(range.end.max(range.start))
}
