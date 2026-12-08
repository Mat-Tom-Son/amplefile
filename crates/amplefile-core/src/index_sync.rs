use super::*;
use std::io::BufRead;
const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_CHUNKS: usize = 2000;
const MAX_WALK: usize = 200_000;
fn kind(path: &Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|p| p.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "md" | "markdown" | "mdown" | "mkd" | "mdx" => Some("markdown"),
        "" | "txt" | "text" | "rst" | "adoc" | "asciidoc" | "org" | "tex" | "textile" | "wiki" => {
            Some("text")
        }
        // Additional binary or structured formats require a dedicated reader.
        "rtf" | "pdf" | "doc" | "docx" | "docm" | "dotx" | "dotm" | "xls" | "xlsx" | "xlsm"
        | "xltx" | "xltm" | "ppt" | "pptx" | "pptm" | "potx" | "potm" | "pages" | "numbers"
        | "key" | "eml" | "epub" | "odt" | "odp" | "ods" | "png" | "jpg" | "jpeg" | "heic"
        | "heif" | "webp" | "gif" | "tiff" | "tif" | "bmp" | "html" | "htm" | "avif" | "xlsb"
        | "rtfd" | "ico" | "psd" | "raw" | "dng" | "mp3" | "m4a" | "wav" | "aiff" | "flac"
        | "mp4" | "mov" | "m4v" | "avi" | "mkv" | "zip" | "gz" | "tgz" | "bz2" | "xz" | "7z"
        | "rar" | "dmg" | "iso" | "pkg" | "app" | "exe" | "dll" | "so" | "dylib" | "o" | "a"
        | "class" | "jar" | "wasm" | "sqlite" | "db" | "ttf" | "otf" | "woff" | "woff2" => None,
        _ => Some("code"),
    }
}
struct Chunk {
    body: String,
    location: Value,
}
fn chunks(text: &str, chat: bool) -> (Vec<Chunk>, bool) {
    let mut result = Vec::new();
    let mut chunk = String::new();
    let mut start = 1;
    let mut count = 0;
    let mut last = 1;
    let flush = |out: &mut Vec<Chunk>, body: &mut String, start, end| {
        if !body.is_empty() {
            let location = if chat {
                json!({"part":out.len()+1})
            } else {
                json!({"lines":{"start":start,"end":end}})
            };
            out.push(Chunk {
                body: std::mem::take(body),
                location,
            });
        }
    };
    for (i, line) in text.lines().enumerate() {
        let num = i + 1;
        if (line.trim_start().starts_with('#') && count >= 50)
            || (line.trim().is_empty() && count >= 300)
        {
            flush(&mut result, &mut chunk, start, last);
            count = 0
        }
        for word in line.split_whitespace() {
            for (offset, c) in word.chars().enumerate() {
                if result.len() >= MAX_CHUNKS {
                    return (result, true);
                }
                if chunk.len() + c.len_utf8() + 1 > 8000 || (offset == 0 && count >= 400) {
                    flush(&mut result, &mut chunk, start, last);
                    count = 0
                }
                if chunk.is_empty() {
                    start = num
                }
                if offset == 0 {
                    count += 1;
                    if !chunk.is_empty() {
                        chunk.push(if last == num { ' ' } else { '\n' })
                    }
                }
                chunk.push(c);
                last = num;
            }
        }
    }
    flush(&mut result, &mut chunk, start, last);
    (result, false)
}
fn put_content(db: &Connection, sha: &str, kind: &str, text: &str, now: &str) -> io::Result<()> {
    let (pieces, truncated) = chunks(text, kind == "chat");
    put_pieces(db, sha, kind, &pieces, truncated, now)
}
fn put_pieces(
    db: &Connection,
    sha: &str,
    kind: &str,
    pieces: &[Chunk],
    truncated: bool,
    now: &str,
) -> io::Result<()> {
    if db
        .query_row("SELECT 1 FROM contents WHERE sha256=?", [sha], |_| Ok(()))
        .optional()
        .map_err(sql)?
        .is_some()
    {
        return Ok(());
    }
    // On a legacy interrupted write these chunks have no completed contents record.
    for table in [
        "chunk_text WHERE rowid",
        "vectors WHERE chunk_id",
        "embedding_tries WHERE chunk_id",
    ] {
        db.execute(
            &format!("DELETE FROM {table} IN (SELECT id FROM chunks WHERE sha256=?)"),
            [sha],
        )
        .map_err(sql)?;
    }
    db.execute("DELETE FROM chunks WHERE sha256=?", [sha])
        .map_err(sql)?;
    for (i, piece) in pieces.iter().enumerate() {
        let mut zip = DeflateEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(piece.body.as_bytes())?;
        db.execute(
            "INSERT INTO chunks(sha256,ordinal,location,body) VALUES(?,?,?,?)",
            params![sha, i as i64, piece.location.to_string(), zip.finish()?],
        )
        .map_err(sql)?;
        db.execute(
            "INSERT INTO chunk_text(rowid,text) VALUES(?,?)",
            params![db.last_insert_rowid(), piece.body],
        )
        .map_err(sql)?;
    }
    db.execute(
        "INSERT INTO contents VALUES(?,?,?,?,?)",
        params![sha, kind, pieces.len() as i64, truncated, now],
    )
    .map_err(sql)?;
    Ok(())
}
struct Sync<'a, 's> {
    db: &'a Connection,
    monitor: &'a mut dyn FnMut(&Path),
    cancelled: &'a dyn Fn() -> bool,
    policy: Policy<'s>,
    now: String,
    visited: usize,
    files: usize,
    reading: Vec<PathBuf>,
    complete: bool,
    chats_complete: bool,
    pictures: bool,
}
impl Sync<'_, '_> {
    fn walk(
        &mut self,
        dir: &OwnedFd,
        rel: &Path,
        git: &mut Vec<Gitignore>,
        depth: usize,
    ) -> io::Result<()> {
        (self.monitor)(&self.policy.scope.path.join(rel));
        let rules = match read_gitignore(dir, &self.policy.scope.path.join(rel)) {
            Ok(rules) => rules,
            Err(_) => {
                self.complete = false;
                return Ok(());
            }
        };
        let pushed = rules.is_some();
        if let Some(rule) = rules {
            git.push(rule);
        }
        for entry in fs::Dir::read_from(dir)? {
            if (self.cancelled)() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Indexing stopped.",
                ));
            }
            if self.visited >= MAX_WALK || self.files >= 50_000 {
                self.complete = false;
                break;
            }
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                self.complete = false;
                continue;
            };
            if matches!(name, "." | "..") {
                continue;
            }
            self.visited += 1;
            let path = rel.join(name);
            let Ok(stat) = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) else {
                continue;
            };
            let ty = DiskType::from_raw_mode(stat.st_mode);
            if self
                .policy
                .index_excluded(&path, ty == DiskType::Directory, git)
            {
                continue;
            }
            match ty {
                DiskType::Directory if depth < 64 => {
                    if let Ok(child) = self.policy.child(dir, name) {
                        self.walk(&child, &path, git, depth + 1)?
                    }
                }
                DiskType::Directory => self.complete = false,
                DiskType::RegularFile => {
                    self.files += 1;
                    let name_in_index = path_text(&path)?;
                    self.db
                        .execute("INSERT INTO seen_files VALUES (?)", [name_in_index])
                        .map_err(sql)?;
                    #[cfg(target_os = "macos")]
                    if stat.st_flags & 0x40000000 != 0 {
                        continue;
                    }
                    let Ok(file) = file_at(dir, name) else {
                        self.complete = false;
                        continue;
                    };
                    if self
                        .reader_tries(name_in_index, &identity(&file.metadata()?))?
                        .is_some()
                    {
                        self.reading.push(path);
                    }
                }
                _ => {}
            }
        }
        if pushed {
            git.pop();
        }
        Ok(())
    }
    fn read_files(&mut self, progress: &mut progress::Pass<'_>) -> io::Result<()> {
        let paths = std::mem::take(&mut self.reading);
        if paths.is_empty() {
            return Ok(());
        }
        let total = paths.len();
        progress.phase(IndexPhase::ReadingFiles, Some(total));
        for (i, path) in paths.into_iter().enumerate() {
            if (self.cancelled)() {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Indexing stopped.",
                ));
            }
            // Reapply live scope and exclusion rules to the queued path.
            match self.policy.file(&path) {
                Ok(file) => self.file(file, path_text(&path)?)?,
                Err(_) => self.complete = false,
            }
            progress.advance(i + 1);
        }
        Ok(())
    }
    fn reader_tries(&self, path: &str, id: &str) -> io::Result<Option<u32>> {
        let previous = self
            .db
            .query_row(
                "SELECT status,reader_version,reader_tries FROM files WHERE path=? AND identity=?",
                params![path, id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, u32>(1)?,
                        r.get::<_, u32>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(sql)?;
        if previous.as_ref().is_some_and(|p| {
            p.0 == "indexed"
                || (p.1 == 7
                    && matches!(
                        p.0.as_str(),
                        "unreadable" | "binary" | "too-large" | "unsupported"
                    ))
        }) {
            return Ok(None);
        }
        Ok(Some(previous.map_or(0, |p| if p.1 == 7 { p.2 } else { 0 })))
    }
    fn file(&self, mut file: File, path: &str) -> io::Result<()> {
        let info = file.metadata()?;
        let id = identity(&info);
        let Some(mut tries) = self.reader_tries(path, &id)? else {
            return Ok(());
        };
        let format = reader::format(Path::new(path));
        let mut key = None;
        let mut status = "unsupported";
        let mut reason = None;
        let limit = match format {
            Some("pdf") => reader::PDF_BYTES as u64,
            Some(_) => reader::DOCUMENT_BYTES as u64,
            None => MAX_FILE,
        };
        let kind = format
            .map(|f| match f {
                "tiff" => "picture",
                "xls" => "xlsx",
                "rtf" | "email" | "epub" | "html" => "document",
                _ => f,
            })
            .or_else(|| kind(Path::new(path)));
        if let Some(kind) = kind
            && (kind != "picture" || self.pictures)
        {
            if info.len() > limit {
                status = "too-large"
            } else {
                let mut bytes = Vec::with_capacity(info.len() as usize);
                (&mut file).take(limit + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 != info.len() || identity(&file.metadata()?) != id {
                    return Ok(());
                }
                let digest = format!("{:x}", Sha256::digest(&bytes));
                let sha = match format {
                    Some("pdf") => format!(
                        "{digest}:pdf:{}",
                        if self.pictures { "ocr5" } else { "text" }
                    ),
                    Some("picture") => format!("{digest}:picture:2"),
                    Some("tiff") => format!("{digest}:tiff:3"),
                    Some("email") => format!("{digest}:email:3"),
                    Some(f @ ("html" | "rtf" | "epub" | "xls")) => format!("{digest}:{f}:2"),
                    _ => {
                        if self
                            .db
                            .query_row(
                                "SELECT 1 FROM contents WHERE sha256=? AND kind=?",
                                params![digest, kind],
                                |_| Ok(()),
                            )
                            .optional()
                            .map_err(sql)?
                            .is_some()
                        {
                            digest
                        } else {
                            format!("{digest}:{kind}")
                        }
                    }
                };
                if self
                    .db
                    .query_row(
                        "SELECT 1 FROM contents WHERE sha256=? AND kind=?",
                        params![sha, kind],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(sql)?
                    .is_some()
                {
                    key = Some(sha);
                    status = "indexed"
                } else if let Some(format) = format {
                    let report = reader::read(
                        format,
                        &bytes,
                        self.pictures && matches!(format, "pdf" | "picture" | "tiff"),
                        self.cancelled,
                    );
                    use reader::Outcome::*;
                    match report.outcome {
                        Read => {
                            let mut pieces = Vec::new();
                            let mut cut = report.truncated;
                            for p in report.passages {
                                let (mut next, short) = chunks(&p.text, false);
                                cut |= short;
                                for chunk in &mut next {
                                    chunk.location = p.location.clone()
                                }
                                let remain = MAX_CHUNKS - pieces.len();
                                if next.len() > remain {
                                    next.truncate(remain);
                                    cut = true
                                }
                                pieces.extend(next);
                                if cut && pieces.len() == MAX_CHUNKS {
                                    break;
                                }
                            }
                            put_pieces(self.db, &sha, kind, &pieces, cut, &self.now)?;
                            key = Some(sha);
                            status = "indexed";
                        }
                        TooLarge => status = "too-large",
                        Unavailable => status = "pending",
                        outcome => {
                            tries += 1;
                            key = Some(sha);
                            reason = Some(match outcome {
                                Locked => "locked",
                                Damaged => "damaged",
                                TimedOut => "timed-out",
                                _ => "reader-ended",
                            });
                            status = if matches!(outcome, TimedOut | ReaderEnded) && tries < 2 {
                                "pending"
                            } else {
                                "unreadable"
                            };
                        }
                    }
                } else if let Some(text) = search::decode_text(&bytes) {
                    put_content(self.db, &sha, kind, &text, &self.now)?;
                    key = Some(sha);
                    status = "indexed"
                } else {
                    status = "binary"
                }
                if identity(&file.metadata()?) != id {
                    return Ok(());
                }
            }
        }
        let ms = info.mtime() as f64 * 1000. + info.mtime_nsec() as f64 / 1e6;
        self.db.execute("INSERT INTO files(path,size,mtime_ms,identity,sha256,status,indexed_at,reason,reader_version,reader_tries) VALUES (?,?,?,?,?,?,?,?,7,?) ON CONFLICT(path) DO UPDATE SET size=excluded.size,mtime_ms=excluded.mtime_ms,identity=excluded.identity,sha256=excluded.sha256,status=excluded.status,indexed_at=excluded.indexed_at,in_progress=0,unfinished_reads=0,reason=excluded.reason,reader_version=excluded.reader_version,reader_tries=excluded.reader_tries",params![path,info.len() as i64,ms,id,key,status,self.now,reason,tries]).map_err(sql)?;
        Ok(())
    }
    fn chats(&mut self) -> io::Result<()> {
        let root = child_dir(&self.policy.scope.root, ".amplefile")?;
        let meta = self.policy.scope.path.join(".amplefile");
        (self.monitor)(&meta);
        if let Some(logs) = optional(child_dir(&root, "conversations"))? {
            (self.monitor)(&meta.join("conversations"));
            for entry in fs::Dir::read_from(&logs)? {
                let entry = entry?;
                let Some((name, id)) = entry
                    .file_name()
                    .to_str()
                    .ok()
                    .and_then(|n| Some((n, n.strip_suffix(".jsonl")?)))
                else {
                    continue;
                };
                if !crate::valid_chat_id(id) {
                    continue;
                }
                self.db
                    .execute("INSERT INTO seen_chats VALUES (?)", [id])
                    .map_err(sql)?;
                let Ok(file) = file_at(&logs, name) else {
                    self.chats_complete = false;
                    continue;
                };
                let info = file.metadata()?;
                let version = identity(&info);
                if self.db.query_row("SELECT 1 FROM conversations WHERE conversation_id=? AND identity=? AND truncated=0",params![id,version],|_|Ok(())).optional().map_err(sql)?.is_some(){continue}
                if info.len() > 32 * 1024 * 1024 {
                    self.chats_complete = false;
                    continue;
                }
                let mut summary = crate::chats::SummaryBuilder::new(id);
                let mut reader = BufReader::new(file);
                self.db
                    .execute("DELETE FROM chat_messages WHERE conversation_id=?", [id])
                    .map_err(sql)?;
                let mut line = Vec::new();
                loop {
                    line.clear();
                    if reader.read_until(b'\n', &mut line)? == 0 {
                        break;
                    }
                    if let Some(m) = crate::chats::parse_line(&line) {
                        if m.kind.is_none()
                            && matches!(m.role.as_str(), "user" | "assistant")
                            && !m.content.trim().is_empty()
                        {
                            let sha = format!(
                                "{:x}",
                                Sha256::digest(format!("chat\0{}", m.content).as_bytes())
                            );
                            put_content(self.db, &sha, "chat", &m.content, &self.now)?;
                            self.db
                                .execute(
                                    "INSERT OR REPLACE INTO chat_messages VALUES(?,?,?,?,?)",
                                    params![id, m.id, m.role, m.created_at, sha],
                                )
                                .map_err(sql)?;
                        }
                        summary.observe(m)
                    }
                }
                if identity(&reader.get_ref().metadata()?) != version {
                    return Err(invalid("Chat changed during indexing. Retry the refresh."));
                }
                if let Some(s) = summary.finish() {
                    self.db.execute("INSERT INTO conversations(conversation_id,identity,truncated,title) VALUES(?,?,0,?) ON CONFLICT(conversation_id) DO UPDATE SET identity=excluded.identity,truncated=0,title=excluded.title",params![id,version,s.title]).map_err(sql)?;
                }
            }
        }
        self.db.execute_batch("DELETE FROM conversations WHERE conversation_id NOT IN (SELECT id FROM seen_chats); DELETE FROM chat_messages WHERE conversation_id NOT IN (SELECT conversation_id FROM conversations)").map_err(sql)
    }
}

pub fn refresh_smart_search(
    state: &Path,
    folder: &ConnectedFolder,
) -> io::Result<SmartSearchStatus> {
    refresh_watching(state, folder, &mut |_| {}, &|| false).map(|(status, _)| status)
}
pub(super) fn refresh_watching(
    state: &Path,
    folder: &ConnectedFolder,
    monitor: &mut dyn FnMut(&Path),
    cancelled: &dyn Fn() -> bool,
) -> io::Result<(SmartSearchStatus, bool)> {
    let scope = Scope::new(state, folder, true)?;
    if mode(&scope)? != "on" {
        return Err(invalid(
            "Enable Smart Search before indexing this Connected Folder.",
        ));
    }
    let record = scope
        .folder_state
        .as_ref()
        .ok_or_else(|| invalid("Missing Smart Search state."))?;
    let root = scope._state_lease.as_ref().unwrap();
    let is_stopped = || cancelled() || !settings::enabled_at(root).unwrap_or(false);
    let cancelled: &dyn Fn() -> bool = &is_stopped;
    let lock = settings::lock(record, "index-refresh.lock")?;
    loop {
        if cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Indexing stopped.",
            ));
        }
        match fs::flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => break,
            Err(rustix::io::Errno::WOULDBLOCK) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.into()),
        }
    }
    if mode(&scope)? != "on" {
        return Err(invalid("Smart Search is paused."));
    }
    let mut progress = progress::Pass::start(record);
    let result = run_pass(&scope, state, monitor, cancelled, &mut progress);
    if result
        .as_ref()
        .is_err_and(|error| error.kind() != io::ErrorKind::Interrupted)
        && !cancelled()
        && mode(&scope).is_ok_and(|mode| mode == "on")
    {
        progress.fail();
    }
    drop(progress);
    drop(lock);
    let more = result?;
    Ok((status(&scope, state)?, more))
}

