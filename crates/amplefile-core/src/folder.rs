use icu_normalizer::DecomposingNormalizer;
use icu_properties::{CodePointSetData, props::DefaultIgnorableCodePoint};
use std::{
    cmp::Ordering,
    env, fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryKind {
    File,
    Folder,
    Symlink,
    Other,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    /// The original filesystem path, including non-UTF-8 bytes.
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size_bytes: Option<u64>,
    pub modified: Option<SystemTime>,
}

pub(crate) fn folded(name: &str) -> String {
    let nfkd = DecomposingNormalizer::new_nfkd();
    let ignored = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    let stripped: String = nfkd
        .normalize(name)
        .chars()
        .filter(|c| !ignored.contains(*c))
        .collect();
    nfkd.normalize(&stripped.to_lowercase().to_uppercase().to_lowercase())
        .into_owned()
}

fn reserved(name: &str) -> bool {
    fn matches(name: &str) -> bool {
        [".amplefile", ".pi", ".work-fold"]
            .iter()
            .any(|item| name.eq_ignore_ascii_case(item))
    }
    if name.is_ascii() {
        matches(name)
    } else {
        matches(&folded(name))
    }
}

pub(crate) fn always_hidden(name: &str) -> bool {
    reserved(name)
        || name
            .strip_prefix(".amplefile-copy-")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
        || matches!(name, ".DS_Store" | "Thumbs.db")
        || name.starts_with("~$")
        || (name.starts_with(".~lock.") && name.ends_with('#'))
}

fn hidden(name: &str, at_home: bool, at_root: bool) -> bool {
    name.starts_with('.')
        || name == "Icon\r"
        || (cfg!(target_os = "macos")
            && ((at_home && name == "Library")
                || (at_root
                    && matches!(
                        name,
                        "Volumes"
                            | "bin"
                            | "cores"
                            | "dev"
                            | "etc"
                            | "home"
                            | "opt"
                            | "private"
                            | "sbin"
                            | "tmp"
                            | "usr"
                            | "var"
                    ))))
}

pub fn path_reserved(path: &Path) -> bool {
    path.components()
        .filter_map(|c| c.as_os_str().to_str())
        .any(reserved)
}

/// APFS also exposes a Mac's writable folders under its Data mount. This
/// second route is a real directory tree, so canonicalize alone leaves it in
/// place. Compare components to keep "Data Archive" and the like distinct.
pub(crate) fn data_volume_relative(path: &Path) -> Option<&Path> {
    if !cfg!(target_os = "macos") || !path.is_absolute() {
        return None;
    }
    let mut parts = path.components();
    parts.next()?;
    for name in ["System", "Volumes", "Data"] {
        if !parts.next()?.as_os_str().eq_ignore_ascii_case(name) {
            return None;
        }
    }
    Some(parts.as_path())
}

/// Never guess the normal spelling of an item or follow a replacement link.
/// Only an existing name for the very same object can stand in for it.
pub(crate) fn usual_path(path: PathBuf) -> io::Result<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let Some(relative) = data_volume_relative(&path) else {
        return Ok(path);
    };
    let usual = Path::new("/").join(relative);
    if !relative.as_os_str().is_empty()
        && data_volume_relative(&usual).is_none()
        && let (Ok(a), Ok(b)) = (fs::symlink_metadata(&path), fs::symlink_metadata(&usual))
        && (a.dev(), a.ino()) == (b.dev(), b.ino())
    {
        return Ok(usual);
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "Open this Mac’s folders at their usual paths, such as /Users.",
    ))
}

pub fn validate_picture_git_path(path: &Path) -> crate::CoreResult<()> {
    if path
        .components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case(".git"))
    {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::InvalidInput,
            "Choose an image path outside hidden Git folders.",
        ));
    }
    Ok(())
}

fn natural(mut left: &[u8], mut right: &[u8]) -> Ordering {
    while let (Some(&a), Some(&b)) = (left.first(), right.first()) {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let la = left.iter().take_while(|v| v.is_ascii_digit()).count();
            let lb = right.iter().take_while(|v| v.is_ascii_digit()).count();
            let na = &left[..la];
            let nb = &right[..lb];
            let na = &na[na.iter().take_while(|v| **v == b'0').count()..];
            let nb = &nb[nb.iter().take_while(|v| **v == b'0').count()..];
            let ord = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
            if ord != Ordering::Equal {
                return ord;
            }
            left = &left[la..];
            right = &right[lb..];
        } else {
            let ord = a.cmp(&b);
            if ord != Ordering::Equal {
                return ord;
            }
            left = &left[1..];
            right = &right[1..];
        }
    }
    left.len().cmp(&right.len())
}

