//! The displayed order and path lookup describe the same folder snapshot.
use crate::{FileEntry, Sort};
use std::{
    collections::{BTreeSet, HashMap},
    ops::Deref,
    path::{Path, PathBuf},
};

const FOLDER_LIMIT: usize = 200_000;

#[derive(Default)]
pub(crate) struct Listing {
    pub truncated: bool,
    rows: Vec<FileEntry>,
    by_path: HashMap<PathBuf, usize>,
    links: HashMap<PathBuf, String>,
}

impl Listing {
    pub(crate) fn new(rows: Vec<FileEntry>) -> Self {
        let mut listing = Self {
            rows,
            by_path: HashMap::new(),
            links: HashMap::new(),
            truncated: false,
        };
        listing.index_rows();
        listing.links = listing
            .rows
            .iter()
            .filter_map(|entry| {
                let label = link_kind(entry)?;
                Some((entry.path.clone(), label))
            })
            .collect();
        listing
    }

    pub(crate) fn folder(mut rows: Vec<FileEntry>) -> Self {
        let truncated = rows.len() > FOLDER_LIMIT;
        rows.truncate(FOLDER_LIMIT);
        let mut listing = Self::new(rows);
        listing.truncated = truncated;
        listing
    }

    fn index_rows(&mut self) {
        self.by_path.clear();
        self.by_path.reserve(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            self.by_path.entry(row.path.clone()).or_insert(index);
        }
    }

    pub(crate) fn index(&self, path: &Path) -> Option<usize> {
        self.by_path.get(path).copied()
    }

    pub(crate) fn link_label(&self, path: &Path) -> Option<&str> {
        self.links.get(path).map(String::as_str)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn selected_rows(
        &self,
        selection: &BTreeSet<PathBuf>,
        limit: usize,
    ) -> impl Iterator<Item = &FileEntry> {
        let mut indices: Vec<usize> = selection
            .iter()
            .filter_map(|path| self.index(path))
            .collect();
        // The Info card needs only the first rows in display order.
        if limit < indices.len() {
            indices.select_nth_unstable(limit);
            indices.truncate(limit);
        }
        indices.sort_unstable();
        indices.into_iter().map(|index| &self.rows[index])
    }

    pub(crate) fn patch(
        &mut self,
        mut updates: HashMap<PathBuf, (Option<FileEntry>, Option<String>)>,
        sort: Sort,
        descending: bool,
        folder_sizes: &HashMap<PathBuf, u64>,
    ) {
        let before = self.rows.len();
        let mut insert = Vec::new();
        for (path, (_, link)) in &mut updates {
            if let Some(label) = link.take() {
                self.links.insert(path.clone(), label);
            } else {
                self.links.remove(path);
            }
        }
        self.rows.retain_mut(|row| match updates.remove(&row.path) {
            Some((Some(next), _)) if sort.same_position(row, &next) => {
                *row = next;
                true
            }
            Some((Some(next), _)) => {
                insert.push(next);
                false
            }
            Some((None, _)) => false,
            None => true,
        });
        insert.extend(updates.into_values().filter_map(|(entry, _)| entry));
        if insert.is_empty() && self.rows.len() == before {
            return;
        }
        let compare = sort.comparator(descending, folder_sizes);
        for entry in insert {
            let index = self
                .rows
                .partition_point(|other| !compare(other, &entry).is_gt());
            self.rows.insert(index, entry);
        }
        self.truncated = self.rows.len() > FOLDER_LIMIT;
        self.rows.truncate(FOLDER_LIMIT);
        self.index_rows();
        if self.truncated {
            self.links.retain(|path, _| self.by_path.contains_key(path));
        }
    }
}

pub(crate) fn link_kind(entry: &FileEntry) -> Option<String> {
    use amplefile_core::EntryKind;

    if entry.kind != EntryKind::Symlink {
        return None;
    }
    let link = std::fs::read_link(&entry.path).ok()?;
    let destination = entry.path.parent()?.join(link);
    let Ok(target) = std::fs::metadata(&destination) else {
        return Some("Broken Link".into());
    };
    let mut original = entry.clone();
    original.path = destination;
    original.kind = if target.is_dir() {
        EntryKind::Folder
    } else {
        EntryKind::File
    };
    Some(format!("Link to {}", crate::places::kind_label(&original)))
}

#[cfg(test)]
#[test]
fn a_quarter_million_entries_expose_only_the_first_two_hundred_thousand() {
    let rows = (0..250_000)
        .map(|n| {
            let name = format!("{n}.txt");
            FileEntry {
                path: Path::new("/listing").join(&name),
                name,
                kind: amplefile_core::EntryKind::File,
                size_bytes: Some(0),
                modified: None,
            }
        })
        .collect();
    let listing = Listing::folder(rows);
    assert!(listing.truncated);
    assert_eq!(listing.len(), 200_000);
    assert_eq!(
        listing.index(Path::new("/listing/199999.txt")),
        Some(199_999)
    );
    assert_eq!(listing.index(Path::new("/listing/200000.txt")), None);
}
impl Deref for Listing {
    type Target = [FileEntry];

