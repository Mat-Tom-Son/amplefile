//! Read-only JSON Lines scans that tolerate malformed JSON. I/O and UTF-8
//! errors still reach the caller, and a valid final row needs no newline.
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    path::Path,
};

/// Durable records use the native writer's sorted object keys independent of
/// serde_json feature unification with other workspace crates.
pub(super) fn canonical_json(record: &impl serde::Serialize) -> serde_json::Result<Value> {
    let mut value = serde_json::to_value(record)?;
    value.sort_all_objects();
    Ok(value)
}

pub(super) fn read_typed_rows<T: DeserializeOwned>(
    file: File,
) -> impl Iterator<Item = io::Result<T>> {
    BufReader::new(file).lines().filter_map(|line| match line {
        Ok(text) => serde_json::from_str(&text).ok().map(Ok),
        Err(error) => Some(Err(error)),
    })
}

pub(super) fn open_rows(
    path: &Path,
) -> crate::EngineResult<impl Iterator<Item = io::Result<Value>>> {
    open_typed_rows(path)
}

pub(super) fn open_typed_rows<T: DeserializeOwned>(
    path: &Path,
) -> crate::EngineResult<impl Iterator<Item = io::Result<T>>> {
    let file = match File::open(path) {
        Ok(file) => Some(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    Ok(file.into_iter().flat_map(read_typed_rows))
}
