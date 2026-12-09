//! IWA uses raw Snappy blocks under a four-byte Apple header, followed by
//! length-prefixed ArchiveInfo messages and the payloads described by them.
use super::{
    contract::{DOCUMENT_BYTES, Outcome},
    office::{Archive, MAX_PART},
};
use std::collections::HashMap;

const MAX_OBJECTS: usize = 200_000;

pub fn components(archive: &mut Archive<'_>, names: Vec<String>) -> Result<Vec<Vec<u8>>, Outcome> {
    let mut remaining = DOCUMENT_BYTES;
    let mut components = Vec::new();
    for name in names {
        let compressed = archive.member(&name)?;
        let mut input = compressed.as_slice();
        let mut component = Vec::new();
        while !input.is_empty() {
            let header = take(&mut input, 4).ok_or(Outcome::Damaged)?;
            if header[0] != 0 {
                return Err(Outcome::Damaged);
            }
            let length = u32::from_le_bytes([header[1], header[2], header[3], 0]) as usize;
            let block = take(&mut input, length).ok_or(Outcome::Damaged)?;
            let size = snap::raw::decompress_len(block).map_err(|_| Outcome::Damaged)?;
            if size > remaining || size > MAX_PART - component.len() {
                return Err(Outcome::TooLarge);
            }
            let offset = component.len();
            component.resize(offset + size, 0);
            snap::raw::Decoder::new()
                .decompress(block, &mut component[offset..])
                .map_err(|_| Outcome::Damaged)?;
            remaining -= size;
        }
        components.push(component);
    }
    Ok(components)
}

#[derive(Clone, Copy)]
pub struct Object<'a> {
    pub kind: u64,
    pub order: usize,
    pub payload: Message<'a>,
}

pub type Objects<'a> = HashMap<u64, Object<'a>>;

pub fn objects(input: &[Vec<u8>]) -> Result<Objects<'_>, Outcome> {
    let mut objects = HashMap::new();
    let mut count = 0;
    for component in input {
        let mut bytes = component.as_slice();
        while !bytes.is_empty() {
            let header_len = length(&mut bytes).ok_or(Outcome::Damaged)?;
            let header = take(&mut bytes, header_len).ok_or(Outcome::Damaged)?;
            let header = Message::new(header)?;
            let id = header.number(1).ok_or(Outcome::Damaged)?;
            let mut messages = header.parts(2).peekable();
            if messages.peek().is_none() {
                return Err(Outcome::Damaged);
            }
            for (index, info) in messages.enumerate() {
                count += 1;
                if count > MAX_OBJECTS {
                    return Err(Outcome::TooLarge);
                }
                let info = Message::new(info)?;
                let kind = info.number(1).ok_or(Outcome::Damaged)?;
                let len = info
                    .number(3)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or(Outcome::Damaged)?;
                let data = take(&mut bytes, len).ok_or(Outcome::Damaged)?;
                if index == 0 && kind != 0 {
                    let payload = Message::new(data)?;
                    objects.entry(id).or_insert(Object {
                        kind,
                        order: count,
                        payload,
                    });
                }
            }
        }
    }
    if objects.is_empty() {
        return Err(Outcome::Damaged);
    }
    Ok(objects)
}

pub fn take<'a>(bytes: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    let (head, tail) = bytes.split_at_checked(len)?;
    *bytes = tail;
    Some(head)
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let b = *bytes.split_off_first()?;
        if shift == 63 && b > 1 {
            return None;
        }
        value |= u64::from(b & 127) << shift;
        if b < 128 {
            return Some(value);
        }
    }
    None
}

fn length(bytes: &mut &[u8]) -> Option<usize> {
    varint(bytes)?.try_into().ok()
}

enum Field<'a> {
    Number(u64),
    Bytes(&'a [u8]),
    Fixed64(u64),
    Fixed32,
}

fn field<'a>(bytes: &mut &'a [u8]) -> Option<(u64, Field<'a>)> {
    let key = varint(bytes)?;
    if key >> 3 == 0 || key >> 3 >= 1 << 29 {
        return None;
    }
    let value = match key & 7 {
        0 => Field::Number(varint(bytes)?),
        1 => Field::Fixed64(u64::from_le_bytes(take(bytes, 8)?.try_into().ok()?)),
        2 => {
            let len = length(bytes)?;
            Field::Bytes(take(bytes, len)?)
        }
        5 => {
            take(bytes, 4)?;
            Field::Fixed32
        }
        _ => return None,
    };
    Some((key >> 3, value))
}

#[derive(Clone, Copy)]
pub struct Message<'a>(&'a [u8]);

impl<'a> Message<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, Outcome> {
        let mut input = bytes;
        while !input.is_empty() {
            field(&mut input).ok_or(Outcome::Damaged)?;
        }
        Ok(Self(bytes))
    }

    fn fields(self) -> impl Iterator<Item = (u64, Field<'a>)> {
        let mut input = self.0;
        std::iter::from_fn(move || field(&mut input))
    }

    pub fn number(self, key: u64) -> Option<u64> {
        self.fields().find_map(|(id, value)| match value {
            Field::Number(n) if id == key => Some(n),
            _ => None,
        })
    }

    pub fn double(self, key: u64) -> Option<f64> {
        self.fields().find_map(|(id, value)| match value {
            Field::Fixed64(bits) if id == key => Some(f64::from_bits(bits)),
            _ => None,
        })
    }

    pub fn parts(self, key: u64) -> impl Iterator<Item = &'a [u8]> {
        self.fields().filter_map(move |(id, value)| match value {
            Field::Bytes(bytes) if id == key => Some(bytes),
            _ => None,
        })
    }

    pub fn bytes(self, key: u64) -> Option<&'a [u8]> {
        self.parts(key).next()
    }

    pub fn text(self, key: u64) -> Option<&'a str> {
        std::str::from_utf8(self.bytes(key)?).ok()
    }

    pub fn child(self, key: u64) -> Option<Self> {
        Self::new(self.bytes(key)?).ok()
    }

    pub fn refs(self, key: u64) -> impl Iterator<Item = u64> {
        self.parts(key)
            .filter_map(|bytes| Self::new(bytes).ok()?.number(1))
    }

    pub fn reference(self, key: u64) -> Option<u64> {
        self.refs(key).next()
    }
}
