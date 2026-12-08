use super::*;
use std::{
    collections::{BinaryHeap, HashMap, VecDeque},
    os::unix::fs::FileExt,
};

#[path = "search_cursor.rs"]
mod search_cursor;

#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub path: Option<PathBuf>,
    pub show_hidden: bool,
    pub cursor: Option<String>,
    pub max_matches: usize,
    pub max_scanned_files: usize,
    pub max_scanned_bytes: usize,
}
impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            path: None,
            show_hidden: false,
            cursor: None,
            max_matches: 200,
            max_scanned_files: 5_000,
            max_scanned_bytes: 8 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameMatch {
    pub path: String,
    pub name: String,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    pub updated_at: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextMatch {
    pub path: String,
    pub line: u64,
    pub preview: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}
#[derive(Default, Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameCoverage {
    pub visited_entries: usize,
    pub complete: bool,
}
#[derive(Clone, Debug, Default)]
pub struct SearchCoverage {
    pub ignored: u64,
    pub internal: u64,
    pub symbolic_link: u64,
    pub binary: u64,
    pub unreadable: u64,
    pub changed: u64,
    pub non_regular: u64,
    pub scanned_bytes: usize,
    pub visited_entries: usize,
    pub complete: bool,
    pub names: Option<NameCoverage>,
    pub text_complete: bool,
    standard: bool,
    hidden: u64,
    generated: u64,
    other_filesystem: u64,
    oversized: u64,
    stopped_by: Option<&'static str>,
}
impl Serialize for SearchCoverage {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut keys = s.serialize_map(None)?;
        for (k, v) in [
            ("internal", self.internal),
            ("symbolicLink", self.symbolic_link),
            ("binary", self.binary),
            ("unreadable", self.unreadable),
            ("changed", self.changed),
            ("nonRegular", self.non_regular),
        ] {
            keys.serialize_entry(k, &v)?;
        }
        keys.serialize_entry("scannedBytes", &self.scanned_bytes)?;
        keys.serialize_entry("consistency", "live")?;
        keys.serialize_entry("complete", &self.complete)?;
        if self.standard {
            keys.serialize_entry("visitedEntries", &self.visited_entries)?;
            keys.serialize_entry("stoppedBy", &self.stopped_by)?;
            keys.serialize_entry("hidden", &self.hidden)?;
            keys.serialize_entry("generated", &self.generated)?;
            keys.serialize_entry("otherFilesystem", &self.other_filesystem)?;
            keys.serialize_entry("oversized", &self.oversized)?;
        } else {
            keys.serialize_entry("ignored", &self.ignored)?;
            keys.serialize_entry("names", &self.names)?;
            keys.serialize_entry("textComplete", &self.text_complete)?;
        }
        keys.end()
    }
}
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub query: String,
    pub names: Vec<NameMatch>,
    pub files: Vec<TextMatch>,
    pub chats: Vec<ChatMatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected_folders: Option<Vec<EncounteredFolder>>,
    pub scanned_files: usize,
    pub truncated: bool,
    pub next_cursor: Option<String>,
    pub coverage: SearchCoverage,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EncounteredFolder {
    pub connected_folder_id: String,
    pub path: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Frame {
    path: String,
    dev: u64,
    ino: u64,
    after: Option<String>,
    #[serde(skip)]
    batch: VecDeque<String>,
    #[serde(skip)]
    eof: bool,
}
#[derive(Serialize, Deserialize)]
struct Position {
    path: String,
    version: String,
    offset: u64,
    line: u64,
    matched: bool,
    tail: String,
    undecoded: Vec<u8>,
    #[serde(default)]
    encoding: Option<Encoding>,
    #[serde(default)]
    sample: Sample,
}
#[derive(Serialize, Deserialize)]
struct Cursor {
    #[serde(default)]
    names: Option<NameWalk>,
    scope: String,
    stack: Vec<Frame>,
    current: Option<Position>,
    incomplete: bool,
    #[serde(default)]
    transcript: ChatCursor,
}
#[derive(Serialize, Deserialize, Default)]
struct NameWalk {
    stack: Vec<Frame>,
    incomplete: bool,
}
fn name_row(
    scope: &Scope,
    p: &Path,
    n: &str,
    metadata: &Metadata,
) -> io::Result<Option<NameMatch>> {
    let mut hit = row(path_text(p)?, n, metadata)?;
    if metadata.is_symlink() {
        let actual = scope.path.join(p);
        let target = std::fs::metadata(&actual).ok();
        if target.as_ref().is_some_and(|m| !m.is_dir() && !m.is_file()) {
            return Ok(None);
        }
        let location = actual
            .canonicalize()
            .or_else(|_| {
                let parent = actual.parent().ok_or_else(|| invalid("Invalid symbolic link parent."))?;
                std::fs::read_link(&actual).map(|target| parent.join(target))
            })?;
        let kind = if target.as_ref().is_some_and(|m| m.is_dir()) {
            "folder"
        } else if target.is_some() {
            "file"
        } else {
            "missing"
        };
        hit.kind = if kind == "folder" { "folder" } else { "file" };
        hit.link = Some(serde_json::json!({"target":kind,"targetPath":location}));
        // The release lists links with Node’s non-bigint Stats Date, which rounds fractional milliseconds.
        let shown = target.as_ref().unwrap_or(metadata);
        let millis = (shown.mtime() as f64 * 1000. + shown.mtime_nsec() as f64 / 1_000_000. + 0.5)
            .floor() as i64;
        hit.updated_at = DateTime::from_timestamp_millis(millis)
            .ok_or_else(|| invalid("Invalid link date."))?
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        hit.size_bytes = target.filter(|m| m.is_file()).map(|m| m.len());
    }
    Ok(Some(hit))
}
fn name_page(
    scope: &Scope,
    walk: &mut NameWalk,
    needle: &str,
    rules: &Gitignore,
    results: &mut Vec<NameMatch>,
    mut visited: usize,
) -> io::Result<NameCoverage> {
    while let Some(frame) = walk.stack.last_mut() {
        let Ok(dir) = dir_at(scope, Path::new(&frame.path)) else {
            walk.incomplete = true;
            walk.stack.pop();
            continue;
        };
        let st = fs::fstat(&dir)?;
        if crate::portable::device(&st) != frame.dev || st.st_ino != frame.ino {
            walk.incomplete = true;
            walk.stack.pop();
            continue;
        }
        if frame.batch.is_empty() && !frame.eof {
            match next_batch(&dir, frame) {
                Ok(unreadable) => walk.incomplete |= unreadable > 0,
                Err(_) => {
                    walk.incomplete = true;
                    walk.stack.pop();
                    continue;
                }
            }
        }
        let Some(name) = frame.batch.pop_front() else {
            walk.stack.pop();
            continue;
        };
        let path = Path::new(&frame.path).join(&name);
        if ignored(scope, &path, rules) {
            frame.after = Some(name);
            continue;
        }
        let info = match fs::statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW) {
            Ok(s) => s,
            Err(_) => {
                walk.incomplete = true;
                frame.after = Some(name);
                continue;
            }
        };
        if !matches!(
            DiskType::from_raw_mode(info.st_mode),
            DiskType::Directory | DiskType::RegularFile | DiskType::Symlink
        ) {
            frame.after = Some(name);
            continue;
        }
        if visited >= 20_000 || results.len() >= 500 {
            break;
        }
        visited += 1;
        frame.after = Some(name.clone());
        if name.to_lowercase().contains(needle) {
            let matched = std::fs::symlink_metadata(scope.path.join(&path)).and_then(|m| {
                if m.ino() != info.st_ino || m.dev() != crate::portable::device(&info) {
                    return Ok(None);
                }
                name_row(scope, &path, &name, &m)
            });
            match matched {
                Ok(Some(row)) => results.push(row),
                _ => walk.incomplete = true,
            }
        }
        if DiskType::from_raw_mode(info.st_mode) == DiskType::Directory {
            let child = child_dir(&dir, &name).and_then(|d| {
                scope.assert_own_dir(&d)?;
                new_frame(&d, &path)
            });
            match child {
                Ok(f) => walk.stack.push(f),
                Err(_) => walk.incomplete = true,
            }
        }
    }
    Ok(NameCoverage {
        visited_entries: visited,
        complete: walk.stack.is_empty() && !walk.incomplete,
    })
}
fn version(m: &Metadata) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    )
}
fn new_frame(dir: &OwnedFd, path: &Path) -> io::Result<Frame> {
    let x = fs::fstat(dir)?;
    Ok(Frame {
        path: path_text(path)?.into(),
        dev: crate::portable::device(&x),
        ino: x.st_ino,
        after: None,
        batch: VecDeque::new(),
        eof: false,
    })
}
fn dir_at(scope: &Scope, path: &Path) -> io::Result<OwnedFd> {
    if path.as_os_str().is_empty() {
        return Ok(rustix::io::dup(&scope.root)?);
    }
    let (dir, name) = scope.parent(path)?;
    let fd = child_dir(&dir, &name)?;
    scope.assert_own_dir(&fd)?;
    Ok(fd)
}
fn next_batch(dir: &OwnedFd, frame: &mut Frame) -> io::Result<u64> {
    // Fixed working set even for directories with millions of names.
    let mut heap = BinaryHeap::new();
    let mut candidates = 0;
    let mut unreadable = 0;
    for entry in fs::Dir::read_from(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            unreadable += u64::from(frame.after.is_none());
            continue;
        };
        if matches!(name, "." | "..") || frame.after.as_deref().is_some_and(|s| name <= s) {
            continue;
        }
        candidates += 1;
        if heap.len() < 128 {
            heap.push(name.to_owned())
        } else if let Some(mut last) = heap.peek_mut()
            && name < last.as_str()
        {
            *last = name.to_owned();
        }
    }
    frame.eof = candidates <= 128;
    frame.batch = heap.into_sorted_vec().into();
    Ok(unreadable)
}
fn file_start(path: &str, m: &Metadata) -> Position {
    Position {
        path: path.into(),
        version: version(m),
        offset: 0,
        line: 1,
        matched: false,
        tail: String::new(),
        undecoded: vec![],
        encoding: None,
        sample: Sample::default(),
    }
}
fn ignored(scope: &Scope, path: &Path, rules: &Gitignore) -> bool {
    scope.contains(path).is_err()
        || path
            .components()
            .any(|c| c.as_os_str().to_str().is_some_and(always_hidden))
        || rules
            .matched_path_or_any_parents(scope.path.join(path), true)
            .is_ignore()
}
fn row(path: &str, name: &str, meta: &Metadata) -> io::Result<NameMatch> {
    Ok(NameMatch {
        path: path.into(),
        name: name.into(),
        link: None,
        kind: if meta.is_dir() {
            "folder"
        } else if meta.is_symlink() {
            "symlink"
        } else {
            "file"
        },
        size_bytes: meta.is_file().then_some(meta.len()),
        updated_at: date(meta.modified()?),
    })
}

