use amplefile_core::{
    ChatSummary, ConnectedFolder, EntryKind, FileEntry, Registry, list_chats, list_folder,
};
use chrono::{DateTime, Local};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub struct FolderSnapshot {
    pub setup_offer: bool,
    pub view: crate::preferences::FolderView,
    pub entries: Vec<FileEntry>,
    pub folders: Vec<ConnectedFolder>,
    pub folder: Option<ConnectedFolder>,
    pub chats: Vec<ChatSummary>,
    pub warning: Option<String>,
}

impl FolderSnapshot {
    pub fn read(path: &Path, state: &Path, hidden: bool) -> io::Result<Self> {
        let entries = list_folder(path, hidden)?;
        let mut snapshot = Self {
            setup_offer: false,
            view: Default::default(),
            entries,
            folders: vec![],
            folder: None,
            chats: vec![],
            warning: None,
        };
        match Registry::load(state) {
            Ok(registry) => {
                snapshot.folder = registry.context(path).cloned();
                snapshot.folders = registry.folders().to_vec();
                if let Some(folder) = &snapshot.folder {
                    let _ = Registry::repair_identity(state, folder);
                    snapshot.setup_offer =
                        amplefile_host::folder_setup::offered(state, &folder.id)?;
                    match list_chats(&folder.root) {
                        Ok(chats) => snapshot.chats = chats,
                        Err(e) => snapshot.warning = Some(format!("Could not read Chats: {e}")),
                    }
                }
            }
            Err(e) => snapshot.warning = Some(format!("Could not read Connected Folders: {e}")),
        }
        match crate::preferences::folder_view(state, path, snapshot.folder.as_ref()) {
            Ok(v) => snapshot.view = v,
            Err(e) => snapshot.warning = Some(e.to_string()),
        }
        Ok(snapshot)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ViewMode {
    #[default]
    List,
    Icons,
}
#[derive(Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Sort {
    #[default]
    Name,
    Modified,
    Size,
    Kind,
}

pub(crate) struct NameCollation(Option<icu_collator::CollatorBorrowed<'static>>);

impl NameCollation {
    pub(crate) fn compare(&self, a: &str, b: &str) -> std::cmp::Ordering {
        self.0
            .as_ref()
            .map_or_else(|| a.cmp(b), |c| c.compare(a, b))
    }

    fn sort_key(&self, text: &str) -> Vec<u8> {
        let Some(collator) = &self.0 else {
            return text.as_bytes().to_vec();
        };
        let mut bytes = Vec::with_capacity(text.len() + 2);
        let Ok(()) = collator.write_sort_key_to(text, &mut bytes);
        bytes
    }
}

pub(crate) fn collator() -> NameCollation {
    use icu_collator::{
        Collator, CollatorPreferences,
        options::{CollatorOptions, Strength},
        preferences::CollationNumericOrdering,
    };
    let mut prefs = sys_locale::get_locale()
        .and_then(|s| s.parse::<icu_locale_core::Locale>().ok())
        .map(CollatorPreferences::from)
        .unwrap_or_default();
    prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    let mut options = CollatorOptions::default();
    options.strength = Some(Strength::Primary);
    NameCollation(
        Collator::try_new(prefs, options)
            .inspect_err(|error| eprintln!("Could not load desktop collation data: {error}"))
            .ok(),
    )
}
fn size_key(file: &FileEntry, folders: &HashMap<PathBuf, u64>) -> i128 {
    if file.kind == EntryKind::Folder {
        return folders.get(&file.path).copied().map_or(-1, i128::from);
    }
    file.size_bytes.map_or(0, i128::from)
}

impl Sort {
    pub fn next_descending(self, current: Self, descending: bool) -> bool {
        if self == current {
            !descending
        } else {
            matches!(self, Self::Size | Self::Modified)
        }
    }
    pub fn same_position(self, old: &FileEntry, new: &FileEntry) -> bool {
        match self {
            Self::Name => old.name == new.name,
            Self::Size => old.kind == new.kind && old.size_bytes == new.size_bytes,
            Self::Modified => old.modified == new.modified,
            Self::Kind => old.kind == new.kind,
        }
    }
    pub fn comparator(
        self,
        descending: bool,
        folders: &HashMap<PathBuf, u64>,
    ) -> impl Fn(&FileEntry, &FileEntry) -> std::cmp::Ordering + '_ {
        let collation = collator();
        move |a, b| {
            let primary = match self {
                Self::Name => collation.compare(&a.name, &b.name),
                Self::Kind => collation.compare(&kind_label(a), &kind_label(b)),
                Self::Size => size_key(a, folders).cmp(&size_key(b, folders)),
                Self::Modified => a
                    .modified
                    .unwrap_or(std::time::UNIX_EPOCH)
                    .cmp(&b.modified.unwrap_or(std::time::UNIX_EPOCH)),
            };
            (if descending {
                primary.reverse()
            } else {
                primary
            })
            .then_with(|| collation.compare(&a.name, &b.name))
        }
    }
    pub fn apply(self, entries: &mut [FileEntry], descending: bool) {
        self.apply_with_sizes(entries, descending, &HashMap::new());
    }

    pub(super) fn apply_with_sizes(
        self,
        entries: &mut [FileEntry],
        descending: bool,
        folders: &HashMap<PathBuf, u64>,
    ) {
        use std::cmp::Reverse;
        let collator = collator();
        // The filesystem listing is already naturally sorted. When that order
        // agrees with the desktop locale, keep it without allocating sort keys.
        if self == Self::Name
            && !descending
            && entries.is_sorted_by(|a, b| collator.compare(&a.name, &b.name).is_le())
        {
            return;
        }
        let key = |text: &str| collator.sort_key(text);
        if self == Self::Name {
            if descending {
                entries.sort_by_cached_key(|e| Reverse(key(&e.name)))
            } else {
                entries.sort_by_cached_key(|e| key(&e.name))
            }
        } else {
            #[derive(Eq, PartialEq, Ord, PartialOrd)]
            enum Column {
                Size(i128),
                Modified(std::time::SystemTime),
                Kind(Vec<u8>),
            }
            let primary = |e: &FileEntry| match self {
                Self::Size => Column::Size(size_key(e, folders)),
                Self::Modified => Column::Modified(e.modified.unwrap_or(std::time::UNIX_EPOCH)),
                Self::Kind => Column::Kind(key(&kind_label(e))),
                Self::Name => unreachable!(),
            };
            if descending {
                entries.sort_by_cached_key(|e| (Reverse(primary(e)), key(&e.name)))
            } else {
                entries.sort_by_cached_key(|e| (primary(e), key(&e.name)))
            }
        }
    }
}

pub fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || "File System".into(),
        |v| v.to_string_lossy().into_owned(),
    )
}
pub fn kind_label(entry: &FileEntry) -> String {
    match entry.kind {
        EntryKind::Folder => "Folder".into(),
        EntryKind::Symlink => "Link".into(),
        EntryKind::Other => "Special file".into(),
        EntryKind::File => match entry
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "md" => "Markdown document".into(),
            "txt" => "Plain text".into(),
            "rs" => "Rust source".into(),
            "py" => "Python source".into(),
            "json" => "JSON document".into(),
            "png" | "jpg" | "jpeg" | "webp" | "gif" => "Image".into(),
            "pdf" => "PDF document".into(),
            "" => "Document".into(),
            other => format!("{} file", other.to_uppercase()),
        },
    }
}
pub async fn free_space(path: &Path, executor: &gpui::BackgroundExecutor) -> Option<String> {
    let (available, _) = crate::drives::capacity::read(path, executor).await?;
    Some(format!("{} available", capacity(available)))
}

