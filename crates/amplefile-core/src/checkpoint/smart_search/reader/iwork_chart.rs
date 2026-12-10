//! ChartDrawable carries ChartArchive in its extension. Its inline grid
//! stores category labels, series labels and values in row order.
use super::{contract::Outcome, iwork_archive::Message, text_report::TextReport};

pub(super) fn write(
    drawable: Message<'_>,
    text: &mut TextReport,
    remaining: &mut usize,
) -> Result<(), Outcome> {
    let chart = drawable.child(10_000);
    text.paragraph();
    text.push("*");
    match chart.and_then(|chart| chart.number(1)) {
        None => text.push("undefined"),
        Some(kind) => match usize::try_from(kind).ok().and_then(|i| TYPES.get(i)) {
            Some(name) => text.push(name),
            None => text.push(&format!("type {kind}")),
        },
    }
    text.push(" chart*");

    let Some(grid) = chart.and_then(|chart| chart.child(7)) else {
        return Ok(());
    };
    let mut width = grid.parts(2).count();
    let mut rows = Vec::new();
    for row in grid.parts(3) {
        let row = Message::new(row)?;
        let count = row.parts(1).count();
        width = width.max(count);
        // Charge the eventual rectangular table before buffering another row.
        if rows.len() + 3 > *remaining / (width + 1) {
            return Err(Outcome::TooLarge);
        }
        rows.push(row);
    }
    if width == 0 {
        return Ok(());
    }
    if rows.len() + 2 > *remaining / (width + 1) {
        return Err(Outcome::TooLarge);
    }
    *remaining -= (rows.len() + 2) * (width + 1);
    text.paragraph();
    text.push("| ");
    let mut categories = grid.parts(2);
    for _ in 0..width {
        text.push(" | ");
        cell(text, categories.next());
    }
    text.push(" |\n|");
    for _ in 0..=width {
        text.push(" --- |");
    }
    let mut names = grid.parts(1);
    for row in rows {
        if text.truncated() {
            break;
        }
        text.push("\n| ");
        cell(text, names.next());
        let mut values = row.parts(1);
        for _ in 0..width {
            text.push(" | ");
            if let Some(value) = values.next() {
                write_value(Message::new(value)?, text)?;
            }
        }
        text.push(" |");
    }
    Ok(())
}

fn cell(text: &mut TextReport, bytes: Option<&[u8]>) {
    let Some(bytes) = bytes else { return };
    let value = String::from_utf8_lossy(bytes);
    for fragment in value.split_inclusive(['\\', '|', '\n']) {
        if let Some(before) = fragment.strip_suffix('\n') {
            text.push(before.strip_suffix('\r').unwrap_or(before));
            text.push("<br>");
        } else if let Some(before) = fragment.strip_suffix('\\') {
            text.push(before);
            text.push("\\\\");
        } else if let Some(before) = fragment.strip_suffix('|') {
            text.push(before);
            text.push("\\|");
        } else {
            text.push(fragment);
        }
        if text.truncated() {
            break;
        }
    }
}

fn write_value(value: Message<'_>, text: &mut TextReport) -> Result<(), Outcome> {
    if let Some(number) = value.double(1) {
        text.push(&number_text(number));
    } else if let Some(date) = value.double(4).or_else(|| value.double(2)) {
        let millis = 978_307_200_000.0 + date * 1000.0;
        if !millis.is_finite() || millis.abs() > 8.64e15 {
            return Err(Outcome::Damaged);
        }
        let date =
            chrono::DateTime::from_timestamp_millis(millis as i64).ok_or(Outcome::Damaged)?;
        text.push(&date.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    } else if let Some(seconds) = value.double(3) {
        text.push(&number_text(seconds));
        text.push("s");
    }
    Ok(())
}

fn number_text(number: f64) -> String {
    match number {
        n if n.is_nan() => "NaN".into(),
        f64::INFINITY => "Infinity".into(),
        f64::NEG_INFINITY => "-Infinity".into(),
        0.0 => "0".into(),
        n if n.abs() >= 1e21 => format!("{n:e}").replace('e', "e+"),
        n if n.abs() < 1e-6 => format!("{n:e}"),
        n => n.to_string(),
    }
}

const TYPES: [&str; 28] = [
    "undefined",
    "column2D",
    "bar2D",
    "line2D",
    "area2D",
    "pie2D",
    "stackedColumn2D",
    "stackedBar2D",
    "stackedArea2D",
    "scatter2D",
    "mixed2D",
    "twoAxis2D",
    "column3D",
    "bar3D",
    "line3D",
    "area3D",
    "pie3D",
    "stackedColumn3D",
    "stackedBar3D",
    "stackedArea3D",
    "multiDataColumn2D",
    "multiDataBar2D",
    "bubble2D",
    "multiDataScatter2D",
    "multiDataBubble2D",
    "donut2D",
    "donut3D",
    "radar2D",
];
