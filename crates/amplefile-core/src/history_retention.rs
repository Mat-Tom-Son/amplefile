//! Prune published manifests before collecting unreferenced objects. The
//! caller holds the History write lock throughout capture and retention.
use super::{Checkpoint, child_dir, date, file_at, filenames, optional, valid_hash};
use chrono::{NaiveDateTime, SecondsFormat};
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
        .map(|time| time.and_utc().to_rfc3339_opts(SecondsFormat::Millis, true));
    let mut hashes = None;
    if let Ok(mut file) = file_at(dir, &name) {
        if created_at.is_none() {
            created_at = file
                .metadata()
                .and_then(|info| info.modified())
                .ok()
                .map(date);
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_ok() {
            match serde_json::from_slice::<Checkpoint>(&bytes) {
                Ok(checkpoint) if checkpoint.schema_version == "0.2.0" => {
                    created_at = Some(checkpoint.summary.created_at);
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
                            .flat_map(|part| part.chunks_exact(64))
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
        created_at: created_at.unwrap_or_default(),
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
    // Preserve unreadable manifests, even beyond the bound. Removing one
    // would let the next sweep collect blobs whose references we never saw.
    if entries.iter().any(|entry| entry.hashes.is_none()) {
        return Ok(());
    }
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
    let Some(referenced) = entries
        .into_iter()
        .map(|entry| entry.hashes)
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(());
    };
    let referenced: HashSet<_> = referenced.into_iter().flatten().collect();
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
