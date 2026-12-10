//! Smart Search refresh orchestration and transaction boundaries.

mod chats;
mod content;
mod files;
#[cfg(test)]
mod tests;

use super::*;
use rusqlite::{Transaction, TransactionBehavior};

const GARBAGE_SLICE: u32 = 100;
struct Sync<'a, 's> {
    db: &'a Connection,
    transaction: Option<Transaction<'a>>,
    monitor: &'a mut dyn FnMut(&Path),
    cancelled: &'a dyn Fn() -> bool,
    policy: Policy<'s>,
    now: String,
    visited: usize,
    files: usize,
    complete: bool,
    walk_stopped_by: Option<&'static str>,
    chats_complete: bool,
    pictures: bool,
}
impl Sync<'_, '_> {
    fn check_running(&self) -> crate::CoreResult<()> {
        if (self.cancelled)() {
            return Err(crate::CoreError::with_kind(
                io::ErrorKind::Interrupted,
                "Indexing stopped.",
            ));
        }
        Ok(())
    }

    fn verify_commit(&self) -> crate::CoreResult<()> {
        self.check_running()?;
        self.policy.scope.verify_root()?;
        if mode(self.policy.scope)? != "on" {
            return Err(crate::CoreError::with_kind(
                io::ErrorKind::Interrupted,
                "Smart Search is paused.",
            ));
        }
        Ok(())
    }

    fn commit(&mut self) -> crate::CoreResult<()> {
        self.verify_commit()?;
        if let Some(transaction) = self.transaction.take() {
            transaction.commit().map_err(sql)?;
        }
        Ok(())
    }

    fn next_slice(&mut self) -> crate::CoreResult<()> {
        self.commit()?;
        self.start_slice()
    }

    fn start_slice(&mut self) -> crate::CoreResult<()> {
        self.transaction =
            Some(Transaction::new_unchecked(self.db, TransactionBehavior::Immediate).map_err(sql)?);
        Ok(())
    }

    fn collect_unreferenced(&mut self) -> crate::CoreResult<()> {
        self.db
            .execute_batch(
                "CREATE TEMP TABLE unreferenced AS
             SELECT sha256 FROM contents
             WHERE NOT EXISTS(SELECT 1 FROM files f WHERE f.sha256=contents.sha256)
             AND NOT EXISTS(SELECT 1 FROM chat_messages m WHERE m.sha256=contents.sha256)
             UNION SELECT sha256 FROM chunks
             WHERE NOT EXISTS(SELECT 1 FROM contents s WHERE s.sha256=chunks.sha256);
             CREATE TEMP TABLE garbage(sha256 TEXT PRIMARY KEY);",
            )
            .map_err(sql)?;
        loop {
            self.check_running()?;
            let selected = self
                .db
                .execute(
                    "INSERT INTO garbage SELECT sha256 FROM unreferenced LIMIT ?",
                    [GARBAGE_SLICE],
                )
                .map_err(sql)?;
            if selected == 0 {
                return Ok(());
            }
            self.db.execute_batch(
                "CREATE TEMP TABLE garbage_ids AS SELECT id FROM chunks WHERE sha256 IN (SELECT sha256 FROM garbage);
                 DELETE FROM chunk_text WHERE rowid IN (SELECT id FROM garbage_ids);
                 DELETE FROM vectors WHERE chunk_id IN (SELECT id FROM garbage_ids);
                 DELETE FROM embedding_tries WHERE chunk_id IN (SELECT id FROM garbage_ids);
                 DELETE FROM chunks WHERE id IN (SELECT id FROM garbage_ids);
                 DELETE FROM contents WHERE sha256 IN (SELECT sha256 FROM garbage);
                 DELETE FROM unreferenced WHERE sha256 IN (SELECT sha256 FROM garbage);
                 DROP TABLE garbage_ids;
                 DELETE FROM garbage;",
            ).map_err(sql)?;
            self.next_slice()?;
        }
    }
}