#[derive(Serialize, Deserialize, Copy, Clone)]
enum Encoding {
    Utf8,
    Le,
    Be,
}
#[derive(Default, Serialize, Deserialize)]
struct Sample {
    n: usize,
    prefix: Vec<u8>,
    control: usize,
    nuls: usize,
    le: usize,
    be: usize,
    previous: u8,
}
impl Sample {
    fn count(&mut self, data: &[u8]) {
        fn ascii(b: u8) -> bool {
            b.is_ascii_graphic() || matches!(b, b' ' | b'\t' | b'\r' | b'\n')
        }
        for &b in data {
            if self.prefix.len() < 4 {
                self.prefix.push(b)
            }
            self.control += usize::from(b < 9 || (b > 13 && b < 32));
            self.nuls += usize::from(b == 0);
            if self.n % 2 == 1 {
                self.le += usize::from(ascii(self.previous) && b == 0);
                self.be += usize::from(self.previous == 0 && ascii(b));
            }
            self.previous = b;
            self.n += 1;
        }
    }
    fn encoding(&self) -> Option<Encoding> {
        let p = self.prefix.as_slice();
        if p == [255, 254, 0, 0] || p == [0, 0, 254, 255] {
            return None;
        }
        if p.starts_with(&[255, 254]) {
            return Some(Encoding::Le);
        }
        if p.starts_with(&[254, 255]) {
            return Some(Encoding::Be);
        }
        if self.nuls == 0 && self.control * 10 <= self.n {
            return Some(Encoding::Utf8);
        }
        let pairs = self.n / 2;
        if pairs >= 4 && self.le * 100 >= 65 * pairs && self.be * 100 <= 5 * pairs {
            return Some(Encoding::Le);
        }
        if pairs >= 4 && self.be * 100 >= 65 * pairs && self.le * 100 <= 5 * pairs {
            return Some(Encoding::Be);
        }
        None
    }
}