/// Resolve an existing file or folder for navigation. Operations on a link
/// itself must keep using the original leaf and resolve only its parent.
pub fn resolve_content_path(path: &Path) -> crate::CoreResult<PathBuf> {
    let root = usual_path(fs::canonicalize(path)?)?;
    if path_reserved(path) || path_reserved(&root) {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::PermissionDenied,
            "This folder holds AmpleFile metadata.",
        ));
    }
    Ok(root)
}
#[derive(Clone, Copy)]
struct Visibility {
    at_home: bool,
    at_root: bool,
    at_volumes: bool,
    show_hidden: bool,
}
impl Visibility {
    fn new(parent: &Path, show_hidden: bool) -> Self {
        Self {
            at_home: env::var_os("HOME").is_some_and(|h| Path::new(&h) == parent),
            at_root: parent.parent().is_none(),
            at_volumes: cfg!(target_os = "macos")
                && parent.as_os_str().eq_ignore_ascii_case("/System/Volumes"),
            show_hidden,
        }
    }
    fn includes(self, name: &str) -> bool {
        !(self.at_volumes && name.eq_ignore_ascii_case("Data"))
            && !always_hidden(name)
            && (self.show_hidden || !hidden(name, self.at_home, self.at_root))
    }
}
/// Cheap name-only screening for notifications under the open folder.
pub fn entry_visible(parent: &Path, name: &std::ffi::OsStr, show_hidden: bool) -> bool {
    !path_reserved(parent) && Visibility::new(parent, show_hidden).includes(&name.to_string_lossy())
}
fn file_entry(
    path: PathBuf,
    name: String,
    metadata: io::Result<fs::Metadata>,
) -> crate::CoreResult<Option<FileEntry>> {
    let data = match metadata {
        Ok(v) => v,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let kind = if data.is_file() {
        EntryKind::File
    } else if data.is_dir() {
        EntryKind::Folder
    } else if data.is_symlink() {
        EntryKind::Symlink
    } else {
        EntryKind::Other
    };
    Ok(Some(FileEntry {
        path,
        name,
        kind,
        size_bytes: data.is_file().then_some(data.len()),
        modified: data.modified().ok(),
    }))
}
/// Reads one immediate child with the same visibility and lstat semantics as a listing.
pub fn read_folder_entry(path: &Path, show_hidden: bool) -> crate::CoreResult<Option<FileEntry>> {
    let Some(leaf) = path.file_name() else {
        return Ok(None);
    };
    let parent = path.parent().unwrap_or(Path::new("."));
    let root = match resolve_content_path(if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    }) {
        Ok(v) => v,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let name = leaf.to_string_lossy();
    if !Visibility::new(&root, show_hidden).includes(&name) {
        return Ok(None);
    }
    let actual = root.join(leaf);
    let info = fs::symlink_metadata(&actual);
    file_entry(actual, name.into_owned(), info)
}
pub fn list_folder(path: &Path, show_hidden: bool) -> crate::CoreResult<Vec<FileEntry>> {
    let root = resolve_content_path(path)?;
    let visibility = Visibility::new(&root, show_hidden);
    let mut entries = Vec::new();
    for child in fs::read_dir(&root)? {
        let child = child?;
        let leaf = child.file_name();
        let name = leaf.to_string_lossy();
        if !visibility.includes(&name) {
            continue;
        }
        let key = if name.is_ascii() {
            name.to_ascii_lowercase()
        } else {
            folded(&name)
        };
        if let Some(entry) = file_entry(child.path(), name.into_owned(), child.metadata())? {
            entries.push((key, entry));
        }
    }
    entries.sort_unstable_by(|(ak, a), (bk, b)| {
        (b.kind == EntryKind::Folder)
            .cmp(&(a.kind == EntryKind::Folder))
            .then_with(|| natural(ak.as_bytes(), bk.as_bytes()))
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(entries.into_iter().map(|(_, entry)| entry).collect())
}
