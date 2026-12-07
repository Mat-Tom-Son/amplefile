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
        // Readers for formatted documents can later finish these without rebuilding the index.
        "rtf" | "pdf" | "doc" | "docx" | "docm" | "dotx" | "dotm" | "xls" | "xlsx" | "xlsm"
        | "xltx" | "xltm" | "ppt" | "pptx" | "pptm" | "potx" | "potm" | "pages" | "numbers"
        | "key" | "eml" | "epub" | "odt" | "odp" | "ods" | "png" | "jpg" | "jpeg" | "heic"
        | "heif" | "webp" | "gif" | "tiff" | "tif" | "bmp" | "html" | "htm" | "xml" | "csv"
        | "tsv" => None,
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
    if db
        .query_row("SELECT 1 FROM contents WHERE sha256=?", [sha], |_| Ok(()))
        .optional()
        .map_err(sql)?
        .is_some()
    {
        return Ok(());
    }
    let (pieces, truncated) = chunks(text, kind == "chat");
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
    policy: Policy<'s>,
    now: String,
    visited: usize,
    files: usize,
    complete: bool,
    chats_complete: bool,
}
impl Sync<'_, '_> {
    fn walk(
        &mut self,
        dir: &OwnedFd,
        rel: &Path,
        git: &mut Vec<Gitignore>,
        depth: usize,
    ) -> io::Result<()> {
        let mut pushed = false;
        if let Some(rule) = read_gitignore(dir, &self.policy.scope.path.join(rel))? {
            git.push(rule);
            pushed = true
        }
        for entry in fs::Dir::read_from(dir)? {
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
            if self.policy.excluded(&path, ty == DiskType::Directory, git) {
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
                    let path = path_text(&path)?;
                    self.db
                        .execute("INSERT INTO seen_files VALUES (?)", [path])
                        .map_err(sql)?;
                    #[cfg(target_os = "macos")]
                    if stat.st_flags & 0x40000000 != 0 {
                        continue;
                    }
                    let Ok(file) = file_at(dir, name) else {
                        self.complete = false;
                        continue;
                    };
                    self.file(file, path)?;
                }
                _ => {}
            }
        }
        if pushed {
            git.pop();
        }
        Ok(())
    }
    fn file(&self, mut file: File, path: &str) -> io::Result<()> {
        let info = file.metadata()?;
        let id = identity(&info);
        if self
            .db
            .query_row(
                "SELECT 1 FROM files WHERE path=? AND identity=? AND status='indexed'",
                params![path, id],
                |_| Ok(()),
            )
            .optional()
            .map_err(sql)?
            .is_some()
        {
            return Ok(());
        }
        let mut key = None;
        let mut status = "pending";
        if info.len() <= MAX_FILE
            && let Some(kind) = kind(Path::new(path))
        {
            let mut bytes = Vec::with_capacity(info.len() as usize);
            (&mut file).take(MAX_FILE + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 != info.len() || identity(&file.metadata()?) != id {
                return Ok(());
            }
            if let Some(text) = search::decode_text(&bytes) {
                let digest = format!("{:x}", Sha256::digest(&bytes));
                let legacy = self
                    .db
                    .query_row(
                        "SELECT 1 FROM contents WHERE sha256=? AND kind=?",
                        params![digest, kind],
                        |_| Ok(()),
                    )
                    .optional()
                    .map_err(sql)?
                    .is_some();
                let sha = if legacy {
                    digest
                } else {
                    format!("{digest}:{kind}")
                };
                put_content(self.db, &sha, kind, &text, &self.now)?;
                key = Some(sha);
                status = "indexed"
            } else {
                status = "binary"
            }
        }
        let ms = info.mtime() as f64 * 1000. + info.mtime_nsec() as f64 / 1e6;
        self.db.execute("INSERT INTO files(path,size,mtime_ms,identity,sha256,status,indexed_at) VALUES (?,?,?,?,?,?,?) ON CONFLICT(path) DO UPDATE SET size=excluded.size,mtime_ms=excluded.mtime_ms,identity=excluded.identity,sha256=excluded.sha256,status=excluded.status,indexed_at=excluded.indexed_at,in_progress=0,unfinished_reads=0,reason=NULL,reader_version=0,reader_tries=0",params![path,info.len() as i64,ms,id,key,status,self.now]).map_err(sql)?;
        Ok(())
    }
    fn chats(&mut self) -> io::Result<()> {
        let root = child_dir(&self.policy.scope.root, ".amplefile")?;
        if let Some(logs) = optional(child_dir(&root, "conversations"))? {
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
    let scope = Scope::new(state, folder, true)?;
    if mode(&scope)? != "on" {
        return Err(invalid(
            "Enable Smart Search before indexing this Connected Folder.",
        ));
    }
    let mut db = open_db(&scope, state, true)?.unwrap();
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(sql)?;
    tx.execute_batch("CREATE TEMP TABLE seen_files(path TEXT PRIMARY KEY); CREATE TEMP TABLE seen_chats(id TEXT PRIMARY KEY);").map_err(sql)?;
    let mut sync = Sync {
        db: &tx,
        policy: Policy::new(&scope)?,
        now: date(SystemTime::now()),
        visited: 0,
        files: 0,
        complete: true,
        chats_complete: true,
    };
    sync.walk(&scope.root, Path::new(""), &mut Vec::new(), 0)?;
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
    if mode(&scope)? != "on" {
        return Err(invalid(
            "Smart Search stopped before this refresh finished.",
        ));
    }
    scope.verify_root()?;
    tx.commit().map_err(sql)?;
    drop(db);
    status(&scope, state)
}
