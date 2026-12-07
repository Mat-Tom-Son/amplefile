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

pub fn list_folder(path: &Path, show_hidden: bool) -> io::Result<Vec<FileEntry>> {
    let root = fs::canonicalize(path)?;
    if path_reserved(path) || path_reserved(&root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "This folder holds AmpleFile metadata.",
        ));
    }
    let at_home = env::var_os("HOME").is_some_and(|home| Path::new(&home) == root);
    let at_root = root.parent().is_none();
    let mut entries = Vec::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if always_hidden(&name) || (!show_hidden && hidden(&name, at_home, at_root)) {
            continue;
        }
        // DirEntry::metadata uses lstat on Unix; a broken link stays visible.
        let metadata = match entry.metadata() {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        let kind = if metadata.is_file() {
            EntryKind::File
        } else if metadata.is_dir() {
            EntryKind::Folder
        } else if metadata.is_symlink() {
            EntryKind::Symlink
        } else {
            EntryKind::Other
        };
        let key = if name.is_ascii() {
            name.to_ascii_lowercase()
        } else {
            folded(&name)
        };
        entries.push((
            key,
            FileEntry {
                name,
                path: entry.path(),
                kind,
                size_bytes: metadata.is_file().then_some(metadata.len()),
                modified: metadata.modified().ok(),
            },
        ));
    }
    entries.sort_unstable_by(|(ak, a), (bk, b)| {
        (b.kind == EntryKind::Folder)
            .cmp(&(a.kind == EntryKind::Folder))
            .then_with(|| natural(ak.as_bytes(), bk.as_bytes()))
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(entries.into_iter().map(|(_, entry)| entry).collect())
}
