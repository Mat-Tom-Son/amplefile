use super::{
    contract::Outcome,
    iwork_archive::{Message, Objects, take},
    text_report::TextReport,
};
use std::collections::{BTreeMap, HashMap, HashSet};

const TABLE_MODEL: u64 = 6001;
const MAX_CELLS: usize = 200_000;

pub fn write(objects: &Objects<'_>, id: u64, text: &mut TextReport) -> Result<(), Outcome> {
    let Some(model) = objects.get(&id).filter(|obj| obj.kind == TABLE_MODEL) else {
        return Ok(());
    };
    let model = model.payload;
    if let Some(name) = model.text(8).filter(|_| model.number(22) != Some(0)) {
        text.paragraph();
        text.push(name);
    }
    let Some(store) = model.child(4) else {
        return Ok(());
    };
    let strings = strings(objects, store.reference(4), false)?;
    let rich = self::strings(objects, store.reference(17), true)?;
    let Some(tiles) = store.child(3) else {
        return Ok(());
    };
    let columns = model
        .number(7)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    let mut rows = BTreeMap::new();
    let mut cells = 0;
    let mut visited = HashSet::new();
    for entry in tiles.parts(1) {
        let entry = Message::new(entry)?;
        let Some(id) = entry.reference(2).filter(|id| visited.insert(*id)) else {
            continue;
        };
        let Some(tile) = objects.get(&id).filter(|obj| obj.kind == 6002) else {
            continue;
        };
        let tile_size = tiles.number(2).unwrap_or(256);
        let start = entry.number(1).unwrap_or(0).saturating_mul(tile_size);
        for row in tile.payload.parts(5) {
            let row = Message::new(row)?;
            let (Some(buffer), Some(offsets)) = (row.bytes(6), row.bytes(7)) else {
                continue;
            };
            let scale = if row.number(8) == Some(1) { 4 } else { 1 };
            let mut ranges = offsets
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .filter_map(|(column, x)| {
                    let n = i16::from_le_bytes([x[0], x[1]]);
                    Some((column, usize::try_from(n).ok()? * scale))
                })
                .peekable();
            let number = start.saturating_add(row.number(1).unwrap_or(0));
            while let Some((column, from)) = ranges.next() {
                if column >= columns {
                    break;
                }
                cells += 1;
                if cells > MAX_CELLS {
                    return Err(Outcome::TooLarge);
                }
                let to = ranges.peek().map_or(buffer.len(), |entry| entry.1);
                let cell = buffer.get(from..to).ok_or(Outcome::Damaged)?;
                if let Some(value) = cell_text(cell, &strings, &rich)? {
                    rows.entry(number).or_insert_with(Vec::new).push(value);
                }
            }
        }
    }
    for row in rows.values() {
        text.paragraph();
        for (i, value) in row.iter().enumerate() {
            if i > 0 {
                text.push(" | ");
            }
            text.push(value);
            if text.truncated() {
                return Ok(());
            }
        }
    }
    Ok(())
}

fn strings<'a>(
    objects: &Objects<'a>,
    id: Option<u64>,
    rich: bool,
) -> Result<HashMap<u64, std::borrow::Cow<'a, str>>, Outcome> {
    let mut result = HashMap::new();
    let Some(list) = id.and_then(|id| objects.get(&id)) else {
        return Ok(result);
    };
    let segments = list.payload.refs(4).collect::<HashSet<_>>();
    for list in std::iter::once(list).chain(segments.into_iter().filter_map(|id| objects.get(&id)))
    {
        for entry in list.payload.parts(3) {
            let entry = Message::new(entry)?;
            let Some(key) = entry.number(1) else {
                continue;
            };
            // Zero reference count marks a free slot in a shared dictionary.
            if entry.number(2) == Some(0) {
                continue;
            }
            if rich {
                if let Some(storage) = entry
                    .reference(9)
                    .and_then(|id| objects.get(&id))
                    .and_then(|obj| obj.payload.reference(1))
                    .and_then(|id| objects.get(&id))
                    .filter(|obj| obj.kind == 2001)
                    && let Some(text) = storage.payload.text(3)
                {
                    result.insert(key, text.into());
                }
            } else if let Some(text) = entry.text(3) {
                result.insert(key, text.into());
            }
        }
    }
    Ok(result)
}

fn cell_text<'a>(
    cell: &[u8],
    strings: &'a HashMap<u64, std::borrow::Cow<'_, str>>,
    rich: &'a HashMap<u64, std::borrow::Cow<'_, str>>,
) -> Result<Option<std::borrow::Cow<'a, str>>, Outcome> {
    use std::borrow::Cow;
    if cell.len() < 12 || cell[0] != 5 {
        return Err(Outcome::Damaged);
    }
    let flags = u32::from_le_bytes(cell[8..12].try_into().map_err(|_| Outcome::Damaged)?);
    let mut body = &cell[12..];
    let mut decimal = None;
    let mut double = None;
    let mut date = None;
    let mut string_id = None;
    let mut rich_id = None;
    for (flag, len) in [(1, 16), (2, 8), (4, 8), (8, 4), (16, 4)] {
        if flags & flag == 0 {
            continue;
        }
        let bytes = take(&mut body, len).ok_or(Outcome::Damaged)?;
        match flag {
            1 => {
                let bits = u128::from_le_bytes(bytes.try_into().map_err(|_| Outcome::Damaged)?);
                let exponent = ((bits >> 113) & 0x3fff) as i32 - 6176;
                let mantissa = bits & ((1 << 113) - 1);
                let sign = if bits >> 127 == 0 { "" } else { "-" };
                decimal = format!("{sign}{mantissa}e{exponent}").parse::<f64>().ok();
            }
            2 | 4 => {
                let number = f64::from_le_bytes(bytes.try_into().map_err(|_| Outcome::Damaged)?);
                if flag == 2 {
                    double = Some(number);
                } else {
                    date = Some(number);
                }
            }
            _ => {
                let id = u64::from(u32::from_le_bytes(
                    bytes.try_into().map_err(|_| Outcome::Damaged)?,
                ));
                if flag == 8 {
                    string_id = Some(id);
                } else {
                    rich_id = Some(id);
                }
            }
        }
    }
    Ok(match cell[1] {
        2 | 7 | 10 => decimal
            .or(double)
            .filter(|n| n.is_finite())
            .map(|n| n.to_string().into()),
        3 => string_id
            .and_then(|id| strings.get(&id))
            .map(|s| Cow::Borrowed(s.as_ref())),
        5 => date
            .filter(|n| n.is_finite())
            .and_then(|seconds| (seconds as i64).checked_add(978_307_200))
            .and_then(|epoch| chrono::DateTime::from_timestamp(epoch, 0))
            .map(|date| date.format("%Y-%m-%d").to_string().into()),
        6 => Some(
            if double.unwrap_or(0.) > 0. {
                "TRUE"
            } else {
                "FALSE"
            }
            .into(),
        ),
        9 => rich_id
            .and_then(|id| rich.get(&id))
            .map(|s| Cow::Borrowed(s.as_ref())),
        _ => None,
    })
}
