//! Text in Word and PowerPoint compound files. Byte offsets are relative to
//! their own streams, never to the input file.
use super::{
    contract::{DOCUMENT_BYTES, Outcome, Report},
    text_report::TextReport,
};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
    ops::Range,
};

type Compound<'a> = cfb::CompoundFile<Cursor<&'a [u8]>>;

fn stream(file: &mut Compound<'_>, name: &str) -> Result<Vec<u8>, Outcome> {
    let input = file.open_stream(name).map_err(|_| Outcome::Damaged)?;
    if input.len() > DOCUMENT_BYTES as u64 {
        return Err(Outcome::Damaged);
    }
    let mut bytes = Vec::new();
    input
        .take(DOCUMENT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Outcome::Damaged)?;
    Ok(bytes)
}

fn word(bytes: &[u8]) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(..2)?.try_into().ok()?))
}
fn dword(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..)?.get(..4)?.try_into().ok()?,
    ))
}

pub fn read(bytes: &[u8], format: &str) -> Result<Report, Outcome> {
    let mut compound = Compound::open(Cursor::new(bytes)).map_err(|_| Outcome::Damaged)?;
    let mut text = TextReport::default();
    if format == "doc" {
        read_word(&mut compound, &mut text)?;
    } else {
        read_deck(&mut compound, &mut text)?;
    }
    Ok(text.finish())
}

fn read_word(file: &mut Compound<'_>, out: &mut TextReport) -> Result<(), Outcome> {
    let body = stream(file, "WordDocument")?;
    let magic = word(&body).ok_or(Outcome::Damaged)?;
    if !matches!(magic, 0xa5ec | 0xa5dc) {
        return Err(Outcome::Damaged);
    }
    let version = word(body.get(2..).ok_or(Outcome::Damaged)?).ok_or(Outcome::Damaged)?;
    let flags = word(body.get(10..).ok_or(Outcome::Damaged)?).ok_or(Outcome::Damaged)?;
    if flags & 0x0100 != 0 {
        return Err(Outcome::Locked);
    }
    let newer = magic == 0xa5ec && version >= 0xc1;
    let language = if flags & 0x4000 != 0 {
        body.get(60..).and_then(word).filter(|&id| id != 0)
    } else {
        None
    }
    .or_else(|| body.get(6..).and_then(word))
    .unwrap_or_default();
    let encoding = word_encoding(language);
    let mut fields = Fields::default();
    if newer && dword(&body, 422).is_some_and(|len| len > 0) {
        let (preferred, other) = if flags & 0x0200 != 0 {
            ("1Table", "0Table")
        } else {
            ("0Table", "1Table")
        };
        let table = stream(
            file,
            if file.is_stream(preferred) {
                preferred
            } else {
                other
            },
        )?;
        word_pieces(&body, &table, encoding, &mut fields, out).ok_or(Outcome::Damaged)?;
    } else {
        let start = dword(&body, 24).ok_or(Outcome::Damaged)? as usize;
        let end = dword(&body, 28).ok_or(Outcome::Damaged)? as usize;
        let contiguous = body.get(start..end).ok_or(Outcome::Damaged)?;
        append_word(
            encoding.decode_without_bom_handling(contiguous).0.chars(),
            &mut fields,
            out,
        )
        .ok_or(Outcome::Damaged)?;
    }
    Ok(())
}

fn word_encoding(language: u16) -> &'static encoding_rs::Encoding {
    use encoding_rs::*;
    match language & 0x03ff {
        0x01 => WINDOWS_1256,
        0x04 if matches!(language, 0x0404 | 0x0c04 | 0x1404) => BIG5,
        0x04 => GBK,
        0x05 | 0x0e | 0x15 | 0x18 | 0x1a | 0x1b | 0x24 => WINDOWS_1250,
        0x02 | 0x19 | 0x22 | 0x23 | 0x2f | 0x3f | 0x40 | 0x44 | 0x50 => WINDOWS_1251,
        0x08 => WINDOWS_1253,
        0x0d => WINDOWS_1255,
        0x11 => SHIFT_JIS,
        0x12 => EUC_KR,
        0x1e => WINDOWS_874,
        0x1f => WINDOWS_1254,
        0x25..=0x27 => WINDOWS_1257,
        0x2a => WINDOWS_1258,
        _ => WINDOWS_1252,
    }
}

