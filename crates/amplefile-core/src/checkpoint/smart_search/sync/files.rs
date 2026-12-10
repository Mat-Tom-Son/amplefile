//! File discovery, identity rechecks, document reading and publication into the Search index.

use super::super::*;
use super::{
    Sync,
    content::{Chunk, MAX_CHUNKS, chunks, clear_chunks, finish_content, insert_chunks},
};
use crate::error::SearchRefreshProblem;

const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_EXPORT: u64 = 128 * 1024 * 1024;
const READER_VERSION: u32 = 12;
// Version 12 changes failed-read handling. Existing successful snapshots
// from version 11 can keep their Markdown and picture contents.
const INDEXED_CONTENT_READER_VERSION: u32 = 11;
const MAX_WALK: usize = 200_000;
const COMPARE_SLICE: usize = 2_000;
pub(super) const CONTENT_SLICE: usize = 250;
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

impl Sync<'_, '_> {
    pub(super) fn walk(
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

    pub(super) fn compare_files(&mut self) -> crate::CoreResult<usize> {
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

    pub(super) fn read_files(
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
}

impl IndexDb {
    pub(super) fn attach_file_scan(&mut self) -> crate::CoreResult<()> {
        let dir = &self.lease.dir;
        // A refresh owns the scope's refresh lease. Reclaim any scratch file
        // left by an interrupted process before opening a fresh database.
        optional(fs::unlinkat(dir, SCAN_DB, AtFlags::empty()))?;
        fs::openat(
            dir,
            SCAN_DB,
            fs::OFlags::WRONLY | fs::OFlags::CREATE | fs::OFlags::EXCL | fs::OFlags::CLOEXEC,
            fs::Mode::from_raw_mode(0o600),
        )?;
        self.lease.has_scratch = true;
        let index = self.path().ok_or(SearchRefreshProblem::MissingPath)?;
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
