use amplefile_core::{EntryKind, FileEntry};
use amplefile_platform::linux_file_manager::picker::Request;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) fn read(
    folder: &Path,
    request: &Request,
    filter: usize,
    hidden: bool,
) -> io::Result<Vec<FileEntry>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)?.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if matches!(name.as_str(), ".amplefile" | ".pi") || (!hidden && name.starts_with('.')) {
            continue;
        }
        let Ok(info) = fs::metadata(entry.path()) else {
            continue;
        };
        let kind = if info.is_dir() {
            EntryKind::Folder
        } else if info.is_file() && !request.directory && request.matches(&name, filter) {
            EntryKind::File
        } else {
            continue;
        };
        entries.push(FileEntry {
            name,
            path: entry.path(),
            kind,
            size_bytes: info.is_file().then_some(info.len()),
            modified: info.modified().ok(),
        });
    }
    Ok(entries)
}

pub(super) fn resolve(path: PathBuf, folders_only: bool) -> io::Result<(PathBuf, Option<String>)> {
    let path = if let Ok(relative) = path.strip_prefix("~") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("Home is unavailable."))?
            .join(relative)
    } else {
        path
    };
    if !path.is_absolute() {
        return Err(io::Error::other("Enter an absolute folder path."));
    }
    let path = path.canonicalize()?;
    if path.is_dir() {
        return Ok((path, None));
    }
    if !folders_only
        && path.is_file()
        && let (Some(parent), Some(name)) =
            (path.parent(), path.file_name().and_then(|n| n.to_str()))
    {
        return Ok((parent.to_owned(), Some(name.to_owned())));
    }
    Err(io::Error::other("Choose an existing folder."))
}

#[derive(Default)]
pub(super) struct Selection {
    pub names: BTreeSet<String>,
    pub cursor: Option<String>,
    anchor: Option<String>,
    prefix: Option<(String, Instant)>,
}

impl Selection {
    pub fn row_index(entries: &[FileEntry], path: &Path) -> Option<usize> {
        entries.iter().position(|entry| entry.path == path)
    }

    pub fn choose<'a>(
        &mut self,
        entries: &'a [FileEntry],
        index: usize,
        multiple: bool,
        extend: bool,
        toggle: bool,
    ) -> Option<&'a FileEntry> {
        let entry = entries.get(index)?;
        let name = &entry.name;
        self.cursor = Some(name.clone());
        if multiple && extend {
            let start = self
                .anchor
                .as_ref()
                .and_then(|name| entries.iter().position(|entry| &entry.name == name))
                .unwrap_or(index);
            self.names = entries[start.min(index)..=start.max(index)]
                .iter()
                .map(|entry| entry.name.clone())
                .collect();
        } else {
            self.anchor = Some(name.clone());
            if !multiple || !toggle {
                self.names.clear();
            }
            if !self.names.insert(name.clone()) {
                self.names.remove(name);
            }
        }
        Some(entry)
    }

    pub fn cursor_index(&self, entries: &[FileEntry]) -> Option<usize> {
        let name = self.cursor.as_ref()?;
        entries.iter().position(|entry| &entry.name == name)
    }

    pub fn match_prefix(
        &mut self,
        entries: &[FileEntry],
        character: &str,
        now: Instant,
    ) -> Option<usize> {
        let current = self.cursor_index(entries);
        let (prefix, last) = self.prefix.get_or_insert_with(|| (String::new(), now));
        if now.duration_since(*last) >= Duration::from_millis(700) {
            prefix.clear();
        }
        prefix.push_str(&character.to_lowercase());
        *last = now;
        let start = current.map_or(0, |i| i + usize::from(prefix.chars().count() == 1));
        (start..entries.len())
            .chain(0..start)
            .find(|&i| entries[i].name.to_lowercase().starts_with(prefix.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[&str]) -> Vec<FileEntry> {
        names
            .iter()
            .map(|&name| FileEntry {
                name: name.into(),
                path: PathBuf::from(name),
                kind: EntryKind::File,
                size_bytes: Some(1),
                modified: None,
            })
            .collect()
    }

    #[test]
    fn queued_row_selection_resolves_the_original_path_in_the_current_listing() {
        let original = files(&["notes.txt", "report.txt"]);
        let clicked = original[1].path.clone();
        let mut selected = Selection::default();
        let mut invoke = |entries: &[FileEntry]| {
            let i = Selection::row_index(entries, &clicked)?;
            selected.choose(entries, i, false, false, false)?;
            selected.cursor.clone()
        };

        assert_eq!(invoke(&[]), None);
        assert_eq!(invoke(&files(&["notes.txt", "different.txt"])), None);
        assert_eq!(
            invoke(&files(&["report.txt", "notes.txt"])).as_deref(),
            Some("report.txt"),
        );
    }

    #[test]
    fn extending_then_toggling_uses_the_original_range_anchor() {
        let files = files(&["a.txt", "b.txt", "c.txt", "d.txt"]);
        let mut selected = Selection::default();
        selected.choose(&files, 2, true, false, false);
        selected.choose(&files, 0, true, true, false);
        assert_eq!(
            selected.names,
            ["a.txt", "b.txt", "c.txt"].map(String::from).into()
        );
        selected.choose(&files, 3, true, true, false);
        assert_eq!(selected.names, ["c.txt", "d.txt"].map(String::from).into());
        selected.choose(&files, 2, true, false, true);
        assert_eq!(selected.names, ["d.txt"].map(String::from).into());
    }

    #[test]
    fn type_selection_wraps_and_restarts_after_the_keyboard_pause() {
        let files = files(&["Readme.md", "Report.pdf", "résumé.pdf", "summary.txt"]);
        let mut selected = Selection::default();
        let start = Instant::now();
        selected.choose(&files, 3, false, false, false);
        assert_eq!(selected.match_prefix(&files, "R", start), Some(0));
        selected.choose(&files, 0, false, false, false);
        assert_eq!(
            selected.match_prefix(&files, "e", start + Duration::from_millis(20)),
            Some(0)
        );
        assert_eq!(
            selected.match_prefix(&files, "p", start + Duration::from_millis(40)),
            Some(1)
        );
        assert_eq!(
            selected.match_prefix(&files, "s", start + Duration::from_millis(900)),
            Some(3)
        );
    }
}