fn run_pass(
    scope: &Scope,
    state: &Path,
    monitor: &mut dyn FnMut(&Path),
    cancelled: &dyn Fn() -> bool,
    progress: &mut progress::Pass<'_>,
) -> io::Result<bool> {
    let mut db =
        open_db(scope, state, true)?.ok_or_else(|| invalid("Missing Smart Search index."))?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(sql)?;
    tx.execute_batch("CREATE TEMP TABLE seen_files(path TEXT PRIMARY KEY); CREATE TEMP TABLE seen_chats(id TEXT PRIMARY KEY);").map_err(sql)?;
    let pictures = preferences(scope._state_lease.as_ref().unwrap())?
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
        tx.execute_batch("UPDATE files SET status='pending', reader_tries=0 WHERE lower(path) GLOB '*.pdf' OR lower(path) GLOB '*.jpg' OR lower(path) GLOB '*.jpeg' OR lower(path) GLOB '*.png' OR lower(path) GLOB '*.gif' OR lower(path) GLOB '*.tif' OR lower(path) GLOB '*.tiff' OR lower(path) GLOB '*.webp' OR lower(path) GLOB '*.bmp'").map_err(sql)?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO meta VALUES ('pictureReading',?)",
        [picture_reading],
    )
    .map_err(sql)?;
    let mut sync = Sync {
        monitor,
        cancelled,
        pictures,
        db: &tx,
        policy: Policy::new(scope)?,
        now: date(SystemTime::now()),
        visited: 0,
        files: 0,
        reading: Vec::new(),
        complete: true,
        chats_complete: true,
    };
    sync.walk(&scope.root, Path::new(""), &mut Vec::new(), 0)?;
    sync.read_files(progress)?;
    progress.phase(IndexPhase::ReadingChats, None);
    sync.chats()?;
    if sync.complete {
        tx.execute_batch("DELETE FROM files WHERE path NOT IN (SELECT path FROM seen_files)")
            .map_err(sql)?;
    }
    // Only unreferenced sources are collected. Unchanged chunks keep their rowids and vectors.
    tx.execute_batch("CREATE TEMP TABLE unreferenced AS SELECT sha256 FROM contents WHERE NOT EXISTS(SELECT 1 FROM files f WHERE f.sha256=contents.sha256) AND NOT EXISTS(SELECT 1 FROM chat_messages m WHERE m.sha256=contents.sha256); CREATE TEMP TABLE unreferenced_ids AS SELECT id FROM chunks WHERE sha256 IN (SELECT sha256 FROM unreferenced); DELETE FROM chunk_text WHERE rowid IN (SELECT id FROM unreferenced_ids); DELETE FROM vectors WHERE chunk_id IN (SELECT id FROM unreferenced_ids); DELETE FROM embedding_tries WHERE chunk_id IN (SELECT id FROM unreferenced_ids); DELETE FROM chunks WHERE id IN (SELECT id FROM unreferenced_ids); DELETE FROM contents WHERE sha256 IN (SELECT sha256 FROM unreferenced);").map_err(sql)?;
    let walk = json!({"complete":sync.complete,"stoppedBy":if sync.complete{None}else{Some("bound-or-unreadable")},"excluded":{}});
    for (key, value) in [
        ("walk", walk.to_string()),
        ("lastSyncAt", sync.now),
        ("chatsComplete", sync.chats_complete.to_string()),
        ("changeToken", uuid::Uuid::new_v4().to_string()),
        ("passFinished", String::new()),
    ] {
        tx.execute(
            "INSERT OR REPLACE INTO meta(key,value) VALUES(?,?)",
            params![key, value],
        )
        .map_err(sql)?;
    }
    let more = semantic::index_pending(&tx, cancelled, progress)?;
    if cancelled() || mode(scope)? != "on" {
        return Err(invalid(
            "Smart Search stopped before this refresh finished.",
        ));
    }
    scope.verify_root()?;
    tx.commit().map_err(sql)?;
    Ok(more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_reports_its_live_phase_separately_from_committed_counts() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("state");
        let root = fixture.path().join("folder");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        std::fs::write(root.join("notes.txt"), "A searchable fixture.")?;
        set_smart_search_enabled(&state, &folder, true)?;

        let mut observed = Vec::new();
        let mut monitor = |path: &Path| {
            let status = smart_search_status(&state, &folder).expect("read live index status");
            assert!(status.indexing_now);
            assert_eq!(status.last_sync_at, None);
            assert!(
                serde_json::to_value(&status)
                    .unwrap()
                    .get("progress")
                    .is_none()
            );
            observed.push((path.to_owned(), status.progress.unwrap().phase));
        };
        let (finished, _) = refresh_watching(&state, &folder, &mut monitor, &|| false)?;

        assert_eq!(
            observed,
            [
                (root.clone(), IndexPhase::Checking),
                (root.join(".amplefile"), IndexPhase::ReadingChats),
            ]
        );
        assert_eq!(finished.files, Some(1));
        assert!(finished.last_sync_at.is_some());
        assert!(!finished.indexing_now);
        assert!(finished.progress.is_none());
        Ok(())
    }
}