pub fn refresh_smart_search(
    state: &Path,
    folder: &ConnectedFolder,
) -> crate::CoreResult<SmartSearchStatus> {
    refresh_watching(state, folder, &mut |_| {}, &|| false).map(|(status, _)| status)
}
pub(super) fn refresh_watching(
    state: &Path,
    folder: &ConnectedFolder,
    monitor: &mut dyn FnMut(&Path),
    cancelled: &dyn Fn() -> bool,
) -> crate::CoreResult<(SmartSearchStatus, bool)> {
    let scope = Scope::new(state, folder, true)?;
    refresh_scope(state, &scope, monitor, cancelled)
}

pub(super) fn refresh_agent_watching(
    state: &Path,
    monitor: &mut dyn FnMut(&Path),
    cancelled: &dyn Fn() -> bool,
) -> crate::CoreResult<bool> {
    let Some(scope) = agent_index_scope(state, false)? else {
        return Ok(false);
    };
    monitor(&scope.path);
    // 0.4.1 first creates this index when the Agent recalls its own Chats.
    if !watch_agent_cache(state, scope.state_lease()?, monitor)? {
        if let Some(portable) = optional(child_dir(&scope.root, ".amplefile"))? {
            let path = scope.path.join(".amplefile");
            monitor(&path);
            if optional(child_dir(&portable, "conversations"))?.is_some() {
                monitor(&path.join("conversations"));
            }
        }
        return Ok(false);
    }
    let Some(scope) = agent_index_scope(state, false)? else {
        return Ok(false);
    };
    refresh_scope(state, &scope, monitor, cancelled).map(|(_, more)| more)
}

fn watch_agent_cache(
    state: &Path,
    profile: &OwnedFd,
    monitor: &mut dyn FnMut(&Path),
) -> crate::CoreResult<bool> {
    // Observe creation top-down so a first pass can finish in the background
    // even if it outlives the recall wait and no Chat changes follow.
    let mut path = state.to_owned();
    let mut dir = rustix::io::dup(profile)?;
    for name in ["state", AGENT_INDEX_SCOPE, "index"] {
        let Some(child) = optional(child_dir(&dir, name))? else {
            return Ok(false);
        };
        path.push(name);
        monitor(&path);
        dir = child;
    }
    Ok(optional(fs::statat(&dir, "index.sqlite", AtFlags::SYMLINK_NOFOLLOW))?.is_some())
}

pub(super) fn refresh_agent_for_recall(state: &Path) -> crate::CoreResult<Option<Scope>> {
    let Some(scope) = agent_index_scope(state, true)? else {
        return Ok(None);
    };
    let deadline = std::time::Instant::now() + Duration::from_millis(1500);
    // Search the last committed rows if the index is busy or the pass runs
    // beyond the recall wait. The background service keeps following changes.
    let _ = refresh_scope(state, &scope, &mut |_| {}, &|| {
        std::time::Instant::now() >= deadline
    });
    Ok(Some(scope))
}

fn refresh_scope(
    state: &Path,
    scope: &Scope,
    monitor: &mut dyn FnMut(&Path),
    cancelled: &dyn Fn() -> bool,
) -> crate::CoreResult<(SmartSearchStatus, bool)> {
    if mode(scope)? != "on" {
        return Err(invalid("Enable Smart Search before indexing this Connected Folder.").into());
    }
    let record = scope
        .folder_state
        .as_ref()
        .ok_or_else(|| invalid("Missing Smart Search state."))?;
    let root = scope.state_lease()?;
    let is_stopped = || cancelled() || !settings::enabled_at(root).unwrap_or(false);
    let cancelled: &dyn Fn() -> bool = &is_stopped;
    let lease = settings::RefreshLease::acquire(record, cancelled)?;
    if mode(scope)? != "on" {
        return Err(invalid("Smart Search is paused.").into());
    }
    let mut progress = progress::Pass::start(record);
    let result = match run_pass(scope, state, monitor, cancelled, &mut progress) {
        // A legacy index needs exclusive access to enter WAL mode. Let the
        // coordinator retry contention while readers use the committed rows.
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(true),
        outcome => outcome,
    };
    if result
        .as_ref()
        .is_err_and(|error| error.kind() != io::ErrorKind::Interrupted)
        && !cancelled()
        && mode(scope).is_ok_and(|mode| mode == "on")
    {
        progress.fail();
    }
    drop(progress);
    drop(lease);
    let more = result?;
    Ok((status(scope, state)?, more))
}

