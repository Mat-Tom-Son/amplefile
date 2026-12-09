//! Resolve the primary HEIF grid and its optional alpha image into AV1 items.
//! Item data stays borrowed unless an item has several extents.
use super::{
    avif::{PIXELS, take_box},
    contract::{DOCUMENT_BYTES, Outcome},
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ops::Range,
};

const RECORDS: usize = 200_000;
const ALPHA: &[u8] = b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0";

type Result<T> = std::result::Result<T, Outcome>;
type Kind = [u8; 4];

pub(super) struct Grid<'a> {
    pub width: u32,
    pub height: u32,
    pub rows: u32,
    pub columns: u32,
    pub tiles: Vec<Cow<'a, [u8]>>,
}

pub(super) enum Image<'a> {
    Grid(Grid<'a>),
    Frame(Cow<'a, [u8]>),
}

pub(super) struct Sources<'a> {
    pub color: Grid<'a>,
    pub alpha: Option<Image<'a>>,
    pub premultiplied: bool,
}

pub(super) fn read<'a>(file: &'a [u8], mut boxes: &'a [u8]) -> Result<Option<Sources<'a>>> {
    let mut budget = RECORDS;
    let mut meta = None;
    let mut media = Vec::new();
    while !boxes.is_empty() {
        charge(&mut budget, 1)?;
        let (kind, data) = take_box(&mut boxes).ok_or(Outcome::Damaged)?;
        match kind {
            b"meta" if meta.replace(data).is_some() => return Err(Outcome::Damaged),
            b"mdat" if !data.is_empty() => {
                let end = file.len() - boxes.len();
                media.push(end - data.len()..end);
            }
            _ => {}
        }
    }
    let Some(meta) = meta else { return Ok(None) };
    let (_, mut children) = full_box(meta, 0)?;
    let mut parts = HashMap::new();
    while !children.is_empty() {
        charge(&mut budget, 1)?;
        let (kind, data) = take_box(&mut children).ok_or(Outcome::Damaged)?;
        if matches!(
            kind,
            b"pitm" | b"iinf" | b"iloc" | b"iref" | b"iprp" | b"idat"
        ) && parts.insert(kind, data).is_some()
        {
            return Err(Outcome::Damaged);
        }
    }
    let part = |kind: &[u8]| parts.get(kind).copied().ok_or(Outcome::Damaged);
    let (version, tail) = full_box(part(b"pitm")?, 1)?;
    let primary = Input(tail).id(version != 0)?;
    let kinds = item_kinds(part(b"iinf")?, &mut budget)?;
    if kinds.get(&primary) != Some(b"grid") {
        return Ok(None);
    }

    let References {
        grids,
        auxiliary,
        premultiplied,
    } = references(part(b"iref")?, &mut budget)?;
    let mut alpha = None;
    if let Some(properties) = parts.get(b"iprp".as_slice()) {
        let alpha_items = alpha_items(properties, &mut budget)?;
        for &(from, to) in &auxiliary {
            if to == primary && alpha_items.contains(&from) && alpha.replace(from).is_some() {
                return Err(Outcome::Damaged);
            }
        }
    }
    let mut items = Items {
        file,
        media,
        inline: parts.get(b"idat".as_slice()).copied(),
        kinds,
        locations: locations(part(b"iloc")?, &mut budget)?,
        grids,
        remaining: DOCUMENT_BYTES,
    };
    let color = items.grid(primary)?;
    let alpha_image = match alpha {
        Some(id) if items.kinds.get(&id) == Some(b"grid") => Some(Image::Grid(items.grid(id)?)),
        Some(id) => Some(Image::Frame(items.frame(id)?)),
        None => None,
    };
    Ok(Some(Sources {
        color,
        alpha: alpha_image,
        premultiplied: alpha.is_some_and(|id| premultiplied.contains(&(primary, id))),
    }))
}

fn charge(budget: &mut usize, count: usize) -> Result<()> {
    *budget = budget.checked_sub(count).ok_or(Outcome::TooLarge)?;
    Ok(())
}

fn full_box(bytes: &[u8], max_version: u8) -> Result<(u8, &[u8])> {
    let [version, _, _, _, rest @ ..] = bytes else {
        return Err(Outcome::Damaged);
    };
    if *version > max_version {
        return Err(Outcome::Damaged);
    }
    Ok((*version, rest))
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(len).ok_or(Outcome::Damaged)?;
        self.0 = tail;
        Ok(head)
    }

    fn uint(&mut self, len: usize) -> Result<u64> {
        let bytes = self.take(len)?;
        Ok(bytes.iter().fold(0, |n, &b| (n << 8) | u64::from(b)))
    }

    fn id(&mut self, wide: bool) -> Result<u32> {
        Ok(self.uint(if wide { 4 } else { 2 })? as u32)
    }

    fn finish(self) -> Result<()> {
        self.0.is_empty().then_some(()).ok_or(Outcome::Damaged)
    }

    fn check_records(&self, count: usize, min_width: usize, budget: &mut usize) -> Result<()> {
        if count > self.0.len() / min_width {
            return Err(Outcome::Damaged);
        }
        charge(budget, count)
    }
}

