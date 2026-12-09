use super::*;
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Write, time::Duration};

#[path = "rank.rs"]
mod rank;
#[path = "reader/mod.rs"]
mod reader;
#[path = "semantic.rs"]
mod semantic;
pub use rank::{
    AcrossRecallResult, ChatExclusion, RecallGroup, RecallHit, RecallOptions, RecallResult,
    order_across_hits, related_files, smart_search, smart_search_agent_chats,
    smart_search_everywhere, smart_search_scoped,
};
#[path = "search_settings.rs"]
mod settings;
pub use settings::{set_smart_search_master, smart_search_master_enabled};
#[path = "index_attention.rs"]
mod attention;
pub use attention::{INDEX_ATTENTION_PAGE_SIZE, IndexAttention, smart_search_attention};
#[path = "index_progress.rs"]
mod progress;
pub use progress::{IndexPhase, IndexProgress};
const SCHEMA: &str = include_str!("index_schema.sql");
const SCAN_DB: &str = "scan.sqlite";
const REFRESH_LOCK: &str = "index-refresh.lock";
const INDEX_FILES: [&str; 4] = [
    "index.sqlite",
    "index.sqlite-shm",
    "index.sqlite-wal",
    "index.sqlite-journal",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchStatus {
    pub enabled: bool,
    pub pictures: bool,
    pub master_enabled: bool,
    pub mode: String,
    pub ranking: String,
    pub files: Option<usize>,
    pub chunks: Option<usize>,
    pub chat_messages: Option<usize>,
    pub pending: Option<usize>,
    pub last_sync_at: Option<String>,
    // The desktop reads the live refresh lease. Public status records keep their existing shape.
    #[serde(skip)]
    pub indexing_now: bool,
    #[serde(skip)]
    pub attention: usize,
    #[serde(skip)]
    pub unread_files: usize,
    #[serde(skip)]
    pub reader_unavailable: bool,
    #[serde(skip)]
    pub progress: Option<IndexProgress>,
}

fn preferences(root: &OwnedFd) -> io::Result<serde_json::Map<String, Value>> {
    let Some(v) = optional(json_at::<Value>(root, "smart-search.json", 4 * 1024 * 1024))? else {
        return Ok(Default::default());
    };
    if v["version"] == 2 {
        return v["folders"]
            .as_object()
            .cloned()
            .ok_or_else(|| invalid("Malformed Smart Search preferences."));
    }
    Ok(Default::default())
}
const AGENT_INDEX_SCOPE: &str = "amplefile-agent";

fn agent_index_scope(state: &Path, write: bool) -> io::Result<Option<Scope>> {
    let profile = root_dir(state)?;
    let Some(root) = optional(child_dir(&profile, "management"))? else {
        return Ok(None);
    };
    let open = if write { ensure_dir_at } else { child_dir };
    let folder_state = optional((|| open(&open(&profile, "state")?, AGENT_INDEX_SCOPE))())?;
    Ok(Some(Scope {
        _state_lease: Some(profile),
        root,
        nested: Vec::new(),
        nested_ids: HashSet::new(),
        id: AGENT_INDEX_SCOPE.into(),
        path: state.join("management"),
        folder_state,
        agent_chats: true,
    }))
}
fn mode(scope: &Scope) -> io::Result<String> {
    let root = scope.state_lease()?;
    if !settings::enabled_at(root)? {
        return Ok("off".into());
    }
    if scope.agent_chats {
        return Ok("on".into());
    }
    let rows = preferences(root)?;
    Ok(rows
        .get(&scope.id)
        .and_then(|v| v["mode"].as_str())
        .filter(|s| matches!(*s, "on" | "paused"))
        .unwrap_or("off")
        .into())
}
pub fn set_smart_search_enabled(
    state: &Path,
    folder: &ConnectedFolder,
    enabled: bool,
) -> io::Result<SmartSearchStatus> {
    configure_smart_search(
        state,
        folder,
        Some(if enabled {
            SmartSearchMode::On
        } else {
            SmartSearchMode::Off
        }),
        None,
    )
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SmartSearchMode {
    On,
    Paused,
    Off,
}
pub fn configure_smart_search(
    state: &Path,
    folder: &ConnectedFolder,
    mode: Option<SmartSearchMode>,
    pictures: Option<bool>,
) -> io::Result<SmartSearchStatus> {
    let scope = Scope::new(state, folder, false)?;
    let root = scope.state_lease()?;
    let lock = settings::lock(root, "smart-search.lock")?;
    fs::flock(&lock, FlockOperation::LockExclusive)?;
    let mut folders = preferences(root)?;
    let row = folders
        .entry(folder.id.clone())
        .or_insert(json!({"pictures":true,"mode":"off"}))
        .as_object_mut()
        .ok_or_else(|| invalid("Invalid Smart Search preference."))?;
    if let Some(mode) = mode {
        row.insert("mode".into(), json!(mode));
    }
    if let Some(yes) = pictures {
        row.insert("pictures".into(), json!(yes));
    }
    row.insert("dirty".into(), true.into());
    atomic_json(
        root,
        "smart-search.json",
        &json!({"version":2,"folders":folders}),
        true,
    )?;
    drop(lock);
    status(&scope, state)
}
fn sql(error: rusqlite::Error) -> io::Error {
    if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) {
        return io::Error::new(
            io::ErrorKind::WouldBlock,
            "Smart Search is busy. Try again.",
        );
    }
    io::Error::other(error)
}
struct IndexDb {
    // SQLite closes before the lease releases or removes the scratch file.
    db: Connection,
    lease: IndexLease,
}

struct IndexLease {
    dir: OwnedFd,
    has_scratch: bool,
}

impl Drop for IndexLease {
    fn drop(&mut self) {
        if self.has_scratch {
            let _ = fs::unlinkat(&self.dir, SCAN_DB, AtFlags::empty());
        }
    }
}

impl std::ops::Deref for IndexDb {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.db
    }
}

