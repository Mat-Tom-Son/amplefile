use crate::{
    connect::state_key,
    portable::{child_dir, file_at, filenames, optional, root_dir},
};
use serde::{
    Deserialize, Serialize,
    de::{self, IgnoredAny, SeqAccess, Visitor},
};
use std::{fmt, io::BufReader, os::fd::OwnedFd, path::Path};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointSummary {
    pub checkpoint_id: String,
    pub created_at: String,
    pub label: Option<String>,
    pub reason: String,
    pub scope: String,
    pub file_count: u64,
    pub total_bytes: u64,
    #[serde(skip)]
    pub skipped_file_count: u64,
}

// Streaming over entries avoids allocating the captured file table just to
// show a History row. Missing or malformed tables are damaged manifests.
fn table_count<'de, D: de::Deserializer<'de>>(de: D) -> Result<u64, D::Error> {
    struct Table;
    impl<'de> Visitor<'de> for Table {
        type Value = u64;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a History file table")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut entries: A) -> Result<u64, A::Error> {
            let mut count = 0;
            while entries.next_element::<IgnoredAny>()?.is_some() {
                count += 1;
            }
            Ok(count)
        }
    }
    de.deserialize_seq(Table)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    schema_version: String,
    #[serde(rename = "files", deserialize_with = "table_count")]
    _files: u64,
    #[serde(default, rename = "skippedFiles", deserialize_with = "table_count")]
    skipped_file_count: u64,
    // Explicit fields here keep serde from buffering unrecognized values
    // before deserializing a flattened row.
    checkpoint_id: String,
    created_at: String,
    label: Option<String>,
    reason: String,
    scope: String,
    file_count: u64,
    total_bytes: u64,
}

fn checkpoint_directory(state: &Path, root: &Path) -> crate::CoreResult<Option<OwnedFd>> {
    let get = || {
        let state = child_dir(&root_dir(state)?, "state")?;
        let dir = child_dir(&state, "connected-folders")?;
        let folder = child_dir(&dir, &state_key(root))?;
        child_dir(&child_dir(&folder, "history")?, "checkpoints")
    };
    optional(get().map_err(Into::into))
}

fn checkpoint_summary(dir: &OwnedFd, name: &str) -> Option<CheckpointSummary> {
    let file = file_at(dir, name).ok()?;
    let m: Manifest = serde_json::from_reader(BufReader::new(file)).ok()?;
    if m.schema_version != "0.2.0"
        || !m.checkpoint_id.strip_prefix("cp-").is_some_and(|id| {
            (10..=80).contains(&id.len())
                && id.bytes().all(|b| b == b'-' || b.is_ascii_alphanumeric())
        })
    {
        return None;
    }
    Some(CheckpointSummary {
        checkpoint_id: m.checkpoint_id,
        created_at: m.created_at,
        label: m.label,
        reason: m.reason,
        scope: m.scope,
        skipped_file_count: m.skipped_file_count,
        file_count: m.file_count,
        total_bytes: m.total_bytes,
    })
}

pub(crate) fn checkpoint_second(name: &str) -> Option<&str> {
    let (second, suffix) = name
        .strip_prefix("cp-")?
        .strip_suffix(".json")?
        .split_once('-')?;
    (second.len() == 14
        && second.bytes().all(|b| b.is_ascii_digit())
        && suffix.len() == 8
        && suffix.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some(second)
}

fn sort_checkpoints(rows: &mut [CheckpointSummary]) {
    rows.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.checkpoint_id.cmp(&a.checkpoint_id))
    });
}

pub fn list_checkpoints(state: &Path, root: &Path) -> crate::CoreResult<Vec<CheckpointSummary>> {
    let Some(dir) = checkpoint_directory(state, root)? else {
        return Ok(Vec::new());
    };
    let mut rows: Vec<_> = filenames(&dir)?
        .into_iter()
        .filter(|name| name.ends_with(".json"))
        .filter_map(|name| checkpoint_summary(&dir, &name))
        .collect();
    sort_checkpoints(&mut rows);
    Ok(rows)
}

/// Order current and released filenames by their UTC second before opening
/// manifests. Read the whole boundary second because filenames omit milliseconds.
pub fn list_recent_checkpoints(
    state: &Path,
    root: &Path,
    limit: usize,
) -> crate::CoreResult<Vec<CheckpointSummary>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let Some(dir) = checkpoint_directory(state, root)? else {
        return Ok(Vec::new());
    };
    let names = filenames(&dir)?
        .into_iter()
        .filter(|name| name.ends_with(".json"));
    Ok(recent_summaries(names, limit, |name| {
        checkpoint_summary(&dir, name)
    }))
}

fn recent_summaries(
    names: impl Iterator<Item = String>,
    limit: usize,
    mut summary: impl FnMut(&str) -> Option<CheckpointSummary>,
) -> Vec<CheckpointSummary> {
    let (mut dated, other): (Vec<_>, Vec<_>) =
        names.partition(|name| checkpoint_second(name).is_some());
    dated.sort_unstable_by(|a, b| b.cmp(a));
    let mut rows = Vec::new();
    let mut boundary = None;
    for name in &dated {
        let second = checkpoint_second(name);
        if rows.len() >= limit && second != boundary {
            break;
        }
        if let Some(row) = summary(name) {
            rows.push(row);
        }
        boundary = second;
    }
    rows.extend(other.iter().filter_map(|name| summary(name)));
    sort_checkpoints(&mut rows);
    rows.truncate(limit);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_listing_reads_through_ties_and_damaged_entries_then_stops() {
        let newest = "cp-20261208070000-00000001.json";
        let damaged = "cp-20261208070100-00000000.json";
        let older = "cp-20261208065959-00000001.json";
        let same_second = "cp-20261208070000-00000002.json";
        let legacy = "cp-legacy-checkpoint.json";
        let candidates = [older, same_second, legacy, damaged, newest];
        let mut opened = Vec::new();
        let rows = recent_summaries(candidates.into_iter().map(str::to_owned), 1, |name| {
            opened.push(name.to_owned());
            let created_at = match name {
                n if n == newest => "2026-12-08T07:00:00.999Z",
                n if n == same_second => "2026-12-08T07:00:00.001Z",
                n if n == legacy => "2026-12-08T06:58:00.000Z",
                _ => return None,
            };
            Some(CheckpointSummary {
                checkpoint_id: name.to_owned(),
                created_at: created_at.into(),
                label: None,
                reason: "manual".into(),
                scope: "full".into(),
                file_count: 0,
                total_bytes: 0,
                skipped_file_count: 0,
            })
        });
        assert_eq!(opened, [damaged, same_second, newest, legacy]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].checkpoint_id, newest);
    }
}