fn item_kinds(bytes: &[u8], budget: &mut usize) -> Result<HashMap<u32, Kind>> {
    let (version, bytes) = full_box(bytes, 1)?;
    let mut input = Input(bytes);
    let count = input.id(version != 0)? as usize;
    input.check_records(count, 8, budget)?;
    let mut items = HashMap::new();
    for _ in 0..count {
        let (b"infe", bytes) = take_box(&mut input.0).ok_or(Outcome::Damaged)? else {
            return Err(Outcome::Damaged);
        };
        let (version, bytes) = full_box(bytes, 3)?;
        if version < 2 {
            continue;
        }
        let mut entry = Input(bytes);
        let id = entry.id(version == 3)?;
        entry.take(2)?; // item_protection_index
        let kind = entry.take(4)?.try_into().map_err(|_| Outcome::Damaged)?;
        if items.insert(id, kind).is_some() {
            return Err(Outcome::Damaged);
        }
    }
    input.finish()?;
    Ok(items)
}

#[derive(Default)]
struct References {
    grids: HashMap<u32, Vec<u32>>,
    auxiliary: Vec<(u32, u32)>,
    premultiplied: HashSet<(u32, u32)>,
}

fn references(bytes: &[u8], budget: &mut usize) -> Result<References> {
    let (version, mut boxes) = full_box(bytes, 1)?;
    let wide = version == 1;
    let mut refs = References::default();
    while !boxes.is_empty() {
        charge(budget, 1)?;
        let (kind, bytes) = take_box(&mut boxes).ok_or(Outcome::Damaged)?;
        if !matches!(kind, b"dimg" | b"auxl" | b"prem") {
            continue;
        }
        let mut input = Input(bytes);
        let from = input.id(wide)?;
        let count = input.uint(2)? as usize;
        input.check_records(count, if wide { 4 } else { 2 }, budget)?;
        let mut tiles = Vec::new();
        for _ in 0..count {
            let to = input.id(wide)?;
            if from == to {
                return Err(Outcome::Damaged);
            }
            match kind {
                b"dimg" => tiles.push(to),
                b"auxl" => refs.auxiliary.push((from, to)),
                _ => {
                    refs.premultiplied.insert((from, to));
                }
            }
        }
        input.finish()?;
        if kind == b"dimg" && refs.grids.insert(from, tiles).is_some() {
            return Err(Outcome::Damaged);
        }
    }
    Ok(refs)
}

fn alpha_items(mut boxes: &[u8], budget: &mut usize) -> Result<HashSet<u32>> {
    let mut properties = None;
    let mut associations = Vec::new();
    while !boxes.is_empty() {
        charge(budget, 1)?;
        let (kind, data) = take_box(&mut boxes).ok_or(Outcome::Damaged)?;
        match kind {
            b"ipco" if properties.replace(data).is_some() => return Err(Outcome::Damaged),
            b"ipma" => associations.push(data),
            _ => {}
        }
    }
    let mut properties = properties.ok_or(Outcome::Damaged)?;
    let mut index = 0;
    let mut alpha = HashSet::new();
    while !properties.is_empty() {
        charge(budget, 1)?;
        index += 1;
        let (kind, data) = take_box(&mut properties).ok_or(Outcome::Damaged)?;
        if kind == b"auxC" && full_box(data, 0)?.1.starts_with(ALPHA) {
            alpha.insert(index);
        }
    }
    let mut items = HashSet::new();
    for bytes in associations {
        let (version, rest) = full_box(bytes, 1)?;
        let wide = version == 1;
        let long_index = bytes[3] & 1 != 0;
        let (index_width, mask) = if long_index { (2, 0x7fff) } else { (1, 0x7f) };
        let mut input = Input(rest);
        let count = input.uint(4)? as usize;
        input.check_records(count, if wide { 5 } else { 3 }, budget)?;
        for _ in 0..count {
            let item = input.id(wide)?;
            let count = input.uint(1)? as usize;
            input.check_records(count, index_width, budget)?;
            for _ in 0..count {
                let property = input.uint(index_width)? & mask;
                if alpha.contains(&property) {
                    items.insert(item);
                }
            }
        }
        input.finish()?;
    }
    Ok(items)
}

struct Location {
    method: u64,
    external: bool,
    extents: Vec<(usize, usize)>,
}

