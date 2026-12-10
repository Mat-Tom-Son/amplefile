//! Earlier iWork packages store text in a single XML member. Keep ranges in
//! one text buffer so nested paragraphs do not each copy their descendants.
use super::{
    contract::{MAX_TEXT, Outcome},
    office::{Xml, XmlBudget},
    text_report::TextReport,
};
use std::{collections::HashSet, ops::Range};

enum Block {
    Text(Range<usize>),
    Cell(Range<usize>),
}

pub(super) fn read(bytes: &[u8], format: &str, text: &mut TextReport) -> Result<(), Outcome> {
    let mut body = String::new();
    let mut cells = String::new();
    let mut blocks = Vec::new();
    let mut open = Vec::new();
    let mut root = None;
    // APXL may declare a DTD. The event reader never resolves external or custom entities.
    XmlBudget::default().parse(bytes, true, |event| match event {
        Xml::Open(tag, attrs) => {
            let local = tag.rsplit(':').next().unwrap_or(tag);
            root.get_or_insert(matches!(
                local,
                "document"
                    | "presentation"
                    | "publication"
                    | "spreadsheet"
                    | "workbook"
                    | "slideshow"
            ));
            match local {
                "p" | "text" => {
                    open.push(blocks.len());
                    blocks.push(Block::Text(body.len()..body.len()));
                }
                "ct" => {
                    if let Some((_, value)) = attrs
                        .iter()
                        .find(|(key, _)| key.rsplit(':').next() == Some("s"))
                    {
                        let start = cells.len();
                        normalize_from(value, &mut cells, start);
                        blocks.push(Block::Cell(start..cells.len()));
                    }
                }
                _ => {}
            }
        }
        Xml::Close(tag) if matches!(tag.rsplit(':').next(), Some("p" | "text")) => {
            if let Some(index) = open.pop()
                && let Block::Text(range) = &mut blocks[index]
            {
                range.end = body.len();
            }
        }
        Xml::Text(value) => normalize(value, &mut body),
        _ => {}
    })?;
    if root != Some(true) {
        return Err(Outcome::Damaged);
    }

    let mut seen = HashSet::new();
    let mut examined = 0;
    for block in blocks {
        let value = match block {
            Block::Text(range) => &body[range],
            Block::Cell(range) => &cells[range],
        };
        examined += value.len();
        if examined > MAX_TEXT {
            text.mark_truncated();
            break;
        }
        let value = value.trim_matches(' ');
        if value.is_empty() || !seen.insert(value) {
            continue;
        }
        text.paragraph();
        write_block(text, value, seen.len() == 1 && format != "pages");
        if text.truncated() {
            break;
        }
    }
    if seen.is_empty() {
        let value = body.trim_matches(' ');
        if !value.is_empty() {
            write_block(text, value, format != "pages");
        }
    }
    Ok(())
}

/// The legacy converter emits plain inline text in Markdown. Protect literal
/// markup so apparent headings and fences keep their original meaning.
fn write_block(text: &mut TextReport, value: &str, heading: bool) {
    if heading {
        text.push("## ");
    }
    let last = ['*', '_', '~', '`', ']'].map(|marker| value.rfind(marker));
    let list_marker = (!heading)
        .then(|| {
            let digits = value.bytes().take_while(u8::is_ascii_digit).count();
            (digits != 0
                && matches!(value.as_bytes().get(digits), Some(b'.' | b')'))
                && matches!(value.as_bytes().get(digits + 1), None | Some(b' ')))
            .then_some(digits)
        })
        .flatten();
    let mut chars = value.char_indices().peekable();
    let mut start = 0;
    let mut previous = None;
    while let Some((offset, ch)) = chars.next() {
        let next = chars.peek().map(|(_, ch)| *ch);
        let opens = next.is_some_and(|ch| ch != ' ');
        let later = |marker: usize| last[marker].is_some_and(|pos| pos > offset);
        let first = !heading && offset == 0;
        let tail = &value[offset + ch.len_utf8()..];
        let escape = match ch {
            '\\' => true,
            '`' => later(3),
            '*' => first || opens && later(0),
            '_' => {
                opens
                    && later(1)
                    && !(previous.is_some_and(char::is_alphanumeric)
                        && next.is_some_and(char::is_alphanumeric))
            }
            '~' => opens && later(2),
            '[' => later(4),
            '<' => next.is_some_and(|ch| ch.is_ascii_alphabetic() || matches!(ch, '/' | '!' | '?')),
            '#' if first => matches!(
                tail.trim_start_matches('#').as_bytes().first(),
                None | Some(b' ')
            ),
            '-' if first => !opens || tail.bytes().all(|byte| matches!(byte, b' ' | b'-')),
            '+' if first => !opens,
            '>' if first => true,
            '=' if first => tail.bytes().all(|byte| matches!(byte, b' ' | b'=')),
            '.' | ')' => list_marker == Some(offset),
            _ => false,
        };
        let entity = ch == '&' && {
            let name = tail.bytes().take_while(u8::is_ascii_alphanumeric).count();
            tail.starts_with('#') || name != 0 && tail.as_bytes().get(name) == Some(&b';')
        };
        if escape || entity {
            text.push(&value[start..offset]);
            text.push(if entity { "&amp;" } else { "\\" });
            start = offset + usize::from(entity);
            if text.truncated() {
                return;
            }
        }
        previous = Some(ch);
    }
    text.push(&value[start..]);
}

fn normalize(value: &str, out: &mut String) {
    normalize_from(value, out, 0);
}

fn normalize_from(value: &str, out: &mut String, start: usize) {
    // JavaScript's XML converter collapses ECMAScript whitespace.
    for ch in value.chars() {
        if (ch.is_whitespace() && ch != '\u{85}') || ch == '\u{feff}' {
            if out.len() == start || !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
}