fn open_db(scope: &Scope, state: &Path, write: bool) -> io::Result<Option<IndexDb>> {
    let Some(folder_state) = &scope.folder_state else {
        return Ok(None);
    };
    let Some(dir) = optional(if write {
        ensure_dir_at(folder_state, "index")
    } else {
        child_dir(folder_state, "index")
    })?
    else {
        return Ok(None);
    };
    fs::flock(&dir, FlockOperation::LockShared)?;
    if !settings::enabled_at(scope.state_lease()?)? {
        return Ok(None);
    }
    let state = state.canonicalize()?.join("state");
    let path = if scope.agent_chats {
        state.join(AGENT_INDEX_SCOPE)
    } else {
        state.join("connected-folders").join(state_key(&scope.path))
    }
    .join("index");
    let dm = std::fs::symlink_metadata(&path)?;
    let held = fs::fstat(&dir)?;
    if dm.dev() != crate::portable::device(&held) || dm.ino() != held.st_ino {
        return Err(invalid("The index directory changed."));
    }
    for n in INDEX_FILES {
        if let Some(st) =
            optional(fs::statat(&dir, n, AtFlags::SYMLINK_NOFOLLOW).map_err(Into::into))?
        {
            if DiskType::from_raw_mode(st.st_mode) != DiskType::RegularFile || st.st_nlink != 1 {
                return Err(invalid("The index must use private regular files."));
            }
        } else if n == "index.sqlite" && !write {
            return Ok(None);
        }
    }
    let flags = OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW
        | if write {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
    let db = Connection::open_with_flags(path.join("index.sqlite"), flags).map_err(sql)?;
    db.busy_timeout(Duration::from_millis(25)).map_err(sql)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")
        .map_err(sql)?;
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(sql)?;
    if version == 0 && write {
        let count: i64 = db
            .query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
            .map_err(sql)?;
        if count != 0 {
            return Err(invalid(
                "Unknown Smart Search index. Its data has been preserved.",
            ));
        }
    } else if version == 0 {
        // The writer creates the SQLite file before it commits the first schema.
        return Ok(None);
    } else if version != 16 {
        return Err(invalid(
            "This version of the Smart Search index is not supported.",
        ));
    }
    if write {
        let triggers: i64 = db
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type IN ('trigger','view')",
                [],
                |r| r.get(0),
            )
            .map_err(sql)?;
        if triggers != 0 {
            return Err(invalid("Unexpected objects in the Smart Search index."));
        }
        let journal: String = db
            .query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))
            .map_err(sql)?;
        if journal != "wal" {
            return Err(io::Error::other("Could not enable WAL for Smart Search."));
        }
        db.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA wal_autocheckpoint=128;")
            .map_err(sql)?;
        if version == 0 {
            let tx = db.unchecked_transaction().map_err(sql)?;
            tx.execute_batch(SCHEMA).map_err(sql)?;
            tx.commit().map_err(sql)?;
        }
    }
    Ok(Some(IndexDb {
        db,
        lease: IndexLease {
            dir,
            has_scratch: false,
        },
    }))
}
fn count(db: &Connection, q: &str) -> rusqlite::Result<usize> {
    db.query_row(q, [], |r| Ok(r.get::<_, u32>(0)? as usize))
}
fn refresh_in_progress(scope: &Scope) -> io::Result<bool> {
    let Some(directory) = &scope.folder_state else {
        return Ok(false);
    };
    let Some(lock) = optional(
        fs::openat(
            directory,
            REFRESH_LOCK,
            fs::OFlags::RDONLY | fs::OFlags::CLOEXEC | fs::OFlags::NOFOLLOW | fs::OFlags::NONBLOCK,
            fs::Mode::empty(),
        )
        .map_err(Into::into),
    )?
    else {
        return Ok(false);
    };
    match fs::flock(&lock, FlockOperation::NonBlockingLockShared) {
        Ok(()) => {
            rustix::io::retry_on_intr(|| fs::flock(&lock, FlockOperation::Unlock))?;
            Ok(false)
        }
        Err(rustix::io::Errno::WOULDBLOCK) => Ok(true),
        Err(error) => Err(error.into()),
    }
}

