//! Read the index's existing per-file diagnostics for the Settings details.
use super::*;
use std::collections::BTreeMap;

pub const INDEX_ATTENTION_PAGE_SIZE: usize = 50;

#[derive(Default)]
pub struct IndexAttention {
    pub total: usize,
    pub reasons: BTreeMap<String, usize>,
    pub entries: Vec<IndexAttentionEntry>,
}

pub struct IndexAttentionEntry {
    pub path: String,
    pub reason: String,
}

pub fn smart_search_attention(
    state: &Path,
    folder: &ConnectedFolder,
    offset: usize,
) -> crate::CoreResult<IndexAttention> {
    let scope = Scope::new(state, folder, false)?;
    let Some(db) = open_db(&scope, state, false)? else {
        return Ok(IndexAttention::default());
    };
    attention(&db, offset).map_err(sql).map_err(Into::into)
}

fn attention(db: &Connection, offset: usize) -> rusqlite::Result<IndexAttention> {
    let read = db.unchecked_transaction()?;
    let reasons = read
        .prepare("SELECT COALESCE(reason, status), count(*) FROM files WHERE status NOT IN ('indexed','pending') GROUP BY 1")?
        .query_map([], |row| Ok((row.get(0)?, row.get::<_, u32>(1)? as usize)))?
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let entries = read
        .prepare("SELECT path, COALESCE(reason, status) FROM files WHERE status NOT IN ('indexed','pending') ORDER BY path COLLATE NOCASE, path LIMIT ? OFFSET ?")?
        .query_map(params![INDEX_ATTENTION_PAGE_SIZE as i64, offset as i64], |row| {
            Ok(IndexAttentionEntry { path: row.get(0)?, reason: row.get(1)? })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    read.commit()?;
    Ok(IndexAttention {
        total: reasons.values().sum(),
        reasons,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attention_counts_reasons_and_pages_only_files_that_need_attention() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        for i in 0..104 {
            let (status, reason) = match i {
                0 => ("indexed", None),
                1 => ("pending", Some("locked")),
                2..=52 => ("unreadable", Some("locked")),
                _ => ("too-large", None),
            };
            db.execute(
                "INSERT INTO files(path,size,mtime_ms,status,reason) VALUES(?,?,?,?,?)",
                params![format!("File{i:03}"), 10, 0, status, reason],
            )
            .unwrap();
        }
        let first = attention(&db, 0).unwrap();
        assert_eq!(first.total, 102);
        assert_eq!(
            first.reasons,
            BTreeMap::from([("locked".into(), 51), ("too-large".into(), 51)])
        );
        assert_eq!(first.entries.len(), 50);
        assert_eq!(first.entries[0].path, "File002");
        let second = attention(&db, 50).unwrap();
        assert_eq!(second.entries[0].path, "File052");
        assert_eq!(second.entries[1].reason, "too-large");
        let last = attention(&db, 100).unwrap();
        assert_eq!(last.entries.len(), 2);
        assert_eq!(last.entries[1].path, "File103");
    }
}
