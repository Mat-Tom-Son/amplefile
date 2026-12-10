use super::*;
use rusqlite::{Transaction, TransactionBehavior};
use std::io::BufRead;
const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_EXPORT: u64 = 128 * 1024 * 1024;
const READER_VERSION: u32 = 12;
// Version 12 changes failed-read handling. Existing successful snapshots
// from version 11 can keep their Markdown and picture contents.
const INDEXED_CONTENT_READER_VERSION: u32 = 11;
const MAX_CHUNKS: usize = 2000;
const MAX_WALK: usize = 200_000;
const COMPARE_SLICE: usize = 2_000;
const CONTENT_SLICE: usize = 250;
const GARBAGE_SLICE: u32 = 100;
const CHAT_BYTES: u64 = 16 * 1024 * 1024;
const CHAT_MESSAGES: usize = 5_000;
const CHAT_LINE: usize = 512 * 1024;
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

fn decode_export_prefix(bytes: &[u8], path: &Path) -> Option<String> {
    let bytes = match std::str::from_utf8(bytes) {
        Err(error) if error.error_len().is_none() => &bytes[..error.valid_up_to()],
        _ => bytes,
    };
    search::decode_text(bytes, path)
}
struct Chunk {
    body: String,
    location: Value,
}
fn chunks(text: &str, kind: &str) -> (Vec<Chunk>, bool) {
    let mut result = Vec::new();
    let mut chunk = String::new();
    let mut start = 1;
    let mut count = 0;
    let mut last = 1;
    let mut headings = Vec::new();
    let mut fence = None;
    let flush = |out: &mut Vec<Chunk>, body: &mut String, start, end, headings: &[String]| {
        if !body.is_empty() && out.len() < MAX_CHUNKS {
            let mut location = if kind == "chat" {
                json!({"part":out.len()+1})
            } else {
                json!({"lines":{"start":start,"end":end}})
            };
            if headings.iter().any(|heading| !heading.is_empty()) {
                location["headings"] = json!(
                    headings
                        .iter()
                        .filter(|heading| !heading.is_empty())
                        .collect::<Vec<_>>()
                );
            }
            out.push(Chunk {
                body: std::mem::take(body),
                location,
            });
        }
    };
    for (i, line) in text.lines().enumerate() {
        let num = i + 1;
        if kind == "markdown"
            && let Some((level, title)) = markdown_heading(line, &mut fence)
        {
            flush(&mut result, &mut chunk, start, last, &headings);
            count = 0;
            headings.resize(level - 1, String::new());
            headings.push(title.chars().take(512).collect());
        } else if line.trim().is_empty() && count >= 300 {
            flush(&mut result, &mut chunk, start, last, &headings);
            count = 0
        }
        for word in line.split_whitespace() {
            for (offset, c) in word.chars().enumerate() {
                if result.len() >= MAX_CHUNKS {
                    return (result, true);
                }
                if chunk.len() + c.len_utf8() + 1 > 8000 || (offset == 0 && count >= 400) {
                    flush(&mut result, &mut chunk, start, last, &headings);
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
    flush(&mut result, &mut chunk, start, last, &headings);
    (result, false)
}

fn markdown_heading<'a>(line: &'a str, fence: &mut Option<u8>) -> Option<(usize, &'a str)> {
    let body = line.trim_start_matches(' ');
    if line.len() - body.len() > 3 {
        return None;
    }
    if let Some(mark) = body
        .as_bytes()
        .first()
        .copied()
        .filter(|b| matches!(b, b'`' | b'~'))
        && body
            .as_bytes()
            .iter()
            .take(3)
            .filter(|&&b| b == mark)
            .count()
            == 3
    {
        if *fence == Some(mark) {
            *fence = None;
        } else if fence.is_none() {
            *fence = Some(mark);
        }
        return None;
    }
    let level = body.bytes().take_while(|&b| b == b'#').count();
    let title = &body[level..];
    if fence.is_none() && (1..=6).contains(&level) && title.starts_with(char::is_whitespace) {
        Some((level, title.trim().trim_end_matches('#').trim_end()))
    } else {
        None
    }
}

fn put_content(
    db: &Connection,
    sha: &str,
    kind: &str,
    text: &str,
    now: &str,
) -> crate::CoreResult<()> {
    let (pieces, truncated) = chunks(text, kind);
    put_pieces(db, sha, kind, &pieces, truncated, now)
}
fn put_pieces(
    db: &Connection,
    sha: &str,
    kind: &str,
    pieces: &[Chunk],
    truncated: bool,
    now: &str,
) -> crate::CoreResult<()> {
    if db
        .query_row("SELECT 1 FROM contents WHERE sha256=?", [sha], |_| Ok(()))
        .optional()
        .map_err(sql)?
        .is_some()
    {
        return Ok(());
    }
    clear_chunks(db, sha)?;
    insert_chunks(db, sha, 0, pieces)?;
    finish_content(db, sha, kind, pieces.len(), truncated, now)
}

fn clear_chunks(db: &Connection, sha: &str) -> crate::CoreResult<()> {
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
    Ok(())
}

fn insert_chunks(
    db: &Connection,
    sha: &str,
    offset: usize,
    pieces: &[Chunk],
) -> crate::CoreResult<()> {
    for (i, piece) in pieces.iter().enumerate() {
        let mut zip = DeflateEncoder::new(Vec::new(), Compression::fast());
        zip.write_all(piece.body.as_bytes())?;
        db.execute(
            "INSERT INTO chunks(sha256,ordinal,location,body) VALUES(?,?,?,?)",
            params![
                sha,
                (offset + i) as i64,
                piece.location.to_string(),
                zip.finish()?
            ],
        )
        .map_err(sql)?;
        db.execute(
            "INSERT INTO chunk_text(rowid,text) VALUES(?,?)",
            params![db.last_insert_rowid(), piece.body],
        )
        .map_err(sql)?;
    }
    Ok(())
}

fn finish_content(
    db: &Connection,
    sha: &str,
    kind: &str,
    count: usize,
    truncated: bool,
    now: &str,
) -> crate::CoreResult<()> {
    db.execute(
        "INSERT INTO contents VALUES(?,?,?,?,?)",
        params![sha, kind, count as i64, truncated, now],
    )
    .map_err(sql)?;
    Ok(())
}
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

    fn walk(
        &mut self,
        dir: &OwnedFd,
        rel: &Path,
        git: &mut Vec<Gitignore>,
        depth: usize,
    ) -> crate::CoreResult<()> {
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
            self.check_running()?;
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                self.complete = false;
                continue;
            };
            if matches!(name, "." | "..") {
                continue;
            }
            if matches!(self.walk_stopped_by, Some("files" | "entries")) {
                break;
            }
            if self.visited >= MAX_WALK {
                self.complete = false;
                self.walk_stopped_by = Some("entries");
                break;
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
                        if reader::package_format(&path).is_some()
                            && let Some(member) = reader::package_member(&child).ok()
                        {
                            if self.files >= 50_000 {
                                self.complete = false;
                                self.walk_stopped_by = Some("files");
                                break;
                            }
                            (self.monitor)(&self.policy.scope.path.join(&path));
                            self.observe_file(&path, Some(member))?;
                        } else {
                            self.walk(&child, &path, git, depth + 1)?;
                        }
                    }
                }
                DiskType::Directory => {
                    self.complete = false;
                    self.walk_stopped_by.get_or_insert("depth");
                }
                DiskType::RegularFile if self.files >= 50_000 => {
                    self.complete = false;
                    self.walk_stopped_by = Some("files");
                    break;
                }
                DiskType::RegularFile => {
                    #[cfg(target_os = "macos")]
                    let online_only = stat.st_flags & 0x40000000 != 0;
                    #[cfg(not(target_os = "macos"))]
                    let online_only = false;
                    let file = if online_only {
                        None
                    } else {
                        let file = file_at(dir, name).ok();
                        self.complete &= file.is_some();
                        file
                    };
                    self.observe_file(&path, file)?;
                }
                _ => {}
            }
        }
        if pushed {
            git.pop();
        }
        Ok(())
    }
    fn observe_file(&mut self, path: &Path, file: Option<File>) -> crate::CoreResult<()> {
        self.files += 1;
        let (id, size, mtime) = if let Some(file) = file {
            let info = file.metadata()?;
            (
                Some(identity(&info)),
                Some(info.len() as i64),
                Some(info.mtime() as f64 * 1000. + info.mtime_nsec() as f64 / 1e6),
            )
        } else {
            (None, None, None)
        };
        let name = path_text(path)?;
        self.db
            .prepare_cached(
                "INSERT INTO scan.seen_files(path,identity,size,mtime) VALUES (?,?,?,?)",
            )
            .and_then(|mut stmt| stmt.execute(params![name, id, size, mtime]))
            .map_err(sql)?;
        Ok(())
    }

    fn compare_files(&mut self) -> crate::CoreResult<usize> {
        let mut to_read = 0;
        let mut offset = 0i64;
        loop {
            self.check_running()?;
            let observed = self
                .db
                .prepare_cached(
                    "SELECT rowid,path,identity,size,mtime FROM scan.seen_files
                 WHERE rowid>? AND identity IS NOT NULL ORDER BY rowid LIMIT ?",
                )
                .map_err(sql)?
                .query_map(params![offset, COMPARE_SLICE as u32], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, f64>(4)?,
                    ))
                })
                .map_err(sql)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(sql)?;
            if observed.is_empty() {
                break;
            }
            self.start_slice()?;
            for (row, path, id, size, mtime) in observed {
                offset = row;
                let Some(tries) = self.reader_tries(&path, &id)? else {
                    continue;
                };
                self.db.prepare_cached(
                    "INSERT INTO files(path,size,mtime_ms,identity,status) VALUES(?,?,?,?,'pending')
                     ON CONFLICT(path) DO UPDATE SET status='pending'"
                ).and_then(|mut stmt| stmt.execute(params![path, size, mtime, id])).map_err(sql)?;
                self.db
                    .prepare_cached("UPDATE scan.seen_files SET tries=? WHERE rowid=?")
                    .and_then(|mut stmt| stmt.execute(params![tries, row]))
                    .map_err(sql)?;
                to_read += 1;
            }
            self.commit()?;
        }
        if self.complete {
            loop {
                self.start_slice()?;
                let removed = self.db.execute(
                    "DELETE FROM files WHERE path IN
                     (SELECT path FROM files WHERE path NOT IN (SELECT path FROM scan.seen_files) LIMIT ?)",
                    [COMPARE_SLICE as u32],
                ).map_err(sql)?;
                self.commit()?;
                if removed < COMPARE_SLICE {
                    break;
                }
            }
        }
        Ok(to_read)
    }

    fn read_files(
        &mut self,
        to_read: usize,
        progress: &mut progress::Pass<'_>,
    ) -> crate::CoreResult<()> {
        if to_read == 0 {
            return Ok(());
        }
        let mut done = self.files - to_read;
        progress.phase_at(IndexPhase::ReadingFiles, Some(self.files), done);
        let mut read = self
            .db
            .prepare(
                "SELECT path,identity,tries FROM scan.seen_files WHERE tries IS NOT NULL ORDER BY rowid",
            )
            .map_err(sql)?;
        let mut rows = read.query([]).map_err(sql)?;
        while let Some(row) = rows.next().map_err(sql)? {
            self.check_running()?;
            let path: String = row.get(0).map_err(sql)?;
            let id: String = row.get(1).map_err(sql)?;
            let tries: u32 = row.get(2).map_err(sql)?;
            match self.policy.open_file(Path::new(&path)) {
                Ok((file, package)) => {
                    self.file(file, &path, &id, tries, package)?;
                    if self.transaction.is_some() {
                        self.commit()?;
                    }
                }
                Err(_) => self.complete = false,
            }
            done += 1;
            progress.advance(done);
        }
        Ok(())
    }
    fn reader_tries(&self, path: &str, id: &str) -> crate::CoreResult<Option<u32>> {
        let previous = self
            .db
            .prepare_cached(
                "SELECT status,reader_version,reader_tries FROM files WHERE path=? AND identity=?",
            )
            .map_err(sql)?
            .query_row(params![path, id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, u32>(2)?,
                ))
            })
            .optional()
            .map_err(sql)?;
        let path = Path::new(path);
        let revision = reader::revision(path);
        let version = revision.unwrap_or(READER_VERSION);
        if previous.as_ref().is_some_and(|p| {
            (p.0 == "indexed"
                && if revision.is_some() {
                    p.1 == version
                } else {
                    (INDEXED_CONTENT_READER_VERSION..=version).contains(&p.1)
                        || (kind(path) != Some("markdown")
                            && reader::format(path) != Some("picture"))
                })
                || (p.1 == version
                    && matches!(
                        p.0.as_str(),
                        "unreadable" | "binary" | "too-large" | "unsupported"
                    ))
        }) {
            return Ok(None);
        }
        Ok(Some(
            previous.map_or(0, |p| if p.1 == version { p.2 } else { 0 }),
        ))
    }
    fn write_file_content(
        &mut self,
        sha: &str,
        kind: &str,
        pieces: &[Chunk],
        truncated: bool,
    ) -> crate::CoreResult<bool> {
        self.start_slice()?;
        if self
            .db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM contents WHERE sha256=?)",
                [sha],
                |row| row.get::<_, bool>(0),
            )
            .map_err(sql)?
        {
            return Ok(false);
        }
        clear_chunks(self.db, sha)?;
        let mut slices = pieces.chunks(CONTENT_SLICE).peekable();
        let mut offset = 0;
        while let Some(slice) = slices.next() {
            insert_chunks(self.db, sha, offset, slice)?;
            if slices.peek().is_some() {
                self.next_slice()?;
            }
            offset += slice.len();
        }
        finish_content(self.db, sha, kind, pieces.len(), truncated, &self.now)?;
        Ok(true)
    }

    fn file(
        &mut self,
        mut file: File,
        path: &str,
        id: &str,
        mut tries: u32,
        package: Option<&str>,
    ) -> crate::CoreResult<()> {
        let info = file.metadata()?;
        if identity(&info) != id {
            self.complete = false;
            return Ok(());
        }
        let format = reader::format(Path::new(path));
        let revision = reader::revision(Path::new(path));
        let path_kind = kind(Path::new(path));
        let export = Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["json", "jsonl", "ndjson"]
                    .iter()
                    .any(|kind| kind.eq_ignore_ascii_case(ext))
            });
        let partial_export = export && info.len() > MAX_FILE && info.len() <= MAX_EXPORT;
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
                "xls" | "numbers" => "xlsx",
                "doc" | "ppt" | "pages" | "keynote" | "rtf" | "email" | "epub" | "html" => {
                    "document"
                }
                _ => f,
            })
            .or(path_kind);
        if let Some(kind) = kind
            && (kind != "picture" || self.pictures)
        {
            if info.len() > limit && !partial_export {
                status = "too-large"
            } else {
                let prefix_len = info.len().min(limit);
                let mut bytes = Vec::with_capacity(prefix_len as usize);
                (&mut file).take(prefix_len).read_to_end(&mut bytes)?;
                let mut digest = Sha256::new();
                digest.update(&bytes);
                let mut total = bytes.len() as u64;
                if partial_export {
                    let mut buffer = [0; 64 * 1024];
                    while total < MAX_EXPORT {
                        self.check_running()?;
                        let read = file.read(&mut buffer)?;
                        if read == 0 {
                            break;
                        }
                        total += read as u64;
                        digest.update(&buffer[..read]);
                    }
                }
                if total != info.len() || identity(&file.metadata()?) != id {
                    return Ok(());
                }
                let digest = format!("{:x}", digest.finalize());
                let sha = match format {
                    Some(f) if revision.is_some() => {
                        format!(
                            "{digest}:{}:{}",
                            package.unwrap_or(f),
                            revision.unwrap_or(READER_VERSION)
                        )
                    }
                    Some("pdf") => format!(
                        "{digest}:pdf:{}",
                        if self.pictures { "ocr6" } else { "text" }
                    ),
                    Some("picture") => format!("{digest}:picture:4"),
                    Some("tiff") => format!("{digest}:tiff:4"),
                    Some("email") => format!("{digest}:email:3"),
                    Some(
                        f @ ("doc" | "ppt" | "pages" | "numbers" | "keynote" | "html" | "rtf"
                        | "epub" | "xls"),
                    ) => format!("{digest}:{f}:2"),
                    None if kind == "markdown" => format!("{digest}:markdown:2"),
                    None if partial_export => format!("{digest}:export:1"),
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
                let existing_kind = self
                    .db
                    .query_row("SELECT kind FROM contents WHERE sha256=?", [&sha], |row| {
                        row.get::<_, String>(0)
                    })
                    .optional()
                    .map_err(sql)?;
                let mut content = None;
                if let Some(existing_kind) = existing_kind {
                    if existing_kind == kind {
                        key = Some(sha.clone());
                        status = "indexed";
                    } else {
                        status = "unreadable";
                        reason = Some("content-key-collision");
                    }
                } else if let Some(format) = format {
                    let report = reader::read(
                        package.unwrap_or(format),
                        &bytes,
                        self.pictures && matches!(format, "pdf" | "picture" | "tiff"),
                        self.cancelled,
                    );
                    self.check_running()?;
                    use reader::Outcome::*;
                    match report.outcome {
                        Read => {
                            let mut pieces = Vec::new();
                            let mut cut = report.truncated;
                            for p in report.passages {
                                let converted =
                                    p.location.as_object().is_some_and(|map| map.is_empty());
                                let (mut next, short) =
                                    chunks(&p.text, if converted { "markdown" } else { kind });
                                cut |= short;
                                for chunk in &mut next {
                                    if converted {
                                        if let Some(location) = chunk.location.as_object_mut() {
                                            location.remove("lines");
                                        }
                                    } else {
                                        chunk.location = p.location.clone();
                                    }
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
                            content = Some((pieces, cut));
                        }
                        TooLarge => status = "too-large",
                        Unavailable => {
                            status = "pending";
                            reason = Some("reader-unavailable");
                        }
                        outcome => {
                            let retry = matches!(outcome, TimedOut | ReaderEnded);
                            tries = if retry {
                                tries.saturating_add(1).min(2)
                            } else {
                                0
                            };
                            key = Some(sha.clone());
                            reason = Some(match outcome {
                                Locked => "locked",
                                Damaged => "damaged",
                                TimedOut => "timed-out",
                                _ => "reader-ended",
                            });
                            status = if retry && tries == 1 {
                                "pending"
                            } else {
                                "unreadable"
                            };
                        }
                    }
                } else if let Some(text) = if partial_export {
                    decode_export_prefix(&bytes, Path::new(path))
                } else {
                    search::decode_text(&bytes, Path::new(path))
                } {
                    let (pieces, truncated) = chunks(&text, kind);
                    content = Some((pieces, truncated || partial_export));
                } else {
                    status = "binary"
                }
                if let Some((pieces, truncated)) = content {
                    if self.write_file_content(&sha, kind, &pieces, truncated)? {
                        key = Some(sha);
                        status = "indexed";
                    } else {
                        status = "unreadable";
                        reason = Some("content-key-collision");
                    }
                }
                if identity(&file.metadata()?) != id
                    || (package.is_some()
                        && !self
                            .policy
                            .open_file(Path::new(path))
                            .is_ok_and(|(file, format)| {
                                format == package
                                    && file.metadata().is_ok_and(|info| identity(&info) == id)
                            }))
                {
                    self.transaction.take();
                    return Ok(());
                }
            }
        }
        if self.transaction.is_none() {
            self.start_slice()?;
        }
        let ms = info.mtime() as f64 * 1000. + info.mtime_nsec() as f64 / 1e6;
        self.db
            .prepare_cached(
                "INSERT INTO files(path,size,mtime_ms,identity,sha256,status,indexed_at,reason,reader_version,reader_tries)
                 VALUES(?,?,?,?,?,?,?,?,?,?)
                 ON CONFLICT(path) DO UPDATE SET
                    size=excluded.size, mtime_ms=excluded.mtime_ms, identity=excluded.identity,
                    sha256=excluded.sha256, status=excluded.status, indexed_at=excluded.indexed_at,
                    in_progress=0, unfinished_reads=0, reason=excluded.reason,
                    reader_version=excluded.reader_version, reader_tries=excluded.reader_tries",
            )
            .and_then(|mut stmt| {
                stmt.execute(params![
                    path, info.len() as i64, ms, id, key, status, self.now, reason,
                    revision.unwrap_or(READER_VERSION), tries
                ])
            })
            .map_err(sql)?;
        Ok(())
    }
    fn chats(&mut self) -> crate::CoreResult<()> {
        let meta = self.policy.scope.path.join(".amplefile");
        let root = optional(child_dir(&self.policy.scope.root, ".amplefile"))?;
        if root.is_some() {
            (self.monitor)(&meta);
        }
        if let Some(root) = root
            && let Some(logs) = optional(child_dir(&root, "conversations"))?
        {
            (self.monitor)(&meta.join("conversations"));
            for entry in fs::Dir::read_from(&logs)? {
                self.check_running()?;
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
                if let Some(partial) = self.db.query_row(
                    "SELECT truncated FROM conversations WHERE conversation_id=? AND identity=?",
                    params![id,version], |row| row.get::<_, bool>(0),
                ).optional().map_err(sql)? {
                    self.chats_complete &= !partial;
                    continue;
                }
                let mut summary = crate::chats::SummaryBuilder::new(id);
                let mut reader = BufReader::new((&file).take(CHAT_BYTES));
                self.db
                    .execute("DELETE FROM chat_messages WHERE conversation_id=?", [id])
                    .map_err(sql)?;
                let mut line = Vec::new();
                let mut partial = info.len() > CHAT_BYTES;
                let mut messages = 0;
                loop {
                    self.check_running()?;
                    let Some((oversized, terminated)) = read_chat_line(&mut reader, &mut line)?
                    else {
                        break;
                    };
                    if oversized || (!terminated && info.len() > CHAT_BYTES) {
                        partial = true;
                        continue;
                    }
                    if let Some(m) = crate::chats::parse_line(&line) {
                        if messages == CHAT_MESSAGES {
                            partial = true;
                            break;
                        }
                        messages += 1;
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
                if identity(&file.metadata()?) != version {
                    return Err(invalid("Chat changed during indexing. Retry the refresh.").into());
                }
                if let Some(s) = summary.finish() {
                    self.db.execute("INSERT INTO conversations(conversation_id,identity,truncated,title) VALUES(?,?,?,?) ON CONFLICT(conversation_id) DO UPDATE SET identity=excluded.identity,truncated=excluded.truncated,title=excluded.title",params![id,version,partial,s.title]).map_err(sql)?;
                }
                self.chats_complete &= !partial;
                self.next_slice()?;
            }
        }
        self.db.execute_batch("DELETE FROM conversations WHERE conversation_id NOT IN (SELECT id FROM seen_chats); DELETE FROM chat_messages WHERE conversation_id NOT IN (SELECT conversation_id FROM conversations)").map_err(sql).map_err(Into::into)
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

fn read_chat_line(
    reader: &mut impl BufRead,
    line: &mut Vec<u8>,
) -> crate::CoreResult<Option<(bool, bool)>> {
    line.clear();
    let mut oversized = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok((!line.is_empty() || oversized).then_some((oversized, false)));
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let consumed = newline.map_or(available.len(), |position| position + 1);
        if line.len() + consumed <= CHAT_LINE {
            line.extend_from_slice(&available[..consumed]);
        } else {
            oversized = true;
        }
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(Some((oversized, true)));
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
    Ok(
        optional(fs::statat(&dir, "index.sqlite", AtFlags::SYMLINK_NOFOLLOW).map_err(Into::into))?
            .is_some(),
    )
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

impl IndexDb {
    fn attach_file_scan(&mut self) -> crate::CoreResult<()> {
        let dir = &self.lease.dir;
        // A refresh owns the scope's refresh lease. Reclaim any scratch file
        // left by an interrupted process before opening a fresh database.
        optional(fs::unlinkat(dir, SCAN_DB, AtFlags::empty()).map_err(Into::into))?;
        fs::openat(
            dir,
            SCAN_DB,
            fs::OFlags::WRONLY | fs::OFlags::CREATE | fs::OFlags::EXCL | fs::OFlags::CLOEXEC,
            fs::Mode::from_raw_mode(0o600),
        )?;
        self.lease.has_scratch = true;
        let index = self
            .path()
            .ok_or_else(|| invalid("Missing Smart Search path."))?;
        let scratch = Path::new(index).with_file_name(SCAN_DB);
        self.execute("ATTACH DATABASE ? AS scan", [path_text(&scratch)?])
            .map_err(sql)?;
        self.execute_batch(
            "PRAGMA scan.journal_mode=OFF;
             PRAGMA scan.synchronous=OFF;
             PRAGMA scan.cache_size=-2048;
             CREATE TABLE scan.seen_files(
                 path TEXT PRIMARY KEY, identity TEXT, size INTEGER, mtime REAL, tries INTEGER
             );",
        )
        .map_err(sql)
        .map_err(Into::into)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn rollback_index() -> io::Result<(tempfile::TempDir, PathBuf, ConnectedFolder, Connection)> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("state");
        let root = fixture.path().join("folder");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        std::fs::write(root.join("notes.txt"), "A cobalt archive.")?;
        set_smart_search_enabled(&state, &folder, true)?;
        refresh_smart_search(&state, &folder)?;
        let legacy = Connection::open(
            state
                .join("state/connected-folders")
                .join(state_key(&root))
                .join("index/index.sqlite"),
        )
        .map_err(sql)?;
        let journal: String = legacy
            .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
            .map_err(sql)?;
        assert_eq!(journal, "delete");
        Ok((fixture, state, folder, legacy))
    }

    #[test]
    fn a_legacy_reader_defers_wal_migration_until_the_next_pass() -> io::Result<()> {
        let (_fixture, state, folder, legacy) = rollback_index()?;
        let snapshot = legacy.unchecked_transaction().map_err(sql)?;
        assert_eq!(
            count(&snapshot, "SELECT count(*) FROM files").map_err(sql)?,
            1
        );
        std::fs::write(folder.root.join("new.txt"), "The alpine crossing.")?;

        let (status, retry) = refresh_watching(&state, &folder, &mut |_| {}, &|| false)?;
        assert!(retry);
        assert_eq!(status.files, Some(1));
        assert!(status.progress.is_none());
        assert_eq!(smart_search(&state, &folder, "cobalt", 5)?.hits.len(), 1);
        drop(snapshot);
        let file = legacy.path().expect("on-disk index").to_owned();
        drop(legacy);

        let (status, retry) = refresh_watching(&state, &folder, &mut |_| {}, &|| false)?;
        assert!(!retry);
        assert_eq!(status.files, Some(2));
        let reopened = Connection::open(file).map_err(sql)?;
        let journal: String = reopened
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(sql)?;
        assert_eq!(journal, "wal");
        assert_eq!(smart_search(&state, &folder, "alpine", 5)?.hits.len(), 1);
        Ok(())
    }

    #[test]
    fn a_locked_index_is_busy_in_status_and_ranked_search() -> io::Result<()> {
        let (_fixture, state, folder, legacy) = rollback_index()?;
        legacy.execute_batch("BEGIN EXCLUSIVE").map_err(sql)?;
        let status = smart_search_status(&state, &folder);
        let ranked = smart_search(&state, &folder, "cobalt", 5);
        let is_busy = |error: &crate::CoreError| {
            error.kind() == io::ErrorKind::WouldBlock
                && error.to_string() == "Smart Search is busy. Try again."
        };
        assert!(
            status.as_ref().is_err_and(is_busy) && ranked.as_ref().is_err_and(is_busy),
            "status: {status:?}; ranked: {ranked:?}"
        );

        let everywhere = smart_search_everywhere(&state, "cobalt", &Default::default())?;
        assert!(everywhere.not_indexed.is_empty());
        assert_eq!(everywhere.failed.len(), 1);
        assert_eq!(everywhere.failed[0]["id"], folder.id);

        legacy.execute_batch("ROLLBACK").map_err(sql)?;
        assert_eq!(smart_search_status(&state, &folder)?.files, Some(1));
        assert_eq!(smart_search(&state, &folder, "cobalt", 5)?.hits.len(), 1);
        Ok(())
    }

    #[test]
    fn a_legacy_index_migrates_to_wal_and_readers_keep_their_snapshot() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("state");
        let root = fixture.path().join("folder");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        set_smart_search_enabled(&state, &folder, true)?;
        let note = root.join("notes.txt");
        std::fs::write(&note, "The first revision describes a cobalt archive.")?;
        refresh_smart_search(&state, &folder)?;
        let index = state
            .join("state/connected-folders")
            .join(state_key(&root))
            .join("index");
        let file = index.join("index.sqlite");
        {
            let legacy = Connection::open(&file).map_err(sql)?;
            let mode: String = legacy
                .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
                .map_err(sql)?;
            assert_eq!(mode, "delete");
        }
        refresh_smart_search(&state, &folder)?;
        let scope = Scope::new(&state, &folder, false)?;
        let writer = open_db(&scope, &state, true)?.expect("writer");
        let journal: String = writer
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .map_err(sql)?;
        assert_eq!(journal, "wal");
        for (pragma, want) in [
            ("synchronous", 1),
            ("wal_autocheckpoint", 128),
            ("busy_timeout", 25),
        ] {
            let value: i64 = writer
                .pragma_query_value(None, pragma, |row| row.get(0))
                .map_err(sql)?;
            assert_eq!(value, want, "{pragma}");
        }
        drop(writer);
        assert!(!index.join("index.sqlite-wal").exists());
        assert!(!index.join("index.sqlite-shm").exists());

        // Reset must wait for even a read-only WAL snapshot before unlinking it.
        let (ready, erased) = std::thread::scope(|threads| -> io::Result<_> {
            let reader = open_db(&scope, &state, false)?.expect("reader");
            let snapshot = reader.unchecked_transaction().map_err(sql)?;
            let contents = |db: &Connection| -> io::Result<String> {
                db.query_row(
                    "SELECT identity FROM files WHERE path='notes.txt'",
                    [],
                    |row| row.get(0),
                )
                .map_err(sql)
            };
            let old = contents(&snapshot)?;
            std::fs::write(&note, "The new revision describes the alpine crossing.")?;
            refresh_smart_search(&state, &folder)?;
            assert_eq!(contents(&snapshot)?, old);
            assert_eq!(smart_search(&state, &folder, "alpine", 5)?.hits.len(), 1);
            assert!(index.join("index.sqlite-wal").exists());

            let reset = threads.spawn(|| set_smart_search_master(&state, false));
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            let marker = state.join("search-index-off");
            while !marker.exists() && !reset.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            let ready = marker.exists() && !reset.is_finished() && file.exists();
            drop(snapshot);
            drop(reader);
            Ok((ready, !reset.join().expect("reset thread")?))
        })?;
        assert!(ready && erased);
        assert!(!index.exists());
        assert!(set_smart_search_master(&state, true)?);
        refresh_smart_search(&state, &folder)?;
        assert_eq!(smart_search(&state, &folder, "alpine", 5)?.hits.len(), 1);
        drop(scope);
        assert!(!crate::unregister_folder(&state, &folder)?);
        assert!(!index.exists());
        Ok(())
    }

    #[test]
    fn file_scan_uses_private_scratch_and_cleans_up_after_cancellation() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("profile");
        let root = fixture.path().join("folder");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        std::fs::write(root.join("notes.txt"), "The charcoal drawing.")?;
        set_smart_search_enabled(&state, &folder, true)?;
        let scope = Scope::new(&state, &folder, true)?;
        let index = state
            .join("state/connected-folders")
            .join(state_key(&root))
            .join("index");
        let mut writer = open_db(&scope, &state, true)?.expect("writer");
        let temp: i64 = writer
            .query_row("PRAGMA temp_store", [], |row| row.get(0))
            .map_err(sql)?;
        assert_eq!(temp, 2);
        writer.attach_file_scan()?;
        assert!(index.join(SCAN_DB).is_file());
        let journal: String = writer
            .query_row("PRAGMA scan.journal_mode", [], |row| row.get(0))
            .map_err(sql)?;
        assert_eq!(journal, "off");
        let synchronous: i64 = writer
            .query_row("PRAGMA scan.synchronous", [], |row| row.get(0))
            .map_err(sql)?;
        assert_eq!(synchronous, 0);
        drop(writer);
        assert!(!index.join(SCAN_DB).exists());

        drop(scope);
        std::fs::write(index.join(SCAN_DB), "scratch left by a stopped process")?;
        let walking = Cell::new(false);
        let stop = || walking.get();
        let mut monitor = |_: &Path| {
            assert!(index.join(SCAN_DB).is_file());
            walking.set(true);
        };
        let error = refresh_watching(&state, &folder, &mut monitor, &stop).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(walking.get());
        assert!(!index.join(SCAN_DB).exists());
        refresh_smart_search(&state, &folder)?;
        assert_eq!(smart_search(&state, &folder, "charcoal", 5)?.hits.len(), 1);
        Ok(())
    }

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
            if path == root.join(".amplefile") {
                assert_eq!(status.files, Some(1));
            }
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

    #[test]
    fn a_child_waiting_to_exec_does_not_keep_the_finished_refresh_active() -> io::Result<()> {
        use std::{
            net::Shutdown,
            os::unix::{net::UnixStream, process::CommandExt},
            process::Command,
        };

        struct ReleaseChild(UnixStream);
        impl Drop for ReleaseChild {
            fn drop(&mut self) {
                let _ = self.0.shutdown(Shutdown::Both);
            }
        }

        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("state");
        let root = fixture.path().join("folder");
        std::fs::create_dir(&root)?;
        std::fs::write(root.join("notes.txt"), "A searchable fixture.")?;
        let folder = Registry::connect(&state, &root)?;
        set_smart_search_enabled(&state, &folder, true)?;

        let (observer, child) = UnixStream::pair()?;
        observer.set_read_timeout(Some(Duration::from_secs(60)))?;
        std::thread::scope(|threads| -> io::Result<()> {
            let mut release = ReleaseChild(observer);
            let mut child = Some(child);
            let mut process = None;
            let mut monitor = |_: &Path| {
                if let Some(child) = child.take() {
                    process = Some(threads.spawn(move || {
                        let mut command = Command::new("/bin/sh");
                        command.args(["-c", ":"]);
                        // SAFETY: only async-signal-safe I/O runs between fork and exec.
                        unsafe {
                            command.pre_exec(move || {
                                rustix::io::retry_on_intr(|| rustix::io::write(&child, &[1]))?;
                                rustix::io::retry_on_intr(|| rustix::io::read(&child, &mut [0]))?;
                                Ok(())
                            });
                        }
                        command.status()
                    }));
                    release
                        .0
                        .read_exact(&mut [0])
                        .expect("child reached pre-exec");
                }
            };
            let (finished, _) = refresh_watching(&state, &folder, &mut monitor, &|| false)?;
            let independently_observed = smart_search_status(&state, &folder)?;
            drop(release);
            assert!(
                process
                    .expect("child started")
                    .join()
                    .expect("child joined")?
                    .success()
            );
            assert!(
                !finished.indexing_now,
                "the returned refresh status is still active"
            );
            assert!(!independently_observed.indexing_now);
            Ok(())
        })
    }

    #[test]
    fn a_file_replaced_after_enumeration_waits_for_the_next_index_pass() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("profile");
        let root = fixture.path().join("Project");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        set_smart_search_enabled(&state, &folder, true)?;
        let note = root.join("notes.txt");
        std::fs::write(&note, "before enumeration")?;
        std::fs::write(root.join("stable.txt"), "amber gannet")?;
        let changed = Cell::new(false);
        let replace = || {
            if !changed.get() {
                let status = smart_search_status(&state, &folder).expect("read index progress");
                if let Some(progress) = status.progress
                    && progress.phase == IndexPhase::ReadingFiles
                {
                    assert_eq!(progress.total, Some(2));
                    assert_eq!(progress.done, 0);
                    assert_eq!(
                        smart_search(&state, &folder, "gannet", 8)
                            .expect("recall during refresh")
                            .coverage["running"],
                        true,
                    );
                    std::fs::write(&note, "after enumeration").expect("replace queued file");
                    changed.set(true);
                }
            }
            false
        };
        refresh_watching(&state, &folder, &mut |_| {}, &replace)?;
        assert!(changed.get());
        assert_eq!(smart_search(&state, &folder, "gannet", 8)?.hits.len(), 1);
        assert!(
            smart_search(&state, &folder, "enumeration", 8)?
                .hits
                .is_empty()
        );

        refresh_smart_search(&state, &folder)?;
        let found = smart_search(&state, &folder, "enumeration", 8)?;
        assert_eq!(found.hits.len(), 1);
        assert!(found.hits[0].excerpt.contains("after enumeration"));
        Ok(())
    }

    #[test]
    fn a_content_key_collision_preserves_existing_chunks_and_other_files() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("state");
        let root = fixture.path().join("folder");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        set_smart_search_enabled(&state, &folder, true)?;
        std::fs::write(root.join("original.txt"), "Cobalt archive")?;
        refresh_smart_search(&state, &folder)?;

        let scope = Scope::new(&state, &folder, true)?;
        let db = open_db(&scope, &state, true)?.expect("index database");
        // Construct a retained key from a different reader/file type. Keep
        // its live file and full-text references as an older index would.
        let conflicting = b"Amber collision";
        let key = format!("{:x}:text", Sha256::digest(conflicting));
        db.execute("UPDATE contents SET sha256=?, kind='document'", [&key])
            .map_err(sql)?;
        db.execute("UPDATE chunks SET sha256=?", [&key])
            .map_err(sql)?;
        db.execute("UPDATE files SET sha256=?", [&key])
            .map_err(sql)?;
        std::fs::write(root.join("collision.txt"), conflicting)?;
        std::fs::write(root.join("healthy.txt"), "Cerulean horizon")?;

        for _ in 0..2 {
            let refreshed = refresh_smart_search(&state, &folder)?;
            assert_eq!(refreshed.files, Some(2));
            let row = db
                .query_row(
                    "SELECT status, reason, sha256 FROM files WHERE path='collision.txt'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .map_err(sql)?;
            assert_eq!(
                row,
                ("unreadable".into(), "content-key-collision".into(), None)
            );
            assert_eq!(
                smart_search(&state, &folder, "cobalt", 10)?.hits[0]
                    .path
                    .as_deref(),
                Some("original.txt")
            );
            assert_eq!(
                smart_search(&state, &folder, "cerulean", 10)?.hits[0]
                    .path
                    .as_deref(),
                Some("healthy.txt")
            );
            assert!(smart_search(&state, &folder, "amber", 10)?.hits.is_empty());
        }
        Ok(())
    }

    #[test]
    fn agent_background_updates_wait_for_first_recall() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path();
        let file = state.join("state/amplefile-agent/index/index.sqlite");
        let add = |id: &str, text: &str| {
            crate::append_agent_chat_message(
                state,
                "Research",
                &crate::ChatMessage::turn(id.into(), "user", text.into(), 1_700_000_000_000),
            )
        };
        add("before", "Bluebells in spring")?;
        refresh_agent_watching(state, &mut |_| {}, &|| false)?;
        assert!(!file.exists());

        set_smart_search_master(state, false)?;
        assert!(
            smart_search_agent_chats(state, "bluebells", 10, None)?
                .hits
                .is_empty()
        );
        assert!(!file.exists());
        set_smart_search_master(state, true)?;
        assert!(!file.exists());

        assert_eq!(
            smart_search_agent_chats(state, "bluebells", 10, None)?
                .hits
                .len(),
            1
        );
        assert!(file.exists());
        add("after", "Snowdrops in winter")?;
        refresh_agent_watching(state, &mut |_| {}, &|| false)?;
        let scope = agent_index_scope(state, false)?.expect("Agent Chat scope");
        assert_eq!(status(&scope, state)?.chat_messages, Some(2));
        Ok(())
    }

    #[test]
    fn long_file_chunks_survive_a_root_change_without_publishing_the_file() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let state = fixture.path().join("profile");
        let root = fixture.path().join("Project");
        let moved = fixture.path().join("Detached");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        set_smart_search_enabled(&state, &folder, true)?;
        let count_chunks = CONTENT_SLICE + 15;
        let section = "telescope ".repeat(400);
        std::fs::write(root.join("long.txt"), section.repeat(count_chunks))?;

        let scope = Scope::new(&state, &folder, true)?;
        let db = open_db(&scope, &state, true)?.expect("index database");
        let swap = || {
            if !moved.exists()
                && count(&db, "SELECT count(*) FROM chunks").unwrap() == CONTENT_SLICE
            {
                std::fs::rename(&root, &moved).unwrap();
                std::fs::create_dir(&root).unwrap();
            }
            false
        };
        let error = refresh_watching(&state, &folder, &mut |_| {}, &swap).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The Connected Folder changed during this operation."
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM chunks").map_err(sql)?,
            CONTENT_SLICE
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM files WHERE status='pending'").map_err(sql)?,
            1
        );
        assert_eq!(
            count(&db, "SELECT count(*) FROM files WHERE status='indexed'").map_err(sql)?,
            0
        );
        assert_eq!(count(&db, "SELECT count(*) FROM contents").map_err(sql)?, 0);

        std::fs::remove_dir(&root)?;
        std::fs::rename(moved, &root)?;
        let finished = refresh_smart_search(&state, &folder)?;
        assert_eq!(finished.files, Some(1));
        assert_eq!(finished.chunks, Some(count_chunks));
        assert!(
            !smart_search(&state, &folder, "telescope", 2)?
                .hits
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn stopped_first_refresh_keeps_committed_content_and_resumes() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let state = temp.path().join("profile");
        let root = temp.path().join("Project");
        std::fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        set_smart_search_enabled(&state, &folder, true)?;
        for n in 0..(CONTENT_SLICE + 55) {
            std::fs::write(root.join(format!("note-{n}.txt")), format!("parakeet {n}"))?;
        }
        let checks = Cell::new(0usize);
        let cancel = || {
            let count = checks.get() + 1;
            checks.set(count);
            count.is_multiple_of(20)
                && smart_search_status(&state, &folder).is_ok_and(|status| {
                    status.files.is_some_and(|files| files >= CONTENT_SLICE) && status.indexing_now
                })
        };
        let result = refresh_watching(&state, &folder, &mut |_| {}, &cancel);
        assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::Interrupted));
        let partial = smart_search_status(&state, &folder)?;
        assert!((CONTENT_SLICE..CONTENT_SLICE + 55).contains(&partial.files.unwrap()));
        assert_eq!(partial.last_sync_at, None);
        let scope = Scope::new(&state, &folder, false)?;
        let db = open_db(&scope, &state, false)?.expect("committed index");
        let saved: (String, String) = db
            .query_row(
                "SELECT path,indexed_at FROM files WHERE indexed_at IS NOT NULL ORDER BY path LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(sql)?;
        drop(db);
        drop(scope);
        std::thread::sleep(Duration::from_millis(10));
        let finished = refresh_smart_search(&state, &folder)?;
        assert_eq!(finished.files, Some(CONTENT_SLICE + 55));
        assert_eq!(finished.pending, Some(0));
        assert_ne!(finished.last_sync_at.as_deref(), Some(saved.1.as_str()));
        let scope = Scope::new(&state, &folder, false)?;
        let db = open_db(&scope, &state, false)?.expect("completed index");
        let indexed_at: String = db
            .query_row(
                "SELECT indexed_at FROM files WHERE path=?",
                [&saved.0],
                |row| row.get(0),
            )
            .map_err(sql)?;
        assert_eq!(indexed_at, saved.1);
        Ok(())
    }
}
