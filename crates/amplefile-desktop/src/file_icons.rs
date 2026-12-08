//! Shared file glyphs and Connected Folder symbols from the released renderer.
use amplefile_core::{ConnectedFolder, EntryKind, FileEntry};
use gpui::{Img, Resource, SharedString, prelude::*, px};
use regex::bytes::{RegexSet, RegexSetBuilder};
use serde::Deserialize;
use std::{
    borrow::Cow,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Default, Deserialize)]
struct FileMap {
    names: HashMap<String, String>,
    extensions: HashMap<String, String>,
    patterns: Vec<(bool, String, String)>,
}

static MAP: LazyLock<FileMap> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/file-icon-map.json")).unwrap_or_default()
});
static PATH_RULES: LazyLock<RegexSet> = LazyLock::new(|| rules(true));
static NAME_RULES: LazyLock<RegexSet> = LazyLock::new(|| rules(false));
static ARTWORK: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/vscode-file-icons.json")).unwrap_or_default()
});

#[derive(Deserialize)]
struct FolderIcon {
    artwork: String,
    aliases: Vec<String>,
}

static FOLDERS: LazyLock<HashMap<String, FolderIcon>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/connected-folder-icons.json")).unwrap_or_default()
});
static FOLDER_ALIASES: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    FOLDERS
        .iter()
        .flat_map(|(name, icon)| {
            icon.aliases
                .iter()
                .map(move |alias| (alias.as_str(), name.as_str()))
        })
        .collect()
});

fn rules(full_path: bool) -> RegexSet {
    RegexSetBuilder::new(
        MAP.patterns
            .iter()
            .filter(|(path, _, _)| *path == full_path)
            .map(|(_, pattern, _)| pattern),
    )
    .unicode(false)
    .build()
    .unwrap_or_else(|error| {
        eprintln!("Could not read the file icon rules: {error}");
        RegexSet::empty()
    })
}

pub fn file_artwork(path: &str) -> Option<Cow<'static, [u8]>> {
    ARTWORK.get(path).map(|art| Cow::Borrowed(art.as_bytes()))
}

pub fn folder_artwork(path: &str) -> Option<Cow<'static, [u8]>> {
    let name = path.strip_suffix(".svg")?;
    FOLDERS
        .get(name)
        .map(|art| Cow::Borrowed(art.artwork.as_bytes()))
}

pub fn folder_name(name: &str) -> Option<&'static str> {
    FOLDERS
        .get_key_value(name)
        .map(|(key, _)| key.as_str())
        .or_else(|| FOLDER_ALIASES.get(name).copied())
}

pub fn folder_symbol(name: &str) -> gpui::SharedString {
    format!("connected-folder-symbols/{name}.svg").into()
}

fn icon_for(path: &str) -> &str {
    let name = path
        .rsplit('/')
        .find(|part| !part.is_empty())
        .unwrap_or(path);
    if let Some(icon) = MAP.names.get(name) {
        return icon;
    }
    for (matcher, input, full_path) in [(&*PATH_RULES, path, true), (&*NAME_RULES, name, false)] {
        if let Some(index) = matcher.matches(input.as_bytes()).into_iter().next()
            && let Some((_, _, glyph)) = MAP
                .patterns
                .iter()
                .filter(|(rule, _, _)| *rule == full_path)
                .nth(index)
        {
            return glyph;
        }
    }
    let trimmed = name.trim_start_matches('.');
    if name.starts_with('.')
        && !trimmed.contains('.')
        && let Some(icon) = MAP.extensions.get(trimmed)
    {
        return icon;
    }
    for (dot, _) in trimmed.match_indices('.') {
        if let Some(icon) = MAP.extensions.get(&trimmed[dot + 1..]) {
            return icon;
        }
    }
    "default-file"
}

#[derive(Clone)]
pub(super) struct FileIcon {
    dark: SharedString,
    light: Option<SharedString>,
}

impl FileIcon {
    fn resolve(path: &Path) -> Self {
        let path = path.to_string_lossy().replace('\\', "/").to_lowercase();
        let icon = icon_for(&path);
        let light = format!("{icon}-light.svg");
        Self {
            dark: format!("file-artwork/{icon}.svg").into(),
            light: ARTWORK
                .contains_key(&light)
                .then(|| format!("file-artwork/{light}").into()),
        }
    }

    pub(super) fn draw(&self, size: f32) -> Img {
        let asset = if crate::appearance::is_light() {
            self.light.as_ref().unwrap_or(&self.dark)
        } else {
            &self.dark
        };
        gpui::img(gpui::ImageSource::Resource(Resource::Embedded(
            asset.clone(),
        )))
        .size(px(size))
        .flex_shrink_0()
        .object_fit(gpui::ObjectFit::Contain)
    }
}

