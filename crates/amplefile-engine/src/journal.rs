//! Read-only JSON Lines scans that tolerate malformed JSON. I/O and UTF-8
//! errors still reach the caller, and a valid final row needs no newline.
use serde_json::Value;
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    path::Path,
};

pub(super) fn read_rows(file: File) -> impl Iterator<Item = io::Result<Value>> {
    BufReader::new(file).lines().filter_map(|line| match line {
        Ok(text) => serde_json::from_str(&text).ok().map(Ok),
        Err(error) => Some(Err(error)),
    })
}

pub(super) fn open_rows(path: &Path) -> io::Result<impl Iterator<Item = io::Result<Value>>> {
    let file = match File::open(path) {
        Ok(file) => Some(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    Ok(file.into_iter().flat_map(read_rows))
}