fn run_pass(
    scope: &Scope,
    state: &Path,
    monitor: &mut dyn FnMut(&Path),
    cancelled: &dyn Fn() -> bool,
    progress: &mut progress::Pass<'_>,
) -> crate::CoreResult<bool> {
    let mut db =
        open_db(scope, state, true)?.ok_or_else(|| invalid("Missing Smart Search index."))?;
    if !scope.agent_chats {
        db.attach_file_scan()?;
    }
    db.execute_batch("CREATE TEMP TABLE seen_chats(id TEXT PRIMARY KEY);")
        .map_err(sql)?;
    let tx = Transaction::new_unchecked(&db, TransactionBehavior::Immediate).map_err(sql)?;
    let pictures = !scope.agent_chats
        && preferences(scope.state_lease()?)?
            .get(&scope.id)
            .is_none_or(|v| v["pictures"] != false);
    let picture_reading = if pictures { "yes" } else { "no" };
    let previous = tx
        .query_row(
            "SELECT value FROM meta WHERE key='pictureReading'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(sql)?;
    if previous.as_deref().unwrap_or("yes") != picture_reading {
        tx.execute_batch("UPDATE files SET status='pending', reader_tries=0 WHERE lower(path) GLOB '*.pdf' OR lower(path) GLOB '*.jpg' OR lower(path) GLOB '*.jpeg' OR lower(path) GLOB '*.png' OR lower(path) GLOB '*.gif' OR lower(path) GLOB '*.tif' OR lower(path) GLOB '*.tiff' OR lower(path) GLOB '*.webp' OR lower(path) GLOB '*.bmp' OR lower(path) GLOB '*.avif'").map_err(sql)?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO meta VALUES ('pictureReading',?)",
        [picture_reading],
    )
    .map_err(sql)?;
    tx.execute(
        "INSERT OR REPLACE INTO meta VALUES ('walk',?),('passFinished','')",
        [r#"{"complete":false,"stoppedBy":null,"excluded":{}}"#],
    )
    .map_err(sql)?;
    if tx
        .execute(
            "INSERT OR IGNORE INTO meta VALUES ('nativeChatBounds','1')",
            [],
        )
        .map_err(sql)?
        == 1
    {
        tx.execute("UPDATE conversations SET identity=NULL", [])
            .map_err(sql)?;
    }
    let mut sync = Sync {
        monitor,
        cancelled,
        pictures,
        db: &db,
        transaction: Some(tx),
        policy: Policy::new(scope)?,
        now: date(SystemTime::now()),
        visited: 0,
        files: 0,
        complete: true,
        walk_stopped_by: None,
        chats_complete: true,
    };
    sync.commit()?;
    if !scope.agent_chats {
        // The walk writes only the temporary table, so lexical queries can
        // keep using the committed index during enumeration.
        sync.transaction = Some(db.unchecked_transaction().map_err(sql)?);
        sync.walk(&scope.root, Path::new(""), &mut Vec::new(), 0)?;
        sync.commit()?;
        let reading = sync.compare_files()?;
        sync.read_files(reading, progress)?;
    }
    sync.start_slice()?;
    progress.phase(IndexPhase::ReadingChats, None);
    sync.chats()?;
    sync.next_slice()?;
    sync.collect_unreferenced()?;
    let walk = json!({
        "complete": sync.complete,
        "stoppedBy": sync.walk_stopped_by,
        "excluded": {}
    });
    for (key, value) in [
        ("walk", walk.to_string()),
        ("lastSyncAt", sync.now.clone()),
        ("chatsComplete", sync.chats_complete.to_string()),
        ("changeToken", uuid::Uuid::new_v4().to_string()),
        ("passFinished", String::new()),
    ] {
        db.execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES(?,?)",
            params![key, value],
        )
        .map_err(sql)?;
    }
    // Publish lexical results before starting the embedding helper.
    sync.commit()?;
    semantic::index_pending(&db, &|| sync.verify_commit().map_err(Into::into), progress)
}