fn word_pieces(
    body: &[u8],
    table: &[u8],
    encoding: &'static encoding_rs::Encoding,
    fields: &mut Fields,
    out: &mut TextReport,
) -> Option<()> {
    // FibRgFcLcb97 has its CLX pair at index 33. In a Word 97 or newer
    // FIB the preceding FibRgW and FibRgLw blocks place it at byte 418.
    let start = dword(body, 418)? as usize;
    let len = dword(body, 422)? as usize;
    let mut clx = table.get(start..)?.get(..len)?;
    while clx.first() == Some(&1) {
        let len = word(clx.get(1..)?)? as usize;
        clx = clx.get(3 + len..)?;
    }
    if clx.first() != Some(&2) {
        return None;
    }
    let len = dword(clx, 1)? as usize;
    let plc = clx.get(5..)?.get(..len)?;
    let count = len.checked_sub(4)? / 12;
    if count == 0 || len != 12 * count + 4 || dword(plc, 0)? != 0 {
        return None;
    }
    let last = dword(plc, count * 4)?;
    let mut stories = word_stories(body, table, last)?.into_iter().peekable();
    for i in 0..count {
        if out.truncated() {
            break;
        }
        let from = dword(plc, i * 4)?;
        let to = dword(plc, (i + 1) * 4)?;
        let length = to.checked_sub(from)? as usize;
        let fc = dword(plc, (count + 1) * 4 + i * 8 + 2)?;
        let compressed = fc & (1 << 30) != 0;
        let offset = (fc & 0x3fff_ffff) as usize;
        let (offset, stride) = if compressed {
            (offset / 2, 1)
        } else {
            (offset, 2)
        };
        let data = body.get(offset..)?.get(..length.checked_mul(stride)?)?;
        while !out.truncated()
            && let Some(story) = stories.peek().filter(|story| story.start < to)
        {
            let first = story.start.max(from);
            let end = story.end.min(to);
            if first < end {
                if first == story.start {
                    *fields = Fields::default();
                    out.paragraph();
                }
                let text =
                    data.get((first - from) as usize * stride..(end - from) as usize * stride)?;
                if compressed {
                    append_word(
                        encoding.decode_without_bom_handling(text).0.chars(),
                        fields,
                        out,
                    )?;
                } else {
                    append_word(utf16(text), fields, out)?;
                }
            }
            if story.end > to {
                break;
            }
            stories.next();
        }
    }
    Some(())
}

fn word_stories(body: &[u8], table: &[u8], last: u32) -> Option<Vec<Range<u32>>> {
    let main = dword(body, 76)?;
    if main > last {
        return None;
    }
    let mut stories = Vec::new();
    stories.push(0..main);
    // FibRgLw stores the story lengths in CP order. The note PLCs provide
    // ranges relative to the start of the footnote or endnote story.
    let endnote_base = (80..=92)
        .step_by(4)
        .try_fold(main, |cp, offset| cp.checked_add(dword(body, offset)?))?;
    for (base, length, refs, texts) in [
        (main, dword(body, 80)?, 170, 178),
        (endnote_base, dword(body, 96)?, 522, 530),
    ] {
        if length == 0 {
            continue;
        }
        let get_plc = |offset| {
            let start = dword(body, offset)? as usize;
            let length = dword(body, offset + 4)? as usize;
            table.get(start..)?.get(..length)
        };
        let Some(refs) = get_plc(refs).filter(|refs| refs.len() >= 10) else {
            continue;
        };
        let Some(texts) = get_plc(texts) else {
            continue;
        };
        let count = ((refs.len() - 4) / 6).min(texts.len().saturating_sub(4) / 4);
        let mut previous = 0;
        for i in 0..count {
            let from = dword(texts, i * 4)?;
            let to = dword(texts, (i + 1) * 4)?;
            if from < previous || to < from || to > length || base.checked_add(to)? > last {
                return None;
            }
            stories.push(base + from..base + to);
            previous = to;
        }
    }
    Some(stories)
}

