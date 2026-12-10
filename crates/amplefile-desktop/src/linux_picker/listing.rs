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

pub(super) fn read_recents(
    state: &Path,
    standard_roots: &[PathBuf],
    request: &Request,
    filter: usize,
    hidden: bool,
) -> io::Result<Vec<FileEntry>> {
    if request.directory {
        return Ok(Vec::new());
    }
    let entries = amplefile_core::list_recents(state, standard_roots)?;
    Ok(entries
        .into_iter()
        .filter(|entry| {
            entry.kind == EntryKind::File
                && (hidden || !entry.name.starts_with('.'))
                && request.matches(&entry.name, filter)
        })
        .collect())
}

pub(super) fn filter_entries(entries: &[FileEntry], query: &str) -> Vec<FileEntry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return entries.to_vec();
    }
    entries
        .iter()
        .filter(|entry| entry.name.to_lowercase().contains(&query))
        .cloned()
        .collect()
}

pub(super) fn create_folder(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let name = name.trim();
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\0']) {
        return Err(io::Error::other("Enter a folder name without a slash."));
    }
    let target = parent.join(name);
    fs::create_dir(&target)?;
    Ok(target)
}

pub(super) fn breadcrumbs(folder: &Path, home: Option<&Path>) -> Vec<(String, PathBuf)> {
    if let Some(home) = home
        && let Ok(relative) = folder.strip_prefix(home)
    {
        let mut trail = vec![("Home".to_owned(), home.to_path_buf())];
        let mut cursor = home.to_path_buf();
        for component in relative.components() {
            cursor.push(component);
            trail.push((
                component.as_os_str().to_string_lossy().into_owned(),
                cursor.clone(),
            ));
        }
        return trail;
    }
    let mut trail = Vec::new();
    let mut cursor = PathBuf::new();
    for component in folder.components() {
        cursor.push(component);
        let label = match component {
            std::path::Component::RootDir => "/".to_owned(),
            _ => component.as_os_str().to_string_lossy().into_owned(),
        };
        trail.push((label, cursor.clone()));
    }
    trail
}

pub(super) fn resolve(path: PathBuf, folders_only: bool) -> io::Result<(PathBuf, Option<PathBuf>)> {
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
        && let Some(parent) = path.parent()
    {
        return Ok((parent.to_owned(), Some(path)));
    }
    Err(io::Error::other("Choose an existing folder."))
}

#[derive(Default)]
pub(super) struct Selection {
    pub paths: BTreeSet<PathBuf>,
    pub cursor: Option<PathBuf>,
    anchor: Option<PathBuf>,
    prefix: Option<(String, Instant)>,
}

impl Selection {
    pub fn row_index(entries: &[FileEntry], path: &Path) -> Option<usize> {
        entries.iter().position(|entry| entry.path == path)
    }

    pub fn retain_visible(&mut self, entries: &[FileEntry]) {
        self.paths
            .retain(|path| entries.iter().any(|entry| &entry.path == path));
        if self
            .cursor
            .as_ref()
            .is_some_and(|cursor| !entries.iter().any(|entry| &entry.path == cursor))
        {
            self.cursor = self.paths.iter().next().cloned();
        }
        if self
            .anchor
            .as_ref()
            .is_some_and(|anchor| !entries.iter().any(|entry| &entry.path == anchor))
        {
            self.anchor = self.cursor.clone();
        }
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
        let path = &entry.path;
        self.cursor = Some(path.clone());
        if multiple && extend {
            let start = self
                .anchor
                .as_ref()
                .and_then(|anchor| entries.iter().position(|entry| &entry.path == anchor))
                .unwrap_or(index);
            self.paths = entries[start.min(index)..=start.max(index)]
                .iter()
                .map(|entry| entry.path.clone())
                .collect();
        } else {
            self.anchor = Some(path.clone());
            if !multiple || !toggle {
                self.paths.clear();
            }
            if !self.paths.insert(path.clone()) {
                self.paths.remove(path);
            }
        }
        Some(entry)
    }

    pub fn cursor_index(&self, entries: &[FileEntry]) -> Option<usize> {
        let path = self.cursor.as_ref()?;
        entries.iter().position(|entry| &entry.path == path)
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
                path: PathBuf::from(format!("/folder/{name}")),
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
            Some(Path::new("/folder/report.txt")),
        );
    }

    #[test]
    fn extending_then_toggling_uses_the_original_range_anchor() {
        let files = files(&["a.txt", "b.txt", "c.txt", "d.txt"]);
        let mut selected = Selection::default();
        selected.choose(&files, 2, true, false, false);
        selected.choose(&files, 0, true, true, false);
        assert_eq!(
            selected.paths,
            ["/folder/a.txt", "/folder/b.txt", "/folder/c.txt"]
                .map(PathBuf::from)
                .into()
        );
        selected.choose(&files, 3, true, true, false);
        assert_eq!(
            selected.paths,
            ["/folder/c.txt", "/folder/d.txt"].map(PathBuf::from).into()
        );
        selected.choose(&files, 2, true, false, true);
        assert_eq!(selected.paths, [PathBuf::from("/folder/d.txt")].into());
    }

    #[test]
    fn type_selection_wraps_and_restarts_after_the_keyboard_pause() {
        let files = files(&["Readme.md", "Report.pdf", "résumé.pdf", "summary.txt"]);
        let mut selected = Selection::default();
        let start = Instant::now();
        selected.choose(&files, 3, false, false, false);
        assert_eq!(selected.match_prefix(&files, "R", start), Some(0));
        assert_eq!(
            selected.match_prefix(&files, "e", start + Duration::from_millis(100)),
            Some(0)
        );
        assert_eq!(
            selected.match_prefix(&files, "p", start + Duration::from_millis(200)),
            Some(1)
        );
        assert_eq!(
            selected.match_prefix(&files, "s", start + Duration::from_millis(1000)),
            Some(3)
        );
    }

    #[test]
    fn filter_breadcrumbs_and_new_folder_validate_cleanly() -> io::Result<()> {
        let items = files(&["Report.pdf", "notes.md", "Wallpaper.png"]);
        let matched = filter_entries(&items, "rep");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].name, "Report.pdf");

        let home = Path::new("/home/mat");
        assert_eq!(
            breadcrumbs(Path::new("/home/mat/Documents/Work"), Some(home)),
            vec![
                ("Home".into(), PathBuf::from("/home/mat")),
                ("Documents".into(), PathBuf::from("/home/mat/Documents")),
                ("Work".into(), PathBuf::from("/home/mat/Documents/Work")),
            ]
        );
        assert_eq!(
            breadcrumbs(Path::new("/mnt/usb"), Some(home)),
            vec![
                ("/".into(), PathBuf::from("/")),
                ("mnt".into(), PathBuf::from("/mnt")),
                ("usb".into(), PathBuf::from("/mnt/usb")),
            ]
        );

        let dir = tempfile::tempdir()?;
        assert!(create_folder(dir.path(), "").is_err());
        assert!(create_folder(dir.path(), "a/b").is_err());
        assert!(create_folder(dir.path(), "..").is_err());
        let created = create_folder(dir.path(), "Exports")?;
        assert!(created.is_dir());
        assert!(create_folder(dir.path(), "Exports").is_err());
        Ok(())
    }
}