    fn deref(&self) -> &[FileEntry] {
        &self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use amplefile_core::EntryKind;

    fn entry(name: &str, bytes: u64) -> FileEntry {
        FileEntry {
            path: Path::new("/fixture").join(name),
            name: name.into(),
            kind: EntryKind::File,
            size_bytes: Some(bytes),
            modified: None,
        }
    }

    #[test]
    fn summary_follows_visible_order_across_updates_and_removals() {
        let alpha = entry("alpha", 10);
        let beta = entry("beta", 40);
        let gamma = entry("gamma", 30);
        let mut listing = Listing::new(vec![beta.clone(), gamma.clone(), alpha.clone()]);
        let mut selected =
            BTreeSet::from([alpha.path.clone(), beta.path.clone(), gamma.path.clone()]);

        let first_two = |listing: &Listing, selected: &BTreeSet<PathBuf>| {
            listing
                .selected_rows(selected, 2)
                .map(|row| (row.name.clone(), row.size_bytes))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            first_two(&listing, &selected),
            [("beta".into(), Some(40)), ("gamma".into(), Some(30))]
        );

        listing.patch(
            HashMap::from([
                (alpha.path.clone(), (Some(entry("alpha", 50)), None)),
                (beta.path.clone(), (None, None)),
                (gamma.path.clone(), (Some(entry("gamma", 30)), None)),
            ]),
            Sort::Size,
            true,
            &HashMap::new(),
        );
        selected.insert("/fixture/no-longer-listed".into());
        assert_eq!(listing.index(&beta.path), None);
        assert_eq!(
            first_two(&listing, &selected),
            [("alpha".into(), Some(50)), ("gamma".into(), Some(30))]
        );
    }

    #[test]
    #[ignore = "local wall-clock comparison with the former folder scan"]
    fn large_listing_selection_timing() {
        use std::{hint::black_box, time::Instant};

        let listing = Listing::new(
            (1..=100_000)
                .map(|i| entry(&format!("Item-{i:06}.txt"), i))
                .collect(),
        );
        for count in [2, 1_000] {
            let selected: BTreeSet<_> = listing[listing.len() - count..]
                .iter()
                .map(|row| row.path.clone())
                .collect();
            let scan = || {
                listing
                    .iter()
                    .filter(|row| selected.contains(&row.path))
                    .take(8)
                    .map(|row| &row.path)
                    .collect::<Vec<_>>()
            };
            let lookup = || {
                listing
                    .selected_rows(&selected, 8)
                    .map(|row| &row.path)
                    .collect::<Vec<_>>()
            };
            assert_eq!(scan(), lookup());

            let mut before = Vec::new();
            let mut after = Vec::new();
            fn sample<'a>(run: impl FnOnce() -> Vec<&'a PathBuf>) -> f64 {
                let start = Instant::now();
                black_box(run());
                start.elapsed().as_secs_f64() * 1_000.
            }
            for _ in 0..8 {
                before.push(sample(&scan));
                after.push(sample(&lookup));
                after.push(sample(&lookup));
                before.push(sample(&scan));
            }
            println!("files=100000 selected={count} scan_ms={before:?} lookup_ms={after:?}");
        }
    }
}