fn decode(data: &[u8], encoding: Encoding, end: bool) -> Option<(String, usize)> {
    match encoding {
        Encoding::Utf8 => {
            let n = match std::str::from_utf8(data) {
                Ok(_) => data.len(),
                Err(e) if !end && e.error_len().is_none() => e.valid_up_to(),
                _ => return None,
            };
            Some((std::str::from_utf8(&data[..n]).ok()?.to_owned(), n))
        }
        Encoding::Le | Encoding::Be => {
            let unit = |pair: &[u8]| {
                if matches!(encoding, Encoding::Le) {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            };
            if end && !data.len().is_multiple_of(2) {
                return None;
            }
            let mut n = data.len() & !1;
            if n >= 2 && !end && (0xd800..=0xdbff).contains(&unit(&data[n - 2..n])) {
                n -= 2
            }
            let units = data[..n].as_chunks::<2>().0.iter().map(|p| unit(p));
            let text = char::decode_utf16(units)
                .collect::<Result<String, _>>()
                .ok()?;
            if text
                .chars()
                .any(|c| matches!(c as u32,1..=8|14..=31|127..=159))
            {
                return None;
            }
            Some((text, n))
        }
    }
}

fn scan(
    file: &File,
    pos: &mut Position,
    full_size: u64,
    needle: &str,
    max_bytes: usize,
    max_matches: usize,
    page: &mut SearchPage,
) -> io::Result<bool> {
    let mut buf = [0u8; 65536];
    if pos.encoding.is_none() {
        let target = (full_size.min(8192)) as usize;
        if pos.sample.n < target {
            let n = (target - pos.sample.n).min(max_bytes - page.coverage.scanned_bytes);
            let read = file.read_at(&mut buf[..n], pos.sample.n as u64)?;
            pos.sample.count(&buf[..read]);
            page.coverage.scanned_bytes += read;
            if read < n {
                page.coverage.changed += 1;
                return Ok(true);
            }
            if pos.sample.n < target {
                return Ok(false);
            }
        }
        pos.encoding = pos.sample.encoding();
        pos.sample = Sample::default();
    }
    let Some(encoding) = pos.encoding else {
        page.coverage.binary += 1;
        return Ok(true);
    };
    while pos.offset < full_size
        && page.coverage.scanned_bytes < max_bytes
        && page.files.len() + page.names.len() < max_matches
    {
        let n = (max_bytes - page.coverage.scanned_bytes)
            .min(buf.len())
            .min((full_size - pos.offset) as usize);
        let read = file.read_at(&mut buf[..n], pos.offset)?;
        if read == 0 {
            page.coverage.changed += 1;
            return Ok(true);
        }
        page.coverage.scanned_bytes += read;
        let carry = pos.undecoded.len();
        if carry as u64 > pos.offset {
            return Err(invalid("Invalid search cursor."));
        }
        let base = pos.offset - carry as u64;
        pos.undecoded.extend_from_slice(&buf[..read]);
        let Some((text, decoded)) = decode(
            &pos.undecoded,
            encoding,
            pos.offset + read as u64 >= full_size,
        ) else {
            page.coverage.binary += 1;
            return Ok(true);
        };
        if text.contains('\0') {
            page.coverage.binary += 1;
            return Ok(true);
        }
        let mut consumed = 0;
        for line in text.split_inclusive('\n') {
            let bytes = if matches!(encoding, Encoding::Utf8) {
                line.len()
            } else {
                line.encode_utf16().count() * 2
            };
            consumed += bytes;
            let content = if base == 0 && consumed == bytes {
                line.trim_start_matches('\u{feff}')
            } else {
                line
            };
            pos.tail.push_str(content.trim_end_matches(['\r', '\n']));
            if !pos.matched
                && let lower = pos.tail.to_lowercase()
                && let Some(index) = lower.find(needle)
            {
                let preview = match_preview(
                    &pos.tail,
                    lower[..index].chars().count(),
                    needle.chars().count(),
                );
                page.files.push(TextMatch {
                    path: pos.path.clone(),
                    line: pos.line,
                    preview,
                    size_bytes: page.coverage.standard.then_some(full_size),
                    updated_at: if page.coverage.standard {
                        Some(date(file.metadata()?.modified()?))
                    } else {
                        None
                    },
                });
                if page.coverage.standard {
                    return Ok(true);
                }
                pos.matched = true;
            }
            if line.ends_with('\n') {
                pos.line = pos.line.saturating_add(1);
                pos.tail.clear();
                pos.matched = false;
            } else {
                let keep = needle.chars().count() + 80;
                if let Some((i, c)) = pos.tail.char_indices().rev().nth(keep) {
                    pos.tail.drain(..i + c.len_utf8());
                }
            }
            if page.names.len() + page.files.len() >= max_matches {
                break;
            }
        }
        if consumed < decoded {
            pos.offset = base + consumed as u64;
            pos.undecoded.clear();
            break;
        }
        pos.undecoded.drain(..decoded);
        pos.offset += read as u64;
    }
    Ok(pos.offset >= full_size)
}

fn scan_candidate(page: &mut SearchPage, path: &str, meta: &Metadata) -> Option<Position> {
    if page.coverage.standard {
        let extension = Path::new(path)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(
            extension.as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "heic"
                | "heif"
                | "tif"
                | "tiff"
                | "bmp"
                | "ico"
                | "icns"
                | "raw"
                | "cr2"
                | "nef"
                | "dng"
                | "psd"
                | "mp3"
                | "m4a"
                | "aac"
                | "wav"
                | "flac"
                | "ogg"
                | "opus"
                | "aiff"
                | "mp4"
                | "m4v"
                | "mov"
                | "avi"
                | "mkv"
                | "webm"
                | "wmv"
                | "zip"
                | "gz"
                | "tgz"
                | "bz2"
                | "xz"
                | "zst"
                | "7z"
                | "rar"
                | "tar"
                | "dmg"
                | "iso"
                | "pkg"
                | "deb"
                | "rpm"
                | "appimage"
                | "pdf"
                | "docx"
                | "xlsx"
                | "pptx"
                | "doc"
                | "xls"
                | "ppt"
                | "odt"
                | "ods"
                | "odp"
                | "pages"
                | "numbers"
                | "key"
                | "epub"
                | "exe"
                | "dll"
                | "so"
                | "dylib"
                | "o"
                | "a"
                | "class"
                | "jar"
                | "wasm"
                | "pyc"
                | "node"
                | "sqlite"
                | "db"
                | "woff"
                | "woff2"
                | "ttf"
                | "otf"
        ) {
            page.coverage.binary += 1;
            return None;
        }
        if meta.len() > 8 * 1024 * 1024 {
            page.coverage.oversized += 1;
            return None;
        }
    }
    Some(file_start(path, meta))
}

pub fn search_files(
    state: &Path,
    folder: &ConnectedFolder,
    query: &str,
    options: &SearchOptions,
) -> io::Result<SearchPage> {
    search_connected_folder(state, folder, query, options, true, false)
}
pub fn search_connected_folder(
    state: &Path,
    folder: &ConnectedFolder,
    query: &str,
    options: &SearchOptions,
    include_files: bool,
    include_chats: bool,
) -> io::Result<SearchPage> {
    if !include_files && !include_chats {
        return Err(invalid("Choose files or Chats to search."));
    }
    run_search(
        Scope::new(state, folder, false)?,
        query,
        options,
        None,
        include_files,
        include_chats,
    )
}

pub fn search_standard_folder(
    state: &Path,
    root: &Path,
    query: &str,
    options: &SearchOptions,
) -> io::Result<SearchPage> {
    let lease = optional(root_dir(state))?;
    if let Some(dir) = &lease {
        fs::flock(dir, FlockOperation::LockShared)?
    }
    crate::assert_plain_path(state, root, false)?;
    let root = std::fs::canonicalize(root)?;
    let data = registry_data(state)?.1;
    let owners = data
        .connected_folders
        .iter()
        .filter(|folder| {
            !data
                .pending_removals
                .iter()
                .any(|removal| removal.connected_folder_id == folder.id)
        })
        .filter_map(|folder| {
            let metadata = std::fs::metadata(&folder.root).ok()?;
            Some(((metadata.dev(), metadata.ino()), folder.id.clone()))
        })
        .collect();
    let private = crate::connect::projected_path(state)?;
    let protected = std::iter::once(private)
        .chain(data.connected_folders.into_iter().map(|f| f.root))
        .chain(
            data.pending_removals
                .into_iter()
                .map(|r| r.connected_folder_root),
        );
    let mut nested = Vec::new();
    let mut nested_ids = HashSet::new();
    for p in protected {
        if let Ok(sub) = p.strip_prefix(&root) {
            nested.push(sub.to_path_buf())
        }
        if let Ok(m) = std::fs::metadata(p) {
            nested_ids.insert((m.dev(), m.ino()));
        }
    }
    let scope = Scope {
        _state_lease: lease,
        root: crate::portable::root_dir_no_link(&root)?,
        path: root,
        nested,
        nested_ids,
        folder_state: None,
        id: "standard-folder".into(),
    };
    run_search(scope, query, options, Some(&owners), true, false)
}
fn run_search(
    scope: Scope,
    query: &str,
    options: &SearchOptions,
    standard_owners: Option<&HashMap<(u64, u64), String>>,
    include_files: bool,
    include_chats: bool,
) -> io::Result<SearchPage> {
    let plain = standard_owners.is_some();
    let volume = fs::fstat(&scope.root)?.st_dev;
    let skip_plain = |path: &Path| {
        plain
            && path.components().any(|c| {
                let part = c.as_os_str().to_str().unwrap_or("");
                excluded(part) || (!options.show_hidden && part.starts_with('.'))
            })
    };
    let query = query.trim();
    if query.is_empty() {
        return Err(invalid("Enter something to search for."));
    }
    if query.encode_utf16().count() > 64 * 1024 {
        return Err(invalid("Search text is too long."));
    }
    for (value, maximum) in [
        (options.max_matches, 1_000),
        (options.max_scanned_files, 50_000),
        (options.max_scanned_bytes, 64 * 1024 * 1024),
    ] {
        if !(1..=maximum).contains(&value) {
            return Err(invalid(&format!(
                "Search page budget must be between 1 and {maximum}."
            )));
        }
    }
    let needle = query.to_lowercase();
    let selected = options
        .path
        .as_deref()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new(""));
    let patterns = scope
        .folder_state
        .as_ref()
        .map(|f| optional(json_at::<serde_json::Value>(f, "ignore.json", 1024 * 1024)))
        .transpose()?
        .flatten();
    let rules = if let Some(f) = scope.folder_state.as_ref() {
        configured_rules(f, &scope.path)?
    } else {
        GitignoreBuilder::new(&scope.path)
            .build()
            .map_err(io::Error::other)?
    };
    if !selected.as_os_str().is_empty() {
        relative(selected)?;
        scope.check_read_path(selected)?;
        if skip_plain(selected) || ignored(&scope, selected, &rules) {
            return Err(invalid("The selected path is outside the search."));
        }
    }
    let signature = hex_digest(&serde_json::to_vec(&(
        &scope.id,
        options.show_hidden,
        include_files,
        include_chats,
        plain,
        &scope.path,
        selected,
        query,
        &scope.nested,
        patterns,
    ))?);
    let mut page = SearchPage {
        query: query.into(),
        connected_folders: plain.then(Vec::new),
        ..Default::default()
    };
    page.coverage.standard = plain;
    let mut first_visited = 0;
    let mut cursor = if let Some(encoded) = options.cursor.as_deref() {
        let cursor = search_cursor::decode(encoded)?;
        let permitted = |path: &str| {
            let path = Path::new(path);
            (path.as_os_str().is_empty() || relative(path).is_ok())
                && path.starts_with(selected)
                && !skip_plain(path)
                && !ignored(&scope, path, &rules)
        };
        if signature != cursor.scope
            || cursor.names.as_ref().is_some_and(|n| {
                n.stack.len() > 1024 || n.stack.iter().any(|f| !permitted(&f.path))
            })
            || cursor.stack.len() > 1024
            || cursor.stack.iter().any(|f| !permitted(&f.path))
            || cursor
                .current
                .as_ref()
                .is_some_and(|p| p.path.is_empty() || !permitted(&p.path) || p.undecoded.len() > 3)
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Search selection or ignore rules changed. Start the search again.",
            ));
        }
        cursor
    } else {
        let mut cursor = Cursor {
            scope: signature,
            names: None,
            stack: vec![],
            current: None,
            incomplete: false,
            transcript: ChatCursor::default(),
        };
        if !include_files {
            if !selected.as_os_str().is_empty() {
                return Err(invalid("A file selection requires file search."));
            }
        } else if selected.as_os_str().is_empty() {
            cursor.stack.push(new_frame(&scope.root, selected)?);
        } else {
            let (parent, name) = scope.parent(selected)?;
            let info = fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
            match DiskType::from_raw_mode(info.st_mode) {
                DiskType::Directory => cursor
                    .stack
                    .push(new_frame(&dir_at(&scope, selected)?, selected)?),
                DiskType::RegularFile => {
                    first_visited = 1;
                    let m = file_at(&parent, &name)?.metadata()?;
                    if name.to_lowercase().contains(&needle) {
                        page.names.push(row(path_text(selected)?, &name, &m)?);
                    }
                    cursor.current = scan_candidate(&mut page, path_text(selected)?, &m);
                }
                DiskType::Symlink if !plain => {
                    first_visited = 1;
                    page.coverage.symbolic_link += 1;
                    if name.to_lowercase().contains(&needle)
                        && let Some(r) = name_row(
                            &scope,
                            selected,
                            &name,
                            &std::fs::symlink_metadata(scope.path.join(selected))?,
                        )?
                    {
                        page.names.push(r);
                    }
                }
                _ => page.coverage.non_regular += 1,
            }
        }
        if include_files && !plain {
            cursor.names = Some(NameWalk {
                stack: cursor.stack.clone(),
                incomplete: false,
            });
        }
        cursor
    };
    let mut independent = if plain {
        vec![]
    } else {
        std::mem::take(&mut page.names)
    };
    if let Some(names) = cursor.names.as_mut() {
        page.coverage.names = Some(name_page(
            &scope,
            names,
            &needle,
            &rules,
            &mut independent,
            first_visited,
        )?);
    }
    while page.files.len() + page.names.len() < options.max_matches
        && page.scanned_files < options.max_scanned_files
        && page.coverage.scanned_bytes < options.max_scanned_bytes
        && page.coverage.visited_entries
            < if plain {
                20_000
            } else {
                options.max_scanned_files
            }
    {
        if let Some(pos) = cursor.current.as_mut() {
            page.scanned_files += 1;
            let opened = scope
                .parent(Path::new(&pos.path))
                .and_then(|(dir, name)| file_at(&dir, &name));
            let keep = page.files.len();
            let previous_binary = page.coverage.binary;
            match opened {
                Ok(file) if version(&file.metadata()?) == pos.version => {
                    let done = scan(
                        &file,
                        pos,
                        file.metadata()?.len(),
                        &needle,
                        options.max_scanned_bytes,
                        options.max_matches,
                        &mut page,
                    )?;
                    if version(&file.metadata()?) != pos.version {
                        page.files.truncate(keep);
                        page.coverage.changed += 1;
                        cursor.current = None;
                    } else if done {
                        if previous_binary != page.coverage.binary {
                            page.files.truncate(keep)
                        }
                        cursor.current = None;
                    }
                }
                _ => {
                    cursor.current = None;
                    page.coverage.changed += 1;
                }
            }
            continue;
        }
        let Some(frame) = cursor.stack.last_mut() else {
            break;
        };
        let opened = dir_at(&scope, Path::new(&frame.path));
        let Ok(dir) = opened else {
            page.coverage.unreadable += 1;
            cursor.stack.pop();
            continue;
        };
        let info = fs::fstat(&dir)?;
        if crate::portable::device(&info) != frame.dev || info.st_ino != frame.ino {
            page.coverage.changed += 1;
            cursor.stack.pop();
            continue;
        }
        if frame.batch.is_empty() && !frame.eof {
            page.coverage.unreadable += next_batch(&dir, frame)?;
        }
        let Some(name) = frame.batch.pop_front() else {
            cursor.stack.pop();
            continue;
        };
        frame.after = Some(name.clone());
        page.coverage.visited_entries += 1;
        let path = Path::new(&frame.path).join(&name);
        if always_hidden(&name) {
            page.coverage.internal += 1;
            continue;
        }
        if !plain && scope.contains(&path).is_err() {
            page.coverage.internal += 1;
            continue;
        }
        if skip_plain(&path) || !plain && ignored(&scope, &path, &rules) {
            if plain {
                if !options.show_hidden
                    && path
                        .components()
                        .any(|c| c.as_os_str().as_encoded_bytes().starts_with(b"."))
                {
                    page.coverage.hidden += 1
                } else {
                    page.coverage.generated += 1
                }
            }
            page.coverage.ignored += 1;
            continue;
        }
        let text = path_text(&path)?;
        let Ok(info) = fs::statat(&dir, name.as_str(), AtFlags::SYMLINK_NOFOLLOW) else {
            page.coverage.unreadable += 1;
            continue;
        };
        #[cfg(target_os = "macos")]
        if info.st_flags & 0x40000000 != 0 {
            page.coverage.ignored += 1;
            continue;
        }
        if plain && info.st_dev != volume {
            page.coverage.other_filesystem += 1;
            page.coverage.ignored += 1;
            continue;
        }
        let kind = DiskType::from_raw_mode(info.st_mode);
        if plain && kind != DiskType::Directory && scope.contains(&path).is_err() {
            page.coverage.internal += 1;
            continue;
        }
        match kind {
            DiskType::Directory => {
                if let Some((owners, seen)) = standard_owners.zip(page.connected_folders.as_mut())
                    && let Some(id) = owners.get(&(crate::portable::device(&info), info.st_ino))
                {
                    if name.to_lowercase().contains(&needle) {
                        let child = child_dir(&dir, &name)?;
                        page.names
                            .push(row(text, &name, &File::from(child).metadata()?)?);
                    }
                    seen.push(EncounteredFolder {
                        connected_folder_id: id.clone(),
                        path: text.into(),
                    });
                    continue;
                }
                if scope.contains(&path).is_err() {
                    page.coverage.internal += 1;
                    continue;
                }
                let Ok(child) = child_dir(&dir, &name) else {
                    page.coverage.unreadable += 1;
                    continue;
                };
                if plain
                    && ["CACHEDIR.TAG", "pyvenv.cfg"]
                        .iter()
                        .any(|n| fs::statat(&child, *n, AtFlags::SYMLINK_NOFOLLOW).is_ok())
                {
                    page.coverage.generated += 1;
                    page.coverage.ignored += 1;
                    continue;
                }
                if scope.assert_own_dir(&child).is_err() {
                    page.coverage.ignored += 1;
                    continue;
                }
                if plain && name.to_lowercase().contains(&needle) {
                    page.names.push(row(
                        text,
                        &name,
                        &File::from(rustix::io::dup(&child)?).metadata()?,
                    )?)
                }
                cursor.stack.push(new_frame(&child, &path)?);
            }
            DiskType::RegularFile => {
                let Ok(file) = file_at(&dir, &name) else {
                    page.coverage.unreadable += 1;
                    continue;
                };
                let m = file.metadata()?;
                if plain && name.to_lowercase().contains(&needle) {
                    page.names.push(row(text, &name, &m)?)
                }
                cursor.current = scan_candidate(&mut page, text, &m);
            }
            DiskType::Symlink => page.coverage.symbolic_link += 1,
            _ => page.coverage.non_regular += 1,
        }
    }
    cursor.incomplete |= page.coverage.unreadable + page.coverage.changed > 0;
    while cursor
        .stack
        .last()
        .is_some_and(|f| f.eof && f.batch.is_empty())
    {
        cursor.stack.pop();
    }
    let file_more = cursor.current.is_some() || !cursor.stack.is_empty();
    let mut chat_more = include_chats && !cursor.transcript.done;
    if !file_more && chat_more && page.files.len() + page.names.len() < options.max_matches {
        search_chats(&scope, &needle, options, &mut cursor.transcript, &mut page)?;
        chat_more = !cursor.transcript.done;
        cursor.incomplete |= page.coverage.unreadable + page.coverage.changed > 0;
    }
    let names_more = cursor.names.as_ref().is_some_and(|n| !n.stack.is_empty());
    let text_more = file_more || chat_more;
    let more = text_more || names_more;
    if !plain {
        page.names = independent;
    }
    page.coverage.text_complete = !text_more && !cursor.incomplete;
    if plain && more {
        page.coverage.stopped_by = Some(
            if page.names.len() + page.files.len() >= options.max_matches {
                "matches"
            } else if page.scanned_files >= options.max_scanned_files {
                "files"
            } else if page.coverage.scanned_bytes >= options.max_scanned_bytes {
                "bytes"
            } else {
                "entries"
            },
        );
    }
    page.truncated = more;
    if more {
        page.next_cursor = Some(search_cursor::encode(&cursor)?);
    }
    page.coverage.complete =
        page.coverage.text_complete && page.coverage.names.as_ref().is_none_or(|n| n.complete);
    Ok(page)
}
fn hex_digest(input: &[u8]) -> String {
    format!("{:x}", Sha256::digest(input))
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMatch {
    pub conversation_id: String,
    pub title: String,
    pub role: String,
    pub created_at: String,
    pub preview: String,
}
#[derive(Default, Serialize, Deserialize)]
struct ChatCursor {
    after: Option<String>,
    current: Option<ChatPosition>,
    done: bool,
}
#[derive(Serialize, Deserialize)]
struct ChatPosition {
    id: String,
    revision: String,
    offset: u64,
    record_start: u64,
    summary: Option<crate::chats::SummaryBuilder>,
    title: Option<String>,
}
fn next_chat(logs: &OwnedFd, after: Option<&str>) -> io::Result<Option<String>> {
    let mut next = None;
    for e in fs::Dir::read_from(logs)? {
        let e = e?;
        let Some(id) = e
            .file_name()
            .to_str()
            .ok()
            .and_then(|s| s.strip_suffix(".jsonl"))
            .filter(|id| crate::valid_chat_id(id))
        else {
            continue;
        };
        if after.is_none_or(|s| id > s) && next.as_deref().is_none_or(|s| id < s) {
            next = Some(id.to_owned())
        }
    }
    Ok(next)
}

fn match_preview(text: &str, at: usize, length: usize) -> String {
    let start = at.saturating_sub(80);
    let nearby = text
        .chars()
        .skip(start)
        .take(at - start + length + 80)
        .collect::<String>();
    let mut preview = if start == 0 {
        String::new()
    } else {
        String::from("…")
    };
    preview.push_str(nearby.trim());
    if let Some((end, _)) = preview.char_indices().nth(240) {
        preview.truncate(end);
        preview.push('…');
    }
    preview
}
fn search_chats(
    scope: &Scope,
    needle: &str,
    options: &SearchOptions,
    cursor: &mut ChatCursor,
    page: &mut SearchPage,
) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    let logs = optional(
        child_dir(&scope.root, ".amplefile").and_then(|meta| child_dir(&meta, "conversations")),
    )?;
    let Some(logs) = logs else {
        cursor.done = true;
        return Ok(());
    };
    let mut count = 0;
    while count < options.max_scanned_files
        && page.chats.len() + page.files.len() + page.names.len() < options.max_matches
        && page.coverage.scanned_bytes < options.max_scanned_bytes
    {
        count += 1;
        let next = match &cursor.current {
            Some(c) => Some(c.id.clone()),
            None => next_chat(&logs, cursor.after.as_deref())?,
        };
        let Some(id) = next else {
            cursor.done = true;
            break;
        };
        if !crate::valid_chat_id(&id) {
            return Err(invalid("Invalid Chat search cursor."));
        }
        let Ok(file) = file_at(&logs, &format!("{id}.jsonl")) else {
            cursor.after = Some(id);
            cursor.current = None;
            page.coverage.unreadable += 1;
            continue;
        };
        let info = file.metadata()?;
        let pos = cursor.current.get_or_insert_with(|| ChatPosition {
            id: id.clone(),
            revision: version(&info),
            offset: 0,
            record_start: 0,
            summary: Some(crate::chats::SummaryBuilder::new(&id)),
            title: None,
        });
        if pos.revision != version(&info)
            || pos.offset > info.len()
            || pos.record_start > pos.offset
        {
            cursor.after = Some(id);
            cursor.current = None;
            page.coverage.changed += 1;
            continue;
        }
        let initial_count = page.chats.len();
        let mut buf = [0u8; 64 * 1024];
        while pos.offset < info.len()
            && page.coverage.scanned_bytes < options.max_scanned_bytes
            && page.chats.len() + page.files.len() + page.names.len() < options.max_matches
        {
            let left = options.max_scanned_bytes - page.coverage.scanned_bytes;
            let n = file.read_at(&mut buf[..left.min(64 * 1024)], pos.offset)?;
            if n == 0 {
                page.coverage.changed += 1;
                break;
            }
            page.coverage.scanned_bytes += n;
            let base = pos.offset;
            for line in buf[..n].split_inclusive(|&b| b == b'\n') {
                pos.offset += line.len() as u64;
                if !line.ends_with(b"\n") && pos.offset < info.len() {
                    break;
                }
                let length = (pos.offset - pos.record_start) as usize;
                let msg = if length > 16 * 1024 * 1024 {
                    None
                } else if pos.record_start >= base {
                    crate::chats::parse_line(
                        &buf[(pos.record_start - base) as usize..(pos.offset - base) as usize],
                    )
                } else {
                    // The cursor carries only offsets. Materialize one bounded
                    // record once its boundary is known across scan pages.
                    let mut record = vec![0; length];
                    file.read_exact_at(&mut record, pos.record_start)?;
                    crate::chats::parse_line(&record)
                };
                pos.record_start = pos.offset;
                if let Some(msg) = msg {
                    if let Some(summary) = pos.summary.as_mut() {
                        summary.observe(msg);
                    } else if msg.kind.is_none() {
                        let text = msg.content.split_whitespace().collect::<Vec<_>>().join(" ");
                        let lower = text.to_lowercase();
                        if let Some(index) = lower.find(needle) {
                            let preview = match_preview(
                                &text,
                                lower[..index].chars().count(),
                                needle.chars().count(),
                            );
                            page.chats.push(ChatMatch {
                                conversation_id: id.clone(),
                                title: pos.title.clone().unwrap_or_else(|| "New Chat".into()),
                                role: msg.role,
                                created_at: msg.created_at,
                                preview,
                            });
                        }
                    }
                }
                if page.chats.len() + page.files.len() + page.names.len() >= options.max_matches {
                    break;
                }
            }
        }
        if version(&file.metadata()?) != pos.revision {
            page.chats.truncate(initial_count);
            page.coverage.changed += 1;
            cursor.current = None;
            cursor.after = Some(id);
            continue;
        }
        if pos.offset >= info.len() {
            if let Some(summary) = pos.summary.take().and_then(|s| s.finish()) {
                pos.title = Some(summary.title);
                pos.offset = 0;
                pos.record_start = 0;
            } else {
                cursor.after = Some(id);
                cursor.current = None;
            }
        }
    }
    Ok(())
}

pub(super) fn decode_text(bytes: &[u8]) -> Option<String> {
    let mut sample = Sample::default();
    sample.count(&bytes[..bytes.len().min(8192)]);
    let (text, _) = decode(bytes, sample.encoding()?, true)?;
    if text.contains('\0') {
        return None;
    }
    Some(text.trim_start_matches('\u{feff}').to_owned())
}