fn status(scope: &Scope, state: &Path) -> io::Result<SmartSearchStatus> {
    let mode = mode(scope)?;
    let indexing_now = mode == "on" && refresh_in_progress(scope)?;
    let mut result = SmartSearchStatus {
        master_enabled: settings::enabled_at(scope.state_lease()?)?,
        pictures: !scope.agent_chats
            && preferences(scope.state_lease()?)?
                .get(&scope.id)
                .is_none_or(|v| v["pictures"] != false),
        indexing_now,
        progress: (mode == "on")
            .then(|| progress::read(scope, indexing_now))
            .flatten(),
        enabled: mode != "off",
        mode,
        ranking: "lexical".into(),
        files: None,
        chunks: None,
        chat_messages: None,
        pending: None,
        last_sync_at: None,
        attention: 0,
        unread_files: 0,
        reader_unavailable: false,
    };
    if result.enabled
        && let Some(db) = open_db(scope, state, false)?
    {
        result.files =
            Some(count(&db, "SELECT count(*) FROM files WHERE status='indexed'").map_err(sql)?);
        result.pending = Some(
            count(
                &db,
                "SELECT count(*) FROM files WHERE status IN ('pending','unreadable')",
            )
            .map_err(sql)?,
        );
        result.attention = count(
            &db,
            "SELECT count(*) FROM files WHERE status NOT IN ('indexed','pending')",
        )
        .map_err(sql)?;
        result.unread_files =
            count(&db, "SELECT count(*) FROM files WHERE status='pending'").map_err(sql)?;
        result.reader_unavailable = result.unread_files > 0
            && db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM files WHERE status='pending' AND reason='reader-unavailable')",
                    [],
                    |row| row.get(0),
                )
                .map_err(sql)?;
        result.chunks = Some(count(&db, "SELECT count(*) FROM chunks").map_err(sql)?);
        result.chat_messages = Some(count(&db, "SELECT count(*) FROM chat_messages").map_err(sql)?);
        if semantic::ready()
            && db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM vectors WHERE embedder=? AND length(encoded)=390)",
                    [semantic::ID],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(sql)?
        {
            result.ranking = "hybrid".into()
        }
        result.last_sync_at = db
            .query_row("SELECT value FROM meta WHERE key='lastSyncAt'", [], |r| {
                r.get(0)
            })
            .optional()
            .map_err(sql)?;
    }
    Ok(result)
}
pub fn smart_search_status(
    state: &Path,
    folder: &ConnectedFolder,
) -> io::Result<SmartSearchStatus> {
    status(&Scope::new(state, folder, false)?, state)
}
fn identity(m: &Metadata) -> String {
    let stamp = |s: i64, ns: i64| i128::from(s) * 1_000_000_000 + i128::from(ns);
    format!(
        "{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.len(),
        stamp(m.mtime(), m.mtime_nsec()),
        stamp(m.ctime(), m.ctime_nsec())
    )
}
struct Policy<'a> {
    scope: &'a Scope,
    configured: IgnoreRules,
}
impl<'a> Policy<'a> {
    fn new(scope: &'a Scope) -> io::Result<Self> {
        let configured = match &scope.folder_state {
            Some(dir) => IgnoreRules::new(&read_patterns(dir, true)?)?,
            None => IgnoreRules::default(),
        };
        Ok(Self { scope, configured })
    }
    fn excluded(&self, path: &Path, is_dir: bool, git: &[Gitignore]) -> bool {
        let full = self.scope.path.join(path);
        let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("");
        always_hidden(name)
            || excluded(name)
            || name.contains('\\')
            || office_lock(name)
            || self.scope.contains(path).is_err()
            || self.configured.ignores(path)
            || git
                .iter()
                .rev()
                .map(|g| g.matched(&full, is_dir))
                .find(|m| !m.is_none())
                .is_some_and(|m| m.is_ignore())
    }
    fn index_excluded(&self, path: &Path, is_dir: bool, git: &[Gitignore]) -> bool {
        self.excluded(path, is_dir, if is_dir { git } else { &[] })
    }
    fn child(&self, parent: &OwnedFd, name: &str) -> io::Result<OwnedFd> {
        let dir = child_dir(parent, name)?;
        self.scope.assert_own_dir(&dir)?;
        if !crate::portable::same_mount(parent, &dir)?
            || ["pyvenv.cfg", "CACHEDIR.TAG"]
                .iter()
                .any(|m| fs::statat(&dir, *m, AtFlags::SYMLINK_NOFOLLOW).is_ok())
        {
            return Err(invalid("Excluded directory."));
        }
        Ok(dir)
    }
    fn file(&self, path: &Path) -> io::Result<File> {
        self.open_file(path).map(|(file, _)| file)
    }

