//! Prune published manifests before collecting unreferenced objects. The
//! caller holds the History write lock throughout capture and retention.
use super::{Checkpoint, child_dir, file_at, filenames, optional, valid_hash};
use chrono::{DateTime, NaiveDateTime, SecondsFormat};
use rustix::fs::{self, AtFlags, FileType};
use std::{
    collections::HashSet,
    env,
    io::{self, Read},
    os::fd::OwnedFd,
};

fn limit() -> usize {
    env::var("AMPLEFILE_HISTORY_MAX_CHECKPOINTS")
        .ok()
        .and_then(|value| value.trim().parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value >= 2.0)
        .map_or(100, |value| value.min(500.0) as usize)
}

struct Entry {
    name: String,
    created_at: String,
    hashes: Option<HashSet<String>>,
}

fn entry(dir: &OwnedFd, name: String) -> Entry {
    let mut created_at = crate::history::checkpoint_second(&name)
        .and_then(|second| NaiveDateTime::parse_from_str(second, "%Y%m%d%H%M%S").ok())
        .map(|time| time.and_utc())
        .or_else(|| {
            let stat = fs::statat(dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW).ok()?;
            DateTime::from_timestamp(stat.st_mtime as i64, stat.st_mtime_nsec as u32)
        })
        .unwrap_or(DateTime::UNIX_EPOCH)
        .to_rfc3339_opts(SecondsFormat::Millis, true);
    let mut hashes = None;
    if let Ok(mut file) = file_at(dir, &name) {
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_ok() {
            match serde_json::from_slice::<Checkpoint>(&bytes) {
                Ok(checkpoint) if checkpoint.schema_version == "0.2.0" => {
                    created_at = checkpoint.summary.created_at;
                    hashes = Some(
                        checkpoint
                            .files
                            .into_iter()
                            .map(|file| file.hash_sha256.to_lowercase())
                            .collect(),
                    );
                }
                _ => {
                    // A damaged but readable manifest still protects every
                    // digest it names. An unreadable one prevents collection.
                    hashes = Some(
                        bytes
                            .split(|byte| !byte.is_ascii_hexdigit())
                            .flat_map(|part| part.as_chunks::<64>().0)
                            .filter_map(|part| std::str::from_utf8(part).ok())
                            .map(str::to_ascii_lowercase)
                            .collect(),
                    );
                }
            }
        }
    }
    Entry {
        name,
        created_at,
        hashes,
    }
}

pub(super) fn prune(history: &OwnedFd, dir: &OwnedFd, published: &str) -> io::Result<()> {
    let names: Vec<_> = filenames(dir)?
        .into_iter()
        .filter(|name| name.ends_with(".json"))
        .collect();
    let limit = limit();
    if names.len() <= limit {
        return Ok(());
    }
    let mut entries: Vec<_> = names.into_iter().map(|name| entry(dir, name)).collect();
    entries.sort_by(|left, right| {
        (right.name == published)
            .cmp(&(left.name == published))
            .then_with(|| right.created_at.cmp(&left.created_at))
            .then_with(|| right.name.cmp(&left.name))
    });
    for old in entries.drain(limit..) {
        fs::unlinkat(dir, old.name.as_str(), AtFlags::empty())?;
    }
    fs::fsync(dir)?;
    // Only the retained manifests can keep objects alive. An unreadable
    // retained manifest still counts toward the bound and blocks this sweep.
    if let Some(unreadable) = entries.iter().find(|entry| entry.hashes.is_none()) {
        eprintln!(
            "History could not read restore point {}; unused saved content is not cleaned up until retention drops it.",
            unreadable.name
        );
        return Ok(());
    }
    let referenced: HashSet<_> = entries
        .into_iter()
        .filter_map(|entry| entry.hashes)
        .flatten()
        .collect();
    let Some(objects) = optional(child_dir(history, "objects"))? else {
        return Ok(());
    };
    for name in filenames(&objects)?
        .into_iter()
        .filter(|name| name.len() == 2 && name.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        let Ok(prefix) = child_dir(&objects, &name) else {
            continue;
        };
        for suffix in filenames(&prefix)? {
            let hash = format!("{name}{suffix}");
            if valid_hash(&hash)
                && !referenced.contains(&hash)
                && fs::statat(&prefix, suffix.as_str(), AtFlags::SYMLINK_NOFOLLOW).is_ok_and(
                    |info| FileType::from_raw_mode(info.st_mode) == FileType::RegularFile,
                )
            {
                fs::unlinkat(&prefix, suffix.as_str(), AtFlags::empty())?;
            }
        }
        fs::fsync(&prefix)?;
        match fs::unlinkat(&objects, name.as_str(), AtFlags::REMOVEDIR) {
            Ok(()) | Err(rustix::io::Errno::NOTEMPTY) => {}
            Err(error) => return Err(error.into()),
        }
    }
    fs::fsync(&objects)?;
    Ok(())
}
