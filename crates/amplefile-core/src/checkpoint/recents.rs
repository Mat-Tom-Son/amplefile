use super::*;
use crate::{EntryKind, FileEntry};
use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences, options::CollatorOptions};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

/// Matches the window's 30-day modification-time view. Each Connected Folder
/// has its own tree budget. Standard Folders contribute their top level.
pub fn list_recents(state: &Path, standard_top: &[PathBuf]) -> crate::CoreResult<Vec<FileEntry>> {
    let registry = Registry::load(state)?;
    let now = SystemTime::now();
    let cutoff = now
        .checked_sub(std::time::Duration::from_secs(30 * 24 * 3600))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let bound = std::env::var("AMPLEFILE_TREE_MAX_ENTRIES")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(20_000);
    // Keep at most 200 results, even for thousands of folders.
    let prefs = sys_locale::get_locale()
        .and_then(|s| s.parse::<icu_locale_core::Locale>().ok())
        .map(CollatorPreferences::from)
        .unwrap_or_default();
    let mut best = RecentList {
        next: 0,
        collator: Collator::try_new(prefs, CollatorOptions::default())
            .map_err(|error| io::Error::other(error.to_string()))?,
        cutoff,
        rank: BinaryHeap::new(),
        items: HashMap::new(),
    };
    for folder in registry.folders() {
        let Ok(scope) = Scope::new(state, folder, false) else {
            continue;
        };
        let rules = match &scope.folder_state {
            Some(f) => {
                match read_patterns(f, false).and_then(|patterns| IgnoreRules::new(&patterns)) {
                    Ok(rules) => rules,
                    Err(_) => continue,
                }
            }
            None => IgnoreRules::default(),
        };
        let mut remaining = bound;
        let _ = best.walk(
            &scope,
            &scope.root,
            &rules,
            Path::new(""),
            0,
            &mut remaining,
        );
    }
    let protected = state
        .canonicalize()
        .or_else(|_| std::path::absolute(state))?;
    let mut seen = HashSet::new();
    for standard in standard_top {
        if !std::fs::symlink_metadata(standard).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        let Ok(path) = standard.canonicalize() else {
            continue;
        };
        if !seen.insert(path.clone())
            || registry.folders().iter().any(|f| f.root == path)
            || path.starts_with(&protected)
            || path_reserved(&path)
        {
            continue;
        }
        let Ok(dir) = crate::portable::root_dir_no_link(&path) else {
            continue;
        };
        if let Ok(entries) = best.candidates(&dir, None, Path::new(""), &IgnoreRules::default()) {
            for (folder, name) in entries.into_iter().take(bound) {
                if folder || name.starts_with('.') || name == "Icon\r" {
                    continue;
                }
                let full = path.join(&name);
                if !full.starts_with(&protected) {
                    best.file(&dir, &name, full);
                }
            }
        }
    }
    let mut with_order = best.items.into_values().collect::<Vec<_>>();
    with_order.sort_by(|(ai, a), (bi, b)| b.modified.cmp(&a.modified).then_with(|| ai.cmp(bi)));
    let rows = with_order.into_iter().map(|(_, entry)| entry).collect();
    Ok(rows)
}
struct RecentList {
    cutoff: SystemTime,
    rank: BinaryHeap<Reverse<(SystemTime, Reverse<usize>, PathBuf)>>,
    items: HashMap<PathBuf, (usize, FileEntry)>,
    next: usize,
    collator: CollatorBorrowed<'static>,
}
impl RecentList {
    fn file(&mut self, dir: &OwnedFd, name: &str, path: PathBuf) {
        let Ok(stat) = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) else {
            return;
        };
        if DiskType::from_raw_mode(stat.st_mode) != DiskType::RegularFile {
            return;
        }
        // stat already supplied the modification date: a recent-items read
        // never opens a file's contents (including a cloud placeholder).
        let Some(time) = DateTime::from_timestamp(stat.st_mtime, stat.st_mtime_nsec as u32)
            .map(SystemTime::from)
        else {
            return;
        };
        if time < self.cutoff || self.items.contains_key(&path) {
            return;
        }
        if self.rank.len() == 200
            && let Some(oldest) = self.rank.peek_mut()
        {
            if oldest.0.0 >= time {
                return;
            }
            let Reverse((_, _, old)) = std::collections::binary_heap::PeekMut::pop(oldest);
            self.items.remove(&old);
        }
        let order = self.next;
        self.next += 1;
        self.rank
            .push(Reverse((time, Reverse(order), path.clone())));
        self.items.insert(
            path.clone(),
            (
                order,
                FileEntry {
                    name: name.into(),
                    path,
                    kind: EntryKind::File,
                    size_bytes: Some(stat.st_size.max(0) as u64),
                    modified: Some(time),
                },
            ),
        );
    }
    fn walk(
        &mut self,
        scope: &Scope,
        dir: &OwnedFd,
        rules: &IgnoreRules,
        rel: &Path,
        depth: usize,
        left: &mut usize,
    ) -> crate::CoreResult<()> {
        for (folder, name) in self.candidates(dir, Some(scope), rel, rules)? {
            if *left == 0 {
                break;
            }
            let path = rel.join(&name);
            *left -= 1;
            if !folder {
                self.file(dir, &name, scope.path.join(path));
            } else if depth < 20
                && let Ok(child) = child_dir(dir, &name)
                && scope.assert_own_dir(&child).is_ok()
                && crate::portable::same_mount(dir, &child)?
            {
                // A directory can disappear/change permissions between its listing and open.
                let _ = self.walk(scope, &child, rules, &path, depth + 1, left);
            }
        }
        Ok(())
    }
    fn candidates(
        &self,
        dir: &OwnedFd,
        scope: Option<&Scope>,
        rel: &Path,
        rules: &IgnoreRules,
    ) -> crate::CoreResult<Vec<(bool, String)>> {
        let mut entries = vec![];
        for e in fs::Dir::read_from(dir)? {
            let e = e?;
            let Ok(name) = e.file_name().to_str() else {
                continue;
            };
            if matches!(name, "." | "..") || always_hidden(name) {
                continue;
            }
            let kind = match e.file_type() {
                DiskType::Unknown => match fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
                    Ok(s) => DiskType::from_raw_mode(s.st_mode),
                    Err(_) => continue,
                },
                kind => kind,
            };
            if !matches!(kind, DiskType::Directory | DiskType::RegularFile) {
                continue;
            }
            let path = rel.join(name);
            let folder = kind == DiskType::Directory;
            if scope.is_some_and(|s| s.contains(&path).is_err()) || rules.ignores(&path) {
                continue;
            }
            entries.push((folder, name.to_owned()));
        }
        // The released tree sorts folders first, then uses localeCompare,
        // before consuming its per-folder budget. readdir order is unspecified.
        entries.sort_by(|(ad, a), (bd, b)| bd.cmp(ad).then_with(|| self.collator.compare(a, b)));
        Ok(entries)
    }
}
