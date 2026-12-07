use super::*;
use crate::{EntryKind, FileEntry};
use std::collections::{BinaryHeap, HashMap};

/// Matches the window's 30-day modification-time view. Each Connected Folder
/// has its own tree budget. Standard Folders contribute their top level.
pub fn list_recents(state: &Path, standard_top: &[PathBuf]) -> io::Result<Vec<FileEntry>> {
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
    let mut best = RecentList {
        cutoff,
        rank: BinaryHeap::new(),
        items: HashMap::new(),
    };
    for folder in registry.folders() {
        let Ok(scope) = Scope::new(state, folder, false) else {
            continue;
        };
        let rules = match &scope.folder_state {
            Some(f) => configured_rules(f, &folder.root)?,
            None => Gitignore::empty(),
        };
        let mut remaining = bound;
        best.walk(
            &scope,
            &scope.root,
            &rules,
            Path::new(""),
            0,
            &mut remaining,
        )?;
    }
    let protected = state
        .canonicalize()
        .or_else(|_| std::path::absolute(state))?;
    let mut seen = HashSet::new();
    for standard in standard_top {
        let Ok(path) = standard.canonicalize() else {
            continue;
        };
        if !seen.insert(path.clone())
            || registry.context(&path).is_some()
            || path.starts_with(&protected)
            || path_reserved(&path)
        {
            continue;
        }
        let Ok(dir) = crate::portable::root_dir_no_link(&path) else {
            continue;
        };
        for item in fs::Dir::read_from(&dir)?.take(bound) {
            let entry = item?;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if name.starts_with('.') || always_hidden(name) || name == "Icon\r" {
                continue;
            }
            let absolute = path.join(name);
            if absolute.starts_with(&protected) {
                continue;
            }
            best.file(&dir, name, absolute);
        }
    }
    let mut rows: Vec<_> = best.items.into_values().collect();
    rows.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(rows)
}
struct RecentList {
    cutoff: SystemTime,
    rank: BinaryHeap<std::cmp::Reverse<(SystemTime, PathBuf)>>,
    items: HashMap<PathBuf, FileEntry>,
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
        if self.rank.len() == 200 {
            if self.rank.peek().is_some_and(|v| v.0.0 >= time) {
                return;
            }
            let std::cmp::Reverse((_, old)) = self.rank.pop().unwrap();
            self.items.remove(&old);
        }
        self.rank.push(std::cmp::Reverse((time, path.clone())));
        self.items.insert(
            path.clone(),
            FileEntry {
                name: name.into(),
                path,
                kind: EntryKind::File,
                size_bytes: Some(stat.st_size.max(0) as u64),
                modified: Some(time),
            },
        );
    }
    fn walk(
        &mut self,
        scope: &Scope,
        dir: &OwnedFd,
        rules: &Gitignore,
        rel: &Path,
        depth: usize,
        left: &mut usize,
    ) -> io::Result<()> {
        for entry in fs::Dir::read_from(dir)? {
            if *left == 0 {
                break;
            }
            let entry = entry?;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if matches!(name, "." | "..") || always_hidden(name) {
                continue;
            }
            let path = rel.join(name);
            let full = scope.path.join(&path);
            if scope.contains(&path).is_err() {
                continue;
            }
            let Ok(s) = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) else {
                continue;
            };
            let kind = DiskType::from_raw_mode(s.st_mode);
            if !matches!(kind, DiskType::RegularFile | DiskType::Directory)
                || rules
                    .matched(&full, kind == DiskType::Directory)
                    .is_ignore()
            {
                continue;
            }
            *left -= 1;
            if kind == DiskType::RegularFile {
                self.file(dir, name, full)
            } else if depth < 20
                && let Ok(child) = child_dir(dir, name)
                && scope.assert_own_dir(&child).is_ok()
                && crate::portable::same_mount(dir, &child)?
            {
                self.walk(scope, &child, rules, &path, depth + 1, left)?;
            }
        }
        Ok(())
    }
}