    fn open_file(&self, path: &Path) -> io::Result<(File, Option<&'static str>)> {
        relative(path)?;
        let mut rel = PathBuf::new();
        let mut dir = rustix::io::dup(&self.scope.root)?;
        let mut git = Vec::new();
        for part in path.components() {
            if let Some(rule) = read_gitignore(&dir, &self.scope.path.join(&rel))? {
                git.push(rule)
            }
            rel.push(part.as_os_str());
            let name = path_text(Path::new(part.as_os_str()))?;
            if self.index_excluded(&rel, rel != path, &git) {
                break;
            }
            if rel == path {
                let file = file_at(&dir, name);
                if file.is_err()
                    && let Some(format) = reader::package_format(path)
                    && !self.index_excluded(path, true, &git)
                {
                    return reader::package_member(&self.child(&dir, name)?)
                        .map(|file| (file, Some(format)));
                }
                return file.map(|file| (file, None));
            }
            dir = self.child(&dir, name)?;
        }
        Err(invalid("Excluded from Smart Search."))
    }
}
#[path = "suggestion_context.rs"]
mod suggestion_context;
pub use suggestion_context::folder_suggestion_context;

#[path = "index_sync.rs"]
mod sync;
pub use sync::refresh_smart_search;

#[path = "index_service.rs"]
mod service;
pub use service::{IndexActivity, IndexWork, SmartSearchService};
