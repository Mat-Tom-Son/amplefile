use super::*;

mod file_text;
mod transcripts;
pub(super) use file_text::decode_text;
use file_text::{Position, scan, scan_candidate};
use std::{
    collections::{BinaryHeap, HashMap, VecDeque},
    time::{Duration, Instant},
};
pub use transcripts::ChatMatch;
use transcripts::{ChatCursor, search_chats};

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

impl SearchOptions {
    /// Live Standard Folder pages have their own budgets.
    pub fn standard() -> Self {
        Self {
            max_scanned_files: 20_000,
            max_scanned_bytes: 128 * 1024 * 1024,
            ..Self::default()
        }
    }
}

const NAME_PAGE_ENTRIES: usize = 20_000;
const STANDARD_ENTRIES: usize = 200_000;
const STANDARD_TIME: Duration = Duration::from_secs(5);
const STANDARD_RESULT_BYTES: usize = 512 * 1024;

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
) -> crate::CoreResult<Option<NameMatch>> {
    let mut hit = row(path_text(p)?, n, metadata)?;
    if metadata.is_symlink() {
        let actual = scope.path.join(p);
        let target = std::fs::metadata(&actual).ok();
        if target.as_ref().is_some_and(|m| !m.is_dir() && !m.is_file()) {
            return Ok(None);
        }
        let location = actual.canonicalize().or_else(|_| {
            let parent = actual
                .parent()
                .ok_or_else(|| invalid("Invalid symbolic link parent."))?;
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
    rules: &IgnoreRules,
    results: &mut Vec<NameMatch>,
    mut visited: usize,
) -> crate::CoreResult<NameCoverage> {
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
            match next_batch(&dir, frame, false) {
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
        if visited >= NAME_PAGE_ENTRIES || results.len() >= 500 {
            break;
        }
        visited += 1;
        frame.after = Some(name.clone());
        if canonical(&name).to_lowercase().contains(needle) {
            let matched = std::fs::symlink_metadata(scope.path.join(&path)).and_then(|m| {
                if m.ino() != info.st_ino || m.dev() != crate::portable::device(&info) {
                    return Ok(None);
                }
                name_row(scope, &path, &name, &m).map_err(Into::into)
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
fn new_frame(dir: &OwnedFd, path: &Path) -> crate::CoreResult<Frame> {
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
fn dir_at(scope: &Scope, path: &Path) -> crate::CoreResult<OwnedFd> {
    if path.as_os_str().is_empty() {
        return Ok(rustix::io::dup(&scope.root)?);
    }
    let (dir, name) = scope.parent(path)?;
    let fd = child_dir(&dir, &name)?;
    scope.assert_own_dir(&fd)?;
    Ok(fd)
}
fn next_batch(dir: &OwnedFd, frame: &mut Frame, standard: bool) -> crate::CoreResult<u64> {
    // Each refill scans the entire directory. Hold a page and one lookahead
    // at the root so a wide folder needs one pass per page. A depth-first
    // walk retains unopened siblings in every ancestor, so taper batches
    // with depth, keeping the former 128-entry working set deep in the tree.
    let batch_size = if standard {
        20_000
    } else {
        let depth = Path::new(&frame.path).components().count();
        ((NAME_PAGE_ENTRIES + 1) >> depth.min(8)).max(128)
    };
    let mut heap = BinaryHeap::<String>::new();
    let mut candidates = 0;
    let mut unreadable = 0;
    for entry in fs::Dir::read_from(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            unreadable += u64::from(frame.after.is_none());
            continue;
        };
        if matches!(name, "." | "..") {
            continue;
        }
        let key = if standard {
            let folder = entry.file_type() == DiskType::Directory
                || entry.file_type() == DiskType::Unknown
                    && fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|stat| {
                        DiskType::from_raw_mode(stat.st_mode) == DiskType::Directory
                    });
            std::borrow::Cow::Owned(format!("{}{name}", u8::from(folder)))
        } else {
            std::borrow::Cow::Borrowed(name)
        };
        if frame
            .after
            .as_deref()
            .is_some_and(|after| key.as_ref() <= after)
        {
            continue;
        }
        candidates += 1;
        if heap.len() < batch_size {
            heap.push(key.into_owned())
        } else if heap.peek().is_some_and(|last| key.as_ref() < last.as_str()) {
            *heap.peek_mut().expect("full batch") = key.into_owned();
        }
    }
    frame.eof = candidates <= batch_size;
    frame.batch = heap.into_sorted_vec().into();
    Ok(unreadable)
}
fn ignored(scope: &Scope, path: &Path, rules: &IgnoreRules) -> bool {
    scope.contains(path).is_err()
        || path
            .components()
            .any(|c| c.as_os_str().to_str().is_some_and(always_hidden))
        || rules.ignores(path)
}
fn row(path: &str, name: &str, meta: &Metadata) -> crate::CoreResult<NameMatch> {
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

pub fn search_files(
    state: &Path,
    folder: &ConnectedFolder,
    query: &str,
    options: &SearchOptions,
) -> crate::CoreResult<SearchPage> {
    search_connected_folder(state, folder, query, options, true, false)
        .map_err(crate::CoreError::from)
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
    .map_err(std::io::Error::from)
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
    let root = crate::resolve_content_path(root)?;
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
    let mut nested_ids = Vec::new();
    for p in protected {
        if let Ok(sub) = p.strip_prefix(&root) {
            nested.push(sub.to_path_buf())
        }
        if let Some(pin) = crate::registry::DirectoryPin::from_path(&p) {
            nested_ids.push(pin);
        }
    }
    let scope = Scope {
        _state_lease: lease,
        root: crate::portable::root_dir_no_link(&root)?,
        path: root,
        nested,
        nested_ids,
        folder_state: None,
        agent_chats: false,
        id: "standard-folder".into(),
    };
    run_search(scope, query, options, Some(&owners), true, false).map_err(std::io::Error::from)
}
fn validate_query<'a>(
    query: &'a str,
    options: &SearchOptions,
    plain: bool,
) -> Result<&'a str, crate::error::SearchQueryError> {
    use crate::error::SearchQueryError;
    let query = query.trim();
    if query.is_empty() {
        return Err(SearchQueryError::Empty);
    }
    if query.encode_utf16().count() > if plain { 1024 } else { 64 * 1024 } {
        return Err(SearchQueryError::TooLong);
    }
    for (value, maximum) in [
        (options.max_matches, 1_000),
        (
            options.max_scanned_files,
            if plain { 100_000 } else { 50_000 },
        ),
        (
            options.max_scanned_bytes,
            if plain {
                1024 * 1024 * 1024
            } else {
                64 * 1024 * 1024
            },
        ),
    ] {
        if !(1..=maximum).contains(&value) {
            return Err(SearchQueryError::Budget { maximum });
        }
    }
    Ok(query)
}

fn skip_standard_hidden(plain: bool, options: &SearchOptions, path: &Path) -> bool {
    plain
        && path.components().any(|c| {
            let part = c.as_os_str().to_str().unwrap_or("");
            !options.show_hidden && part.starts_with('.')
        })
}

fn run_search(
    scope: Scope,
    query: &str,
    options: &SearchOptions,
    standard_owners: Option<&HashMap<(u64, u64), String>>,
    include_files: bool,
    include_chats: bool,
) -> crate::CoreResult<SearchPage> {
    let plain = standard_owners.is_some();
    let deadline = Instant::now() + STANDARD_TIME;
    let volume = crate::portable::device(&fs::fstat(&scope.root)?);
    let query = validate_query(query, options, plain)?;
    let needle = canonical(query).to_lowercase();
    let selected = options
        .path
        .as_deref()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new(""));
    let patterns = scope
        .folder_state
        .as_ref()
        .map(|dir| read_patterns(dir, false))
        .transpose()?
        .unwrap_or_default();
    let rules = if plain {
        IgnoreRules::default()
    } else {
        IgnoreRules::new(&patterns)?
    };
    if !selected.as_os_str().is_empty() {
        relative(selected)?;
        if crate::folder::data_volume_relative(&scope.path.join(selected)).is_some() {
            return Err(invalid("The selected path is outside the search.").into());
        }
        scope.check_read_path(selected)?;
        if skip_standard_hidden(plain, options, selected) || ignored(&scope, selected, &rules) {
            return Err(invalid("The selected path is outside the search.").into());
        }
    }
    let signature = hex_digest(&serde_json::to_vec(&(
        &scope.id,
        options.show_hidden,
        include_files,
        include_chats,
        plain,
        plain.then_some("files-first"),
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
    let walk = SearchWalk {
        scope: &scope,
        options,
        standard_owners,
        needle: &needle,
        rules: &rules,
        deadline,
        volume,
    };
    let (mut cursor, first_visited) = walk.cursor(selected, include_files, signature, &mut page)?;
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
    walk.scan_files(&mut cursor, &mut page)?;
    walk.finish_page(cursor, page, independent, include_chats)
}

struct SearchWalk<'a> {
    scope: &'a Scope,
    options: &'a SearchOptions,
    standard_owners: Option<&'a HashMap<(u64, u64), String>>,
    needle: &'a str,
    rules: &'a IgnoreRules,
    deadline: Instant,
    volume: u64,
}

impl SearchWalk<'_> {
    fn cursor(
        &self,
        selected: &Path,
        include_files: bool,
        signature: String,
        page: &mut SearchPage,
    ) -> crate::CoreResult<(Cursor, usize)> {
        let Self {
            scope,
            options,
            standard_owners,
            needle,
            rules,
            ..
        } = *self;
        let plain = standard_owners.is_some();
        let mut first_visited = 0;
        let cursor = if let Some(encoded) = options.cursor.as_deref() {
            let cursor = search_cursor::decode(encoded)?;
            let permitted = |path: &str| {
                let path = Path::new(path);
                (path.as_os_str().is_empty() || relative(path).is_ok())
                    && path.starts_with(selected)
                    && !skip_standard_hidden(plain, options, path)
                    && !ignored(scope, path, rules)
            };
            if signature != cursor.scope
                || cursor.names.as_ref().is_some_and(|n| {
                    n.stack.len() > 1024 || n.stack.iter().any(|f| !permitted(&f.path))
                })
                || cursor.stack.len() > 1024
                || cursor.stack.iter().any(|f| !permitted(&f.path))
                || cursor.current.as_ref().is_some_and(|p| {
                    p.path.is_empty() || !permitted(&p.path) || p.undecoded.len() > 3
                })
            {
                return Err(crate::CoreError::with_kind(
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
                    return Err(invalid("A file selection requires file search.").into());
                }
            } else if selected.as_os_str().is_empty() {
                cursor.stack.push(new_frame(&scope.root, selected)?);
            } else {
                let (parent, name) = scope.parent(selected)?;
                let info = fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW)?;
                match DiskType::from_raw_mode(info.st_mode) {
                    DiskType::Directory => cursor
                        .stack
                        .push(new_frame(&dir_at(scope, selected)?, selected)?),
                    DiskType::RegularFile => {
                        first_visited = 1;
                        let m = file_at(&parent, &name)?.metadata()?;
                        if canonical(&name).to_lowercase().contains(needle) {
                            page.names.push(row(path_text(selected)?, &name, &m)?);
                        }
                        cursor.current = scan_candidate(page, path_text(selected)?, &m);
                    }
                    DiskType::Symlink if !plain => {
                        first_visited = 1;
                        page.coverage.symbolic_link += 1;
                        if canonical(&name).to_lowercase().contains(needle)
                            && let Some(r) = name_row(
                                scope,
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
        Ok((cursor, first_visited))
    }

    fn scan_files(&self, cursor: &mut Cursor, page: &mut SearchPage) -> crate::CoreResult<()> {
        let Self {
            scope,
            options,
            standard_owners,
            needle,
            rules,
            volume,
            deadline,
        } = *self;
        let plain = standard_owners.is_some();
        let mut result_bytes = 0;
        while page.files.len() + page.names.len() < options.max_matches
            && page.scanned_files < options.max_scanned_files
            && page.coverage.scanned_bytes < options.max_scanned_bytes
            && page.coverage.visited_entries
                < if plain {
                    STANDARD_ENTRIES
                } else {
                    options.max_scanned_files
                }
        {
            if plain && page.coverage.visited_entries > 0 && Instant::now() >= deadline {
                page.coverage.stopped_by = Some("time");
                break;
            }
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
                            needle,
                            options.max_scanned_bytes,
                            options.max_matches,
                            page,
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
            let opened = dir_at(scope, Path::new(&frame.path));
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
                page.coverage.unreadable += next_batch(&dir, frame, plain)?;
            }
            let Some(key) = frame.batch.pop_front() else {
                cursor.stack.pop();
                continue;
            };
            let name = if plain { &key[1..] } else { key.as_str() };
            let previous = frame.after.replace(key.clone());
            page.coverage.visited_entries += 1;
            let path = Path::new(&frame.path).join(name);
            if always_hidden(name)
                || (name.eq_ignore_ascii_case("Data")
                    && crate::folder::data_volume_relative(&scope.path.join(&path)).is_some())
            {
                page.coverage.internal += 1;
                continue;
            }
            if !plain && scope.contains(&path).is_err() {
                page.coverage.internal += 1;
                continue;
            }
            if skip_standard_hidden(plain, options, &path) || !plain && ignored(scope, &path, rules)
            {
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
            let Ok(info) = fs::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) else {
                page.coverage.unreadable += 1;
                continue;
            };
            #[cfg(target_os = "macos")]
            if info.st_flags & 0x40000000 != 0 {
                page.coverage.ignored += 1;
                continue;
            }
            if plain && crate::portable::device(&info) != volume {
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
                    if let Some(id) = standard_owners.and_then(|owners| {
                        owners.get(&(crate::portable::device(&info), info.st_ino))
                    }) {
                        if canonical(name).to_lowercase().contains(needle) {
                            let child = child_dir(&dir, name)?;
                            let row = row(text, name, &File::from(child).metadata()?)?;
                            if !admit_standard_matches(
                                page,
                                frame,
                                previous,
                                &mut result_bytes,
                                options.max_matches,
                                Some(row),
                                None,
                            )? {
                                break;
                            }
                        }
                        if let Some(seen) = page.connected_folders.as_mut() {
                            seen.push(EncounteredFolder {
                                connected_folder_id: id.clone(),
                                path: text.into(),
                            });
                        }
                        continue;
                    }
                    if scope.contains(&path).is_err() {
                        page.coverage.internal += 1;
                        continue;
                    }
                    let Ok(child) = child_dir(&dir, name) else {
                        page.coverage.unreadable += 1;
                        continue;
                    };
                    if plain && canonical(name).to_lowercase().contains(needle) {
                        let row = row(
                            text,
                            name,
                            &File::from(rustix::io::dup(&child)?).metadata()?,
                        )?;
                        if !admit_standard_matches(
                            page,
                            frame,
                            previous,
                            &mut result_bytes,
                            options.max_matches,
                            Some(row),
                            None,
                        )? {
                            break;
                        }
                    }
                    if plain
                        && (excluded(name)
                            || ["CACHEDIR.TAG", "pyvenv.cfg"]
                                .iter()
                                .any(|n| fs::statat(&child, *n, AtFlags::SYMLINK_NOFOLLOW).is_ok()))
                    {
                        page.coverage.generated += 1;
                        page.coverage.ignored += 1;
                        continue;
                    }
                    if scope.assert_own_dir(&child).is_err() {
                        page.coverage.ignored += 1;
                        continue;
                    }
                    cursor.stack.push(new_frame(&child, &path)?);
                }
                DiskType::RegularFile => {
                    let Ok(file) = file_at(&dir, name) else {
                        page.coverage.unreadable += 1;
                        continue;
                    };
                    let m = file.metadata()?;
                    if plain {
                        let named = canonical(name)
                            .to_lowercase()
                            .contains(needle)
                            .then(|| row(text, name, &m))
                            .transpose()?;
                        let mut measured = SearchPage::default();
                        measured.coverage.standard = true;
                        let matched = if scan_candidate(&mut measured, text, &m).is_some() {
                            read_standard_text(file, &m, text, needle, &mut measured)?
                        } else {
                            None
                        };
                        if !admit_standard_matches(
                            page,
                            frame,
                            previous,
                            &mut result_bytes,
                            options.max_matches,
                            named,
                            matched,
                        )? {
                            break;
                        }
                        page.scanned_files += measured.scanned_files;
                        page.coverage.scanned_bytes += measured.coverage.scanned_bytes;
                        page.coverage.binary += measured.coverage.binary;
                        page.coverage.oversized += measured.coverage.oversized;
                        page.coverage.changed += measured.coverage.changed;
                        page.coverage.unreadable += measured.coverage.unreadable;
                    } else {
                        cursor.current = scan_candidate(page, text, &m);
                    }
                }
                DiskType::Symlink => page.coverage.symbolic_link += 1,
                _ => page.coverage.non_regular += 1,
            }
        }
        Ok(())
    }

    fn finish_page(
        &self,
        mut cursor: Cursor,
        mut page: SearchPage,
        independent: Vec<NameMatch>,
        include_chats: bool,
    ) -> crate::CoreResult<SearchPage> {
        let Self {
            scope,
            options,
            standard_owners,
            needle,
            ..
        } = *self;
        let plain = standard_owners.is_some();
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
            search_chats(scope, needle, options, &mut cursor.transcript, &mut page)?;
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
        if plain && more && page.coverage.stopped_by.is_none() {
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
        page.truncated = more || plain && cursor.incomplete;
        if more {
            page.next_cursor = Some(search_cursor::encode(&cursor)?);
        }
        page.coverage.complete =
            page.coverage.text_complete && page.coverage.names.as_ref().is_none_or(|n| n.complete);
        Ok(page)
    }
}
fn admit_standard_matches(
    page: &mut SearchPage,
    frame: &mut Frame,
    previous: Option<String>,
    result_bytes: &mut usize,
    match_limit: usize,
    named: Option<NameMatch>,
    matched: Option<TextMatch>,
) -> crate::CoreResult<bool> {
    let count = page.names.len() + page.files.len();
    let adding = usize::from(named.is_some()) + usize::from(matched.is_some());
    let bytes = named
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()?
        .map_or(0, |row| row.len())
        + matched
            .as_ref()
            .map(serde_json::to_vec)
            .transpose()?
            .map_or(0, |row| row.len());
    let reason = if count > 0 && count + adding > match_limit {
        Some("matches")
    } else if count > 0 && *result_bytes + bytes > STANDARD_RESULT_BYTES {
        Some("results")
    } else {
        None
    };
    if let Some(reason) = reason {
        frame.after = previous;
        frame.batch.clear();
        frame.eof = false;
        page.coverage.visited_entries -= 1;
        page.coverage.stopped_by = Some(reason);
        return Ok(false);
    }
    *result_bytes += bytes;
    page.names.extend(named);
    page.files.extend(matched);
    Ok(true)
}

fn read_standard_text(
    file: File,
    metadata: &Metadata,
    path: &str,
    needle: &str,
    measured: &mut SearchPage,
) -> crate::CoreResult<Option<TextMatch>> {
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    if (&file)
        .take(metadata.len() + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        measured.coverage.unreadable += 1;
        return Ok(None);
    }
    if bytes.len() as u64 != metadata.len() || !same(metadata, &file.metadata()?) {
        measured.coverage.changed += 1;
        return Ok(None);
    }
    measured.scanned_files = 1;
    measured.coverage.scanned_bytes = bytes.len();
    let Some(text) = decode_text(&bytes, Path::new(path)) else {
        measured.coverage.binary += 1;
        return Ok(None);
    };
    for (line, body) in text.lines().enumerate() {
        if let Some(preview) = matching_preview(body, needle) {
            return Ok(Some(TextMatch {
                path: path.into(),
                line: line as u64 + 1,
                preview,
                size_bytes: Some(metadata.len()),
                updated_at: Some(date(metadata.modified()?)),
            }));
        }
    }
    Ok(None)
}

// Paths, byte offsets, and cursors always retain the spelling on disk.
// The text used for comparison and display may come from a different
// keyboard or filesystem than the query.
fn canonical(text: &str) -> std::borrow::Cow<'_, str> {
    if text.is_ascii() {
        return std::borrow::Cow::Borrowed(text);
    }
    icu_normalizer::ComposingNormalizer::new_nfc().normalize(text)
}

fn matching_preview(text: &str, needle: &str) -> Option<String> {
    let text = canonical(text);
    let lower = text.to_lowercase();
    let index = lower.find(needle)?;
    // Map the start of the match back to the displayed text. One
    // uppercase letter can produce two lowercase characters.
    let at = if text.is_ascii() {
        index
    } else {
        let mut bytes = 0;
        text.chars()
            .take_while(|ch| {
                bytes += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
                bytes <= index
            })
            .count()
    };
    let length = needle.chars().count();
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
    Some(preview)
}
fn hex_digest(input: &[u8]) -> String {
    format!("{:x}", Sha256::digest(input))
}
