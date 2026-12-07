use crate::{
    connect::state_key,
    portable::{child_dir, file_at, filenames, optional, root_dir},
};
use serde::{
    Deserialize, Serialize,
    de::{self, IgnoredAny, SeqAccess, Visitor},
};
use std::{
    fmt,
    io::{self, BufReader},
    path::Path,
};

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

pub fn list_checkpoints(state: &Path, root: &Path) -> io::Result<Vec<CheckpointSummary>> {
    let get = || {
        let state = child_dir(&root_dir(state)?, "state")?;
        let dir = child_dir(&state, "connected-folders")?;
        let folder = child_dir(&dir, &state_key(root))?;
        child_dir(&child_dir(&folder, "history")?, "checkpoints")
    };
    let Some(dir) = optional(get())? else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    for name in filenames(&dir)? {
        if !name.ends_with(".json") {
            continue;
        }
        let Ok(file) = file_at(&dir, &name) else {
            continue;
        };
        let Ok(m) = serde_json::from_reader::<_, Manifest>(BufReader::new(file)) else {
            continue;
        };
        if m.schema_version != "0.2.0"
            || !m.checkpoint_id.strip_prefix("cp-").is_some_and(|id| {
                (10..=80).contains(&id.len())
                    && id.bytes().all(|b| b == b'-' || b.is_ascii_alphanumeric())
            })
        {
            continue;
        }
        rows.push(CheckpointSummary {
            checkpoint_id: m.checkpoint_id,
            created_at: m.created_at,
            label: m.label,
            reason: m.reason,
            scope: m.scope,
            skipped_file_count: m.skipped_file_count,
            file_count: m.file_count,
            total_bytes: m.total_bytes,
        });
    }
    rows.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.checkpoint_id.cmp(&a.checkpoint_id))
    });
    Ok(rows)
}