pub(super) fn drive_capacity(free: u64, total: u64) -> String {
    format!("{} free of {}", capacity(free), capacity(total))
}

fn capacity(available: u64) -> String {
    let unit = if available >= 1 << 40 {
        (1_u64 << 40, "TB")
    } else {
        (1_u64 << 30, "GB")
    };
    if available < unit.0 {
        return bytes(available);
    }
    let n = available as f64 / unit.0 as f64;
    let mut value = if n < 100. {
        format!("{n:.1}")
    } else {
        format!("{n:.0}")
    };
    if value.ends_with(".0") {
        value.truncate(value.len() - 2);
    }
    format!("{value} {}", unit.1)
}

pub fn item_count(count: usize) -> String {
    format!("{count} {}", if count == 1 { "item" } else { "items" })
}

pub fn bytes(size: u64) -> String {
    if size < 1024 {
        return format!("{size} B");
    }
    if size < 1_048_576 {
        let kb = size as f64 / 1024.;
        return if size < 10_240 {
            format!("{kb:.1} KB")
        } else {
            format!("{kb:.0} KB")
        };
    }
    format!("{:.1} MB", size as f64 / 1_048_576.)
}
pub fn date(time: SystemTime) -> String {
    friendly_date(DateTime::<Local>::from(time), Local::now())
}

pub fn friendly_date(time: DateTime<Local>, now: DateTime<Local>) -> String {
    let time_of_day = time.format("%-I:%M %p");
    let day = time.date_naive();
    let today = now.date_naive();
    if day == today {
        format!("Today at {time_of_day}")
    } else if today.pred_opt() == Some(day) {
        format!("Yesterday at {time_of_day}")
    } else {
        format!("{} at {time_of_day}", time.format("%b %-d, %Y"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finder_sort_mixes_files_and_folders_and_breaks_column_ties_by_name() {
        let item = |name: &str, kind: EntryKind| FileEntry {
            name: name.into(),
            path: name.into(),
            kind,
            size_bytes: (kind == EntryKind::File).then_some(40),
            modified: None,
        };
        let mut entries = vec![
            item("b2", EntryKind::Folder),
            item("A10", EntryKind::File),
            item("a2", EntryKind::Folder),
            item("B1", EntryKind::File),
        ];
        let names = |items: &[FileEntry]| items.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        Sort::Name.apply(&mut entries, false);
        assert_eq!(names(&entries), ["a2", "A10", "B1", "b2"]);
        Sort::Name.apply(&mut entries, true);
        assert_eq!(names(&entries), ["b2", "B1", "A10", "a2"]);
        Sort::Size.apply(&mut entries, true);
        assert_eq!(names(&entries), ["A10", "B1", "a2", "b2"]);
        assert!(Sort::Modified.next_descending(Sort::Name, false));
        assert!(!Sort::Kind.next_descending(Sort::Size, true));
    }
}