fn utf16(bytes: &[u8]) -> impl Iterator<Item = char> + '_ {
    char::decode_utf16(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes),
    )
    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
}

#[derive(Default)]
struct Fields {
    results: Vec<bool>,
    hidden: usize,
}

fn append_word(
    chars: impl Iterator<Item = char>,
    fields: &mut Fields,
    out: &mut TextReport,
) -> Option<()> {
    for c in chars {
        match c {
            '\u{13}' => {
                if fields.results.len() == 64 {
                    return None;
                }
                fields.results.push(false);
                fields.hidden += 1;
            }
            '\u{14}' => {
                if let Some(result) = fields.results.last_mut()
                    && !*result
                {
                    *result = true;
                    fields.hidden -= 1;
                }
            }
            '\u{15}' => {
                if fields.results.pop() == Some(false) {
                    fields.hidden -= 1;
                }
            }
            _ if fields.hidden != 0 => {}
            '\x07' => out.push(" | "),
            '\r' => out.paragraph(),
            '\x0b' | '\x0c' => out.push("\n"),
            c if !c.is_control() || matches!(c, '\n' | '\t') => {
                out.push(c.encode_utf8(&mut [0; 4]))
            }
            _ => {}
        }
        if out.truncated() {
            break;
        }
    }
    Some(())
}

struct Record<'a> {
    options: u16,
    kind: u16,
    payload: &'a [u8],
}
impl<'a> Record<'a> {
    fn next(input: &mut &'a [u8]) -> Option<Self> {
        let options = word(input)?;
        let kind = word(input.get(2..)?)?;
        let len = dword(input, 4)? as usize;
        let (payload, remaining) = input.get(8..)?.split_at_checked(len)?;
        *input = remaining;
        Some(Self {
            options,
            kind,
            payload,
        })
    }

    fn instance(&self) -> u16 {
        self.options >> 4
    }
    fn container(&self) -> bool {
        self.options & 0xf == 0xf
    }
}

fn read_deck(file: &mut Compound<'_>, out: &mut TextReport) -> Result<(), Outcome> {
    let deck = stream(file, "PowerPoint Document")?;
    let user = if file.is_stream("Current User") {
        stream(file, "Current User")?
    } else {
        Vec::new()
    };
    if dword(&user, 12) == Some(0xf3d1_c4df) {
        return Err(Outcome::Locked);
    }
    if let Some((persist, document)) = active_document(&deck, &user) {
        let mut lists = document;
        let mut visited = HashSet::new();
        while !out.truncated()
            && let Some(list) = Record::next(&mut lists)
        {
            if list.kind != 4080 || !matches!(list.instance(), 0 | 2) {
                continue;
            }
            let kind = if list.instance() == 0 { 1006 } else { 1008 };
            let mut records = list.payload;
            let mut slide = None;
            let mut duplicate = false;
            while !out.truncated()
                && let Some(record) = Record::next(&mut records)
            {
                if record.kind == 1011 {
                    read_slide(&deck, slide, kind, out)?;
                    slide = dword(record.payload, 0).and_then(|id| persist.get(&id).copied());
                    duplicate = slide.is_some_and(|offset| {
                        deck.get(offset..).and_then(|data| word(data.get(2..)?)) == Some(kind)
                            && !visited.insert(offset)
                    });
                    if duplicate {
                        slide = None;
                    }
                } else if !duplicate {
                    read_shape(record, out)?;
                }
            }
            read_slide(&deck, slide, kind, out)?;
        }
    } else {
        // Some older decks have no usable edit directory. Walk their live text
        // records in file order, excluding master and thumbnail content.
        read_records(&deck, out, 0)?;
    }
    Ok(())
}

