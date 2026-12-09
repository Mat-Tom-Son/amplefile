//! Read the released renderer settings from a private in-memory snapshot of the
//! selected profile. Chromium's LevelDB is never opened for writing or locked.
use super::store::{PREFERENCES, PRESETS_FILE};
use serde_json::Value;
use std::{
    cell::RefCell,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
const MAX_STORE: u64 = 64 * 1024 * 1024;
const LIMIT: usize = 524_288;
const KEYS: [(&str, &str); 3] = [
    ("tour-done", "amplefile.file-manager.tour-done.v1"),
    (PREFERENCES, "amplefile.application-appearance.v1"),
    (PRESETS_FILE, "amplefile.appearance-presets.v1"),
];
#[derive(Clone, Default)]
struct Saved([Option<Value>; KEYS.len()]);
thread_local! {static CACHE:RefCell<Option<(PathBuf,Saved)>>=const{RefCell::new(None)};}
fn checked_error(e: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}
fn dom_string(raw: &[u8]) -> io::Result<String> {
    if raw.len() > LIMIT * 2 + 1 {
        return Err(checked_error("Saved appearance is too large."));
    }
    let (encoding, value) = raw
        .split_first()
        .ok_or_else(|| checked_error("Empty appearance value."))?;
    let text = match encoding {
        1 => value.iter().map(|&b| char::from(b)).collect(),
        0 if value.len() % 2 == 0 => String::from_utf16(
            &value
                .as_chunks::<2>()
                .0
                .iter()
                .map(|v| u16::from_le_bytes([v[0], v[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(checked_error)?,
        _ => return Err(checked_error("Unsupported local preference encoding.")),
    };
    if text.len() > LIMIT {
        return Err(checked_error("Saved appearance is too large."));
    }
    Ok(text)
}
fn read(state: &Path) -> io::Result<Saved> {
    use rustix::fs::{self as unix, AtFlags, FileType, Mode, OFlags};
    let parent = state.join("Local Storage");
    let path = parent.join("leveldb");
    if !fs::symlink_metadata(&parent).is_ok_and(|m| m.is_dir())
        || !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir())
    {
        return Ok(Saved::default());
    }
    let directory = unix::open(
        &path,
        OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let mut options = rusty_leveldb::in_memory();
    options.create_if_missing = false;
    options.paranoid_checks = true;
    let copy = Path::new("appearance");
    options.env.mkdir(copy).map_err(checked_error)?;
    let mut remaining = MAX_STORE;
    let mut files = 0;
    for item in unix::Dir::read_from(&directory)? {
        let item = item?;
        let Ok(name) = item.file_name().to_str() else {
            continue;
        };
        let sequence =
            |s: &str| !s.is_empty() && s.len() <= 24 && s.bytes().all(|b| b.is_ascii_digit());
        let keep = name == "CURRENT"
            || name.strip_prefix("MANIFEST-").is_some_and(sequence)
            || name
                .rsplit_once('.')
                .is_some_and(|(n, ext)| sequence(n) && matches!(ext, "log" | "ldb" | "sst"));
        if !keep {
            continue;
        }
        files += 1;
        if files > 1024 {
            return Err(checked_error(
                "The previous appearance store exceeds the migration limit.",
            ));
        }
        let fd = unix::openat(
            &directory,
            name,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let stat = unix::fstat(&fd)?;
        if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
            || stat.st_size < 0
            || stat.st_size as u64 > remaining
        {
            return Err(checked_error(
                "The previous appearance store exceeds the migration limit.",
            ));
        }
        let mut into = options
            .env
            .open_writable_file(&copy.join(name))
            .map_err(checked_error)?;
        let size = io::copy(&mut fs::File::from(fd).take(stat.st_size as u64), &mut into)?;
        into.flush()?;
        if size != stat.st_size as u64 {
            return Err(checked_error(
                "The previous appearance store changed while reading.",
            ));
        }
        let live = unix::statat(&directory, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if (
            live.st_dev,
            live.st_ino,
            live.st_size,
            live.st_mtime,
            live.st_mtime_nsec,
        ) != (
            stat.st_dev,
            stat.st_ino,
            stat.st_size,
            stat.st_mtime,
            stat.st_mtime_nsec,
        ) {
            return Err(checked_error(
                "The previous appearance store changed while reading.",
            ));
        }
        remaining -= size;
    }
    if files == 0 {
        return Ok(Saved::default());
    }
    let mut db = rusty_leveldb::DB::open(copy, options).map_err(checked_error)?;
    let mut saved = Saved::default();
    for (i, (_, key)) in KEYS.iter().enumerate() {
        let encoded = format!("_amplefile-desktop://app\0\x01{key}");
        if let Some(v) = db.get(encoded.as_bytes()) {
            saved.0[i] = Some(serde_json::from_str(&dom_string(&v)?)?);
        }
    }
    Ok(saved)
}
pub fn value(state: &Path, key: &str) -> io::Result<Option<Value>> {
    let i = KEYS
        .iter()
        .position(|r| r.0 == key)
        .ok_or_else(|| checked_error("Unknown appearance storage key."))?;
    CACHE.with_borrow_mut(|cached| {
        if !cached.as_ref().is_some_and(|(p, _)| p == state) {
            *cached = Some((state.to_owned(), read(state)?));
        }
        Ok(cached.as_ref().and_then(|(_, saved)| saved.0[i].clone()))
    })
}