pub fn file(path: &Path, size: f32) -> Img {
    FileIcon::resolve(path).draw(size)
}

pub(super) enum EntryIcon {
    Folder(Option<String>),
    File(FileIcon),
}

struct CachedEntry {
    name: String,
    kind: EntryKind,
    icon: EntryIcon,
}

/// Each file window tab retains resolved artwork for its visible entries.
/// Registry changes rebuild the root index independently of the paint loop.
#[derive(Default)]
pub(super) struct EntryIcons {
    roots: HashMap<PathBuf, String>,
    entries: HashMap<PathBuf, CachedEntry>,
}

impl EntryIcons {
    pub(super) fn set_membership(&mut self, folders: &[ConnectedFolder]) {
        let roots = folders
            .iter()
            .map(|f| (f.root.clone(), f.id.clone()))
            .collect();
        if self.roots != roots {
            self.roots = roots;
            self.entries
                .retain(|_, entry| entry.kind != EntryKind::Folder);
        }
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(super) fn invalidate(&mut self, path: &Path) {
        self.entries.remove(path);
    }

    pub(super) fn get(&mut self, file: &FileEntry) -> &EntryIcon {
        if self
            .entries
            .get(&file.path)
            .is_none_or(|old| old.name != file.name || old.kind != file.kind)
        {
            let icon = if file.kind == EntryKind::Folder {
                EntryIcon::Folder(self.roots.get(&file.path).cloned())
            } else {
                EntryIcon::File(FileIcon::resolve(&file.path))
            };
            return &self
                .entries
                .entry(file.path.clone())
                .insert_entry(CachedEntry {
                    name: file.name.clone(),
                    kind: file.kind,
                    icon,
                })
                .into_mut()
                .icon;
        }
        &self.entries[&file.path].icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn released_file_type_names_extensions_and_paths_select_distinct_artwork() {
        let examples = [
            ("report.pdf", "file-type-pdf"),
            ("script.py", "file-type-python"),
            ("letter.docx", "file-type-word"),
            ("/project/.github/workflows/test.yml", "file-type-yaml"),
        ];
        assert_eq!(PATH_RULES.len() + NAME_RULES.len(), MAP.patterns.len());
        let mut art = std::collections::HashSet::new();
        for (path, expected) in examples {
            let glyph = icon_for(path);
            assert_eq!(glyph, expected);
            let svg = file_artwork(&format!("{glyph}.svg")).unwrap();
            assert!(art.insert(svg));
        }
        assert!(
            MAP.names
                .values()
                .chain(MAP.extensions.values())
                .all(|name| ARTWORK.contains_key(&format!("{name}.svg")))
        );
    }

    #[test]
    fn file_row_artwork_tracks_registration_and_kind_changes_on_the_same_path() {
        let path = PathBuf::from("/example/Report.pdf");
        let mut entry = FileEntry {
            name: "Report.pdf".into(),
            path: path.clone(),
            kind: EntryKind::File,
            size_bytes: Some(70),
            modified: None,
        };
        let mut cache = EntryIcons::default();
        assert!(
            matches!(cache.get(&entry), EntryIcon::File(icon) if icon.dark.as_ref() == "file-artwork/file-type-pdf.svg")
        );
        entry.kind = EntryKind::Folder;
        assert!(matches!(cache.get(&entry), EntryIcon::Folder(None)));
        let folder: ConnectedFolder = serde_json::from_value(serde_json::json!({
            "name": "Accounts", "id": "space-1234567890abcdef", "connectedFolderRoot": path,
            "location": {"kind":"local","storage":"linked"}, "createdAt": "", "updatedAt": ""
        }))
        .unwrap();
        cache.set_membership(&[folder]);
        assert!(
            matches!(cache.get(&entry), EntryIcon::Folder(Some(id)) if id == "space-1234567890abcdef")
        );
        cache.set_membership(&[]);
        assert!(matches!(cache.get(&entry), EntryIcon::Folder(None)));
    }

    #[test]
    fn connected_symbols_use_the_complete_fluent_catalog() {
        assert_eq!(FOLDERS.len(), 223);
        let icons = ["leaf", "cat", "rocket", "document-pdf"].map(|name| {
            let name = folder_name(name).unwrap();
            folder_artwork(&format!("{name}.svg")).unwrap()
        });
        assert_eq!(
            icons.iter().collect::<std::collections::HashSet<_>>().len(),
            4
        );
        for svg in icons {
            assert!(resvg::usvg::Tree::from_data(&svg, &Default::default()).is_ok());
        }
    }
}
