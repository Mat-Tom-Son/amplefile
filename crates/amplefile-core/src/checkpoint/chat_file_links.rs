//! Resolve the names mentioned in one batch of Worker replies. Only regular
//! files owned by this Connected Folder can become a file-manager link.
use super::*;
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_CANDIDATES: usize = 32;

fn visible(scope: &Scope, path: &Path, name: &str) -> bool {
    !excluded(name)
        && !office_lock(name)
        && crate::folder::entry_visible(
            &scope.path.join(path.parent().unwrap_or(Path::new(""))),
            name.as_ref(),
            false,
        )
        && scope.contains(path).is_ok()
}

fn direct(scope: &Scope, path: &Path) -> crate::CoreResult<bool> {
    let mut dir = rustix::io::dup(&scope.root)?;
    let mut relative_path = PathBuf::new();
    let mut names = relative(path)?.split('/').peekable();
    while let Some(name) = names.next() {
        relative_path.push(name);
        if !visible(scope, &relative_path, name) {
            return Ok(false);
        }
        if names.peek().is_none() {
            let stat = fs::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
            return Ok(DiskType::from_raw_mode(stat.st_mode) == DiskType::RegularFile);
        }
        dir = child_dir(&dir, name)?;
        scope.assert_own_dir(&dir)?;
    }
    Ok(false)
}
fn walk(
    scope: &Scope,
    dir: &OwnedFd,
    path: &Path,
    names: &mut HashMap<String, Option<PathBuf>>,
    seen: &mut HashSet<(u64, u64)>,
    cancelled: &AtomicBool,
) -> crate::CoreResult<()> {
    let stat = fs::fstat(dir)?;
    let key = (crate::portable::device(&stat), stat.st_ino);
    if !seen.insert(key) {
        return Err(invalid("A directory was encountered twice.").into());
    }
    for entry in fs::Dir::read_from(dir)? {
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else {
            continue;
        };
        if matches!(name, "." | "..") {
            continue;
        }
        let rel = path.join(name);
        if !visible(scope, &rel, name) {
            continue;
        }
        let kind = match entry.file_type() {
            DiskType::Unknown => {
                DiskType::from_raw_mode(fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?.st_mode)
            }
            kind => kind,
        };
        if kind == DiskType::Directory {
            let child = child_dir(dir, name)?;
            scope.assert_own_dir(&child)?;
            walk(scope, &child, &rel, names, seen, cancelled)?;
        } else if kind == DiskType::RegularFile
            && let Some(slot) = names.get_mut(&name.to_lowercase())
        {
            // An empty path marks an ambiguous basename, including a third match.
            *slot = Some(if slot.is_some() { PathBuf::new() } else { rel });
        }
    }
    Ok(())
}

pub fn exact_chat_files(
    state: &Path,
    folder: &ConnectedFolder,
    paths: &[String],
) -> crate::CoreResult<HashSet<String>> {
    let scope = Scope::new(state, folder, false)?;
    let files = paths
        .iter()
        .filter(|path| direct(&scope, Path::new(path)).unwrap_or(false))
        .cloned()
        .collect();
    scope.verify_root()?;
    Ok(files)
}

pub fn resolve_chat_file_links(
    state: &Path,
    folder: &ConnectedFolder,
    candidates: &[String],
    cancelled: &AtomicBool,
) -> crate::CoreResult<HashMap<String, PathBuf>> {
    let mut found = HashMap::new();
    if candidates.is_empty() {
        return Ok(found);
    }
    let scope = Scope::new(state, folder, false)?;
    let mut missing = HashMap::new();
    for candidate in candidates.iter().take(MAX_CANDIDATES) {
        let path = Path::new(candidate);
        if cancelled.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if relative(path).is_err() {
            continue;
        }
        match direct(&scope, path) {
            Ok(true) => {
                found.insert(candidate.clone(), path.to_owned());
            }
            // An exact match to a hidden item, directory or symlink must not
            // silently redirect a click to a different item with the same name.
            Err(e) if e.kind() == io::ErrorKind::NotFound && !candidate.contains('/') => {
                missing.insert(candidate.to_lowercase(), None);
            }
            _ => {}
        }
    }
    if !missing.is_empty()
        && walk(
            &scope,
            &scope.root,
            Path::new(""),
            &mut missing,
            &mut HashSet::new(),
            cancelled,
        )
        .is_ok()
    {
        for candidate in candidates.iter().take(MAX_CANDIDATES) {
            if let Some(Some(path)) = missing.get(&candidate.to_lowercase())
                && !path.as_os_str().is_empty()
                && direct(&scope, path).unwrap_or(false)
            {
                found.insert(candidate.clone(), path.clone());
            }
        }
    }
    scope.verify_root()?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{create_dir_all, write};
    use std::os::unix::fs::symlink;

    #[test]
    fn resolves_exact_then_unique_visible_owned_regular_files() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("State");
        let root = temp.path().join("Workshop");
        for dir in ["one", "two", ".hidden", "child"] {
            create_dir_all(root.join(dir)).unwrap();
        }
        let folder = Registry::connect(&state, &root).unwrap();
        let _child = Registry::connect(&state, &root.join("child")).unwrap();
        for file in [
            "top.md",
            "two/top.md",
            "one/Only.md",
            "one/same.md",
            "two/SAME.md",
            ".hidden/hidden.md",
            "child/sensitive.md",
        ] {
            write(root.join(file), b"fixture").unwrap();
        }
        symlink(root.join("one/Only.md"), root.join("alias.md")).unwrap();
        symlink(root.join("one"), root.join("alias")).unwrap();
        let names = [
            "top.md",
            "one/Only.md",
            "only.md",
            "same.md",
            "alias.md",
            "alias/Only.md",
            "hidden.md",
            "child/sensitive.md",
            "sensitive.md",
            "missing.md",
        ];
        let names = names.map(String::from);
        let cancelled = AtomicBool::new(false);
        let result = resolve_chat_file_links(&state, &folder, &names, &cancelled).unwrap();
        assert_eq!(result.len(), 3);
        assert_eq!(result["top.md"], Path::new("top.md"));
        assert_eq!(result["only.md"], Path::new("one/Only.md"));
        assert_eq!(result["one/Only.md"], Path::new("one/Only.md"));
        std::fs::remove_file(root.join("one/Only.md")).unwrap();
        symlink(root.join("top.md"), root.join("one/Only.md")).unwrap();
        assert!(
            resolve_chat_file_links(&state, &folder, &["one/Only.md".into()], &cancelled)
                .unwrap()
                .is_empty()
        );
        cancelled.store(true, Ordering::Relaxed);
        assert_eq!(
            resolve_chat_file_links(&state, &folder, &names, &cancelled)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }
}