fn locations(bytes: &[u8], budget: &mut usize) -> Result<HashMap<u32, Location>> {
    let (version, bytes) = full_box(bytes, 2)?;
    let mut input = Input(bytes);
    let &[sizes, bases] = input.take(2)? else {
        return Err(Outcome::Damaged);
    };
    let offset_width = usize::from(sizes >> 4);
    let length_width = usize::from(sizes & 15);
    let base_width = usize::from(bases >> 4);
    let index_width = if version == 0 {
        0
    } else {
        usize::from(bases & 15)
    };
    if [offset_width, length_width, base_width, index_width]
        .into_iter()
        .any(|width| width > 8)
    {
        return Err(Outcome::Damaged);
    }
    let count = input.id(version == 2)? as usize;
    input.check_records(count, 6, budget)?;
    let mut items = HashMap::new();
    for _ in 0..count {
        let id = input.id(version == 2)?;
        let method = if version == 0 { 0 } else { input.uint(2)? };
        let external = input.uint(2)? != 0;
        let base = input.uint(base_width)?;
        let count = input.uint(2)? as usize;
        let extent_width = offset_width + length_width + index_width;
        if extent_width == 0 {
            charge(budget, count)?;
        } else {
            input.check_records(count, extent_width, budget)?;
        }
        let mut extents = Vec::new();
        for _ in 0..count {
            input.take(index_width)?;
            let offset = input.uint(offset_width)?;
            let length = input.uint(length_width)?;
            let start = base
                .checked_add(offset)
                .and_then(|n| usize::try_from(n).ok())
                .ok_or(Outcome::Damaged)?;
            let length = usize::try_from(length).map_err(|_| Outcome::Damaged)?;
            extents.push((start, length));
        }
        if items
            .insert(
                id,
                Location {
                    method,
                    external,
                    extents,
                },
            )
            .is_some()
        {
            return Err(Outcome::Damaged);
        }
    }
    input.finish()?;
    Ok(items)
}

struct Items<'a> {
    file: &'a [u8],
    media: Vec<Range<usize>>,
    inline: Option<&'a [u8]>,
    kinds: HashMap<u32, Kind>,
    locations: HashMap<u32, Location>,
    grids: HashMap<u32, Vec<u32>>,
    remaining: usize,
}

impl<'a> Items<'a> {
    fn frame(&mut self, id: u32) -> Result<Cow<'a, [u8]>> {
        if self.kinds.get(&id) != Some(b"av01") {
            return Err(Outcome::Damaged);
        }
        self.data(id)
    }

    fn grid(&mut self, id: u32) -> Result<Grid<'a>> {
        let descriptor = self.data(id)?;
        let [0, flags @ 0..=1, rows, columns, dimensions @ ..] = descriptor.as_ref() else {
            return Err(Outcome::Damaged);
        };
        let rows = u32::from(*rows) + 1;
        let columns = u32::from(*columns) + 1;
        let mut input = Input(dimensions);
        let width = input.id(*flags == 1)?;
        let height = input.id(*flags == 1)?;
        input.finish()?;
        if !width
            .checked_mul(height)
            .is_some_and(|pixels| (1..=PIXELS).contains(&pixels))
        {
            return Err(Outcome::Damaged);
        }
        let ids = self.grids.remove(&id).ok_or(Outcome::Damaged)?;
        if ids.len() != (rows * columns) as usize {
            return Err(Outcome::Damaged);
        }
        let tiles = ids
            .into_iter()
            .map(|id| self.frame(id))
            .collect::<Result<Vec<_>>>()?;
        Ok(Grid {
            width,
            height,
            rows,
            columns,
            tiles,
        })
    }

    fn data(&mut self, id: u32) -> Result<Cow<'a, [u8]>> {
        // Removing the location also rejects aliases across both image planes.
        let location = self.locations.remove(&id).ok_or(Outcome::Damaged)?;
        if location.external || location.extents.is_empty() {
            return Err(Outcome::Damaged);
        }
        let mut pieces = Vec::new();
        let mut total = 0;
        for (start, size) in location.extents {
            let (source, end) = match location.method {
                0 => {
                    let i = self.media.partition_point(|range| range.end <= start);
                    let range = self
                        .media
                        .get(i)
                        .filter(|range| range.contains(&start))
                        .ok_or(Outcome::Damaged)?;
                    (self.file, range.end)
                }
                1 => {
                    let data = self.inline.ok_or(Outcome::Damaged)?;
                    (data, data.len())
                }
                _ => return Err(Outcome::Damaged),
            };
            let end = if size == 0 {
                end
            } else {
                start
                    .checked_add(size)
                    .filter(|&n| n <= end)
                    .ok_or(Outcome::Damaged)?
            };
            let data = source
                .get(start..end)
                .filter(|data| !data.is_empty())
                .ok_or(Outcome::Damaged)?;
            charge(&mut self.remaining, data.len())?;
            total += data.len();
            pieces.push(data);
        }
        if let [data] = pieces.as_slice() {
            return Ok(Cow::Borrowed(data));
        }
        let mut data = Vec::with_capacity(total);
        for piece in pieces {
            data.extend_from_slice(piece);
        }
        Ok(Cow::Owned(data))
    }
}