fn active_document<'a>(deck: &'a [u8], user: &[u8]) -> Option<(HashMap<u32, usize>, &'a [u8])> {
    let mut offset = dword(user, 16)? as usize;
    let mut persist = HashMap::new();
    let mut root = None;
    for _ in 0..100 {
        if offset == 0 {
            break;
        }
        let edit = Record::next(&mut deck.get(offset..)?)?;
        if edit.kind != 4085 {
            return None;
        }
        root = root.or_else(|| dword(edit.payload, 16));
        let directory = dword(edit.payload, 12)? as usize;
        let record = Record::next(&mut deck.get(directory..)?)?;
        if record.kind == 6002 {
            let mut runs = record.payload;
            while !runs.is_empty() {
                let header = dword(runs, 0)?;
                let id = header & 0x000f_ffff;
                let count = (header >> 20) as usize;
                runs = runs.get(4..)?;
                for i in 0..count {
                    persist
                        .entry(id + i as u32)
                        .or_insert(dword(runs, i * 4)? as usize);
                }
                runs = runs.get(count * 4..)?;
            }
        }
        let previous = dword(edit.payload, 8)? as usize;
        if previous >= offset {
            break;
        }
        offset = previous;
    }
    let document = Record::next(&mut deck.get(*persist.get(&root?)?..)?)?;
    (document.kind == 1000).then_some((persist, document.payload))
}

fn read_slide(
    deck: &[u8],
    slide: Option<usize>,
    kind: u16,
    out: &mut TextReport,
) -> Result<(), Outcome> {
    if out.truncated() {
        return Ok(());
    }
    if let Some(record) = slide.and_then(|offset| Record::next(&mut deck.get(offset..)?))
        && record.kind == kind
    {
        read_records(record.payload, out, 0)?;
    }
    out.paragraph();
    Ok(())
}

fn read_records(mut data: &[u8], out: &mut TextReport, depth: usize) -> Result<(), Outcome> {
    if depth > 64 {
        return Err(Outcome::Damaged);
    }
    while !data.is_empty() && !out.truncated() {
        let record = Record::next(&mut data).ok_or(Outcome::Damaged)?;
        if record.container() {
            match record.kind {
                12052 => return Err(Outcome::Locked),
                1016 | 4041 => {}
                4080 if record.instance() == 1 => {}
                _ => read_records(record.payload, out, depth + 1)?,
            }
        } else {
            read_shape(record, out)?;
        }
    }
    Ok(())
}

fn read_shape(record: Record<'_>, out: &mut TextReport) -> Result<(), Outcome> {
    match record.kind {
        3999 => out.paragraph(),
        4000 => {
            if !record.payload.len().is_multiple_of(2) {
                return Err(Outcome::Damaged);
            }
            append_slide(utf16(record.payload), out);
        }
        4008 => {
            append_slide(
                encoding_rs::WINDOWS_1252
                    .decode_without_bom_handling(record.payload)
                    .0
                    .chars(),
                out,
            );
        }
        12052 => return Err(Outcome::Locked),
        _ => {}
    }
    Ok(())
}

fn append_slide(chars: impl Iterator<Item = char>, out: &mut TextReport) {
    for c in chars {
        match c {
            '\r' => out.paragraph(),
            '\x0b' => out.push("\n"),
            c if !c.is_control() || matches!(c, '\n' | '\t') => {
                out.push(c.encode_utf8(&mut [0; 4]))
            }
            _ => {}
        }
        if out.truncated() {
            break;
        }
    }
}
