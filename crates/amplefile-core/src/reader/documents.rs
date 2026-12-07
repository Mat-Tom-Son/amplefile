use super::contract::{MAX_TEXT, Outcome, Passage, Report};
use serde_json::{Value, json};
use std::{fmt::Write, io::Cursor};
pub(super) fn push(report: &mut Report, total: &mut usize, text: &str, location: Value) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let max = MAX_TEXT.saturating_sub(*total);
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1
    }
    if end < text.len() {
        report.truncated = true
    }
    if report.passages.len() >= 2000 {
        report.truncated = true;
        return;
    }
    if end > 0 {
        *total += end;
        report.passages.push(Passage {
            text: text[..end].to_owned(),
            location,
        });
    }
}
pub(super) fn html(bytes: &[u8]) -> Result<String, Outcome> {
    html2text::from_read(bytes, 1000).map_err(|_| Outcome::Damaged)
}
pub fn read(bytes: &[u8], format: &str) -> Result<Report, Outcome> {
    let mut report = Report::outcome(Outcome::Read);
    let mut total = 0;
    match format {
        "email" => {
            let message = mail_parser::MessageParser::default()
                .parse(bytes)
                .ok_or(Outcome::Damaged)?;
            let mut text = String::new();
            for (name, list) in [
                ("From", message.from()),
                ("To", message.to()),
                ("Cc", message.cc()),
            ] {
                if let Some(list) = list {
                    let values: Vec<_> = list
                        .mailboxes()
                        .filter_map(|m| {
                            Some(match (m.name(), m.address()) {
                                (Some(name), Some(addr)) => format!("{name} <{addr}>"),
                                (Some(name), None) => name.to_owned(),
                                (None, Some(addr)) => addr.to_owned(),
                                _ => return None,
                            })
                        })
                        .collect();
                    if !values.is_empty() {
                        let _ = writeln!(text, "{name}: {}", values.join(", "));
                    }
                }
            }
            if let Some(subject) = message.subject() {
                let _ = writeln!(text, "Subject: {subject}");
            }
            for body in message.text_bodies() {
                text.push('\n');
                text.push_str(&body);
                if text.len() >= MAX_TEXT {
                    break;
                }
            }
            push(&mut report, &mut total, &text, json!({"part":1}));
        }
        "rtf" => {
            if !bytes.starts_with(b"{\\rtf") {
                return Err(Outcome::Damaged);
            }
            let doc =
                rtf_parser_tt::RtfDocument::from_bytes(bytes).map_err(|_| Outcome::Damaged)?;
            push(&mut report, &mut total, &doc.get_text(), json!({"part":1}));
        }
        "html" => push(&mut report, &mut total, &html(bytes)?, json!({"part":1})),
        "xls" => {
            use calamine::Reader;
            let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes))
                .map_err(|_| Outcome::Damaged)?;
            let mut left = 200_000;
            let names = book.sheet_names();
            if names.len() > 1000 {
                report.truncated = true
            }
            for name in names.into_iter().take(1000) {
                let range = book.worksheet_range(&name).map_err(|_| Outcome::Damaged)?;
                let start = range.start().map(|p| p.0).unwrap_or(0) as usize + 1;
                let mut block = String::new();
                let mut first = start;
                let mut last = start;
                for (offset, row) in range.rows().enumerate() {
                    if left == 0 || report.passages.len() >= 2000 {
                        report.truncated = true;
                        break;
                    }
                    left -= 1;
                    let line = row
                        .iter()
                        .filter(|v| !matches!(v, calamine::Data::Empty))
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" | ");
                    if line.trim().is_empty() {
                        continue;
                    }
                    let number = start + offset;
                    if !block.is_empty() && block.len() + line.len() > 1800 {
                        push(
                            &mut report,
                            &mut total,
                            &block,
                            json!({"sheet":name,"rows":{"start":first,"end":last}}),
                        );
                        block.clear();
                    }
                    if block.is_empty() {
                        first = number
                    } else {
                        block.push('\n')
                    }
                    let mut n = line.len().min(8000);
                    while !line.is_char_boundary(n) {
                        n -= 1
                    }
                    block.push_str(&line[..n]);
                    report.truncated |= n < line.len();
                    last = number;
                }
                push(
                    &mut report,
                    &mut total,
                    &block,
                    json!({"sheet":name,"rows":{"start":first,"end":last}}),
                );
                if left == 0 || report.passages.len() >= 2000 {
                    break;
                }
            }
        }
        _ => return Err(Outcome::Unavailable),
    }
    Ok(report)
}
