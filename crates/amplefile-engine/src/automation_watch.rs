use crate::{
    automation_declaration::{field, relative},
    invalid,
};
use amplefile_core::{ConnectedFolder, Registry};
use rustix::fs::{self, AtFlags, FileType, Mode, OFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Metadata {
    dev: u64,
    ino: u64,
    pub size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}
impl Metadata {
    pub fn file_id(&self) -> crate::automations::provenance::FileId {
        crate::automations::provenance::FileId(self.dev, self.ino)
    }
    pub fn encoded(&self) -> String {
        let ns = |(s, n): (i64, i64)| i128::from(s) * 1_000_000_000 + i128::from(n);
        format!(
            "{}:{}:{}:{}:{}",
            self.dev,
            self.ino,
            self.size,
            ns(self.mtime),
            ns(self.ctime)
        )
    }
    pub fn parse(s: &str) -> Option<Self> {
        let [dev, ino, size, mtime, ctime]: [&str; 5] =
            s.split(':').collect::<Vec<_>>().try_into().ok()?;
        let ns = |v: &str| {
            let v = v.parse::<i128>().ok()?;
            Some((
                v.div_euclid(1_000_000_000).try_into().ok()?,
                v.rem_euclid(1_000_000_000) as i64,
            ))
        };
        Some(Self {
            dev: dev.parse().ok()?,
            ino: ino.parse().ok()?,
            size: size.parse().ok()?,
            mtime: ns(mtime)?,
            ctime: ns(ctime)?,
        })
    }
}
pub(crate) type Snapshot = BTreeMap<String, Metadata>;
pub(crate) fn matches_ext(path: &str, ext: &Value) -> bool {
    let extlist = ext.as_array();
    extlist.is_none_or(|l| {
        l.is_empty()
            || l.iter()
                .filter_map(Value::as_str)
                .any(|e| path.to_lowercase().ends_with(&e.to_lowercase()))
    })
}
pub(crate) fn snapshot(
    state: &Path,
    folder: &ConnectedFolder,
    selector: &Value,
) -> crate::EngineResult<Snapshot> {
    let root = selector["path"]
        .as_str()
        .ok_or_else(|| invalid("Missing watch path."))?;
    relative(root, true)?;
    if amplefile_core::is_reserved_path(Path::new(root)) {
        return Err(
            invalid("A selector cannot enter hidden AmpleFile or Pi configuration.").into(),
        );
    }
    let registry = Registry::load(state)?;
    if registry.select(&folder.id)?.root != folder.root
        || amplefile_core::read_identity(&folder.root)?.is_none_or(|m| m.id != folder.id)
    {
        return Err(invalid("The Connected Folder identity has changed.").into());
    }
    let flag = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut start = fs::open(&folder.root, flag, Mode::empty())?;
    let offset = Path::new(root);
    for part in offset.components() {
        if let std::path::Component::Normal(name) = part {
            start = fs::openat(&start, name, flag, Mode::empty())?;
        }
    }
    let nested = registry
        .folders()
        .iter()
        .filter(|f| f.id != folder.id && f.root.starts_with(&folder.root))
        .filter_map(|f| f.root.strip_prefix(&folder.root).ok().map(Path::to_owned))
        .collect::<Vec<_>>();
    if nested.iter().any(|p| offset.starts_with(p)) {
        return Err(invalid("A selector cannot enter another Connected Folder.").into());
    }
    let mut pending: Vec<(OwnedFd, PathBuf, usize)> = vec![(start, offset.to_owned(), 0)];
    let mut out = Snapshot::new();
    let mut visits = 0;
    while let Some((dir, path, depth)) = pending.pop() {
        if depth > 256 {
            return Err(invalid("The Automation folder selector exceeds depth 256.").into());
        }
        for e in fs::Dir::read_from(&dir)? {
            let e = e?;
            let name = e
                .file_name()
                .to_str()
                .map_err(|_| invalid("An Automation cannot represent a filename."))?;
            if matches!(name, "." | "..")
                || amplefile_core::is_reserved_path(Path::new(name))
                || name.starts_with("~$")
                || (offset.as_os_str().is_empty() && name.starts_with('.'))
            {
                continue;
            }
            visits += 1;
            if visits > 200000 {
                return Err(invalid("The folder selector exceeds 200,000 entries.").into());
            }
            let dest = path.join(name);
            if nested.contains(&dest) {
                if selector["recursive"] == true {
                    return Err(invalid("A selector overlaps a nested Connected Folder.").into());
                }
                continue;
            }
            let stat = match fs::statat(&dir, e.file_name(), AtFlags::SYMLINK_NOFOLLOW) {
                Ok(s) => s,
                Err(rustix::io::Errno::NOENT) => continue,
                Err(e) => return Err(e.into()),
            };
            let key = dest.to_str().ok_or_else(|| invalid("Invalid filename."))?;
            match FileType::from_raw_mode(stat.st_mode) {
                FileType::Symlink
                    if offset.as_os_str().is_empty() && selector["recursive"] != true =>
                {
                    continue;
                }
                FileType::Symlink => {
                    return Err(
                        invalid("An Automation selector encountered a symbolic link.").into(),
                    );
                }
                FileType::Directory if selector["recursive"] == true => pending.push((
                    fs::openat(&dir, e.file_name(), flag, Mode::empty())?,
                    dest,
                    depth + 1,
                )),
                FileType::RegularFile if matches_ext(key, &selector["extensions"]) => {
                    out.insert(
                        key.into(),
                        Metadata {
                            dev: stat.st_dev as u64,
                            ino: stat.st_ino as u64,
                            size: stat.st_size as u64,
                            mtime: (stat.st_mtime as i64, stat.st_mtime_nsec as i64),
                            ctime: (stat.st_ctime as i64, stat.st_ctime_nsec as i64),
                        },
                    );
                    if out.len() > 50000 {
                        return Err(invalid("The folder selector exceeds 50,000 files.").into());
                    }
                }
                _ => {}
            }
        }
    }
    Ok(out)
}
pub(crate) fn changes(
    old: &Snapshot,
    new: &Snapshot,
    vacated: Option<&HashSet<crate::automations::provenance::FileId>>,
) -> Vec<String> {
    if let Some(vacated) = vacated {
        let old_ids = old.values().map(Metadata::file_id).collect::<HashSet<_>>();
        let new_ids = new.values().map(Metadata::file_id).collect::<HashSet<_>>();
        return new
            .iter()
            .filter(|(path, item)| {
                !old_ids.contains(&item.file_id())
                    && old.get(*path).is_none_or(|prior| {
                        let id = prior.file_id();
                        new_ids.contains(&id) || vacated.contains(&id)
                    })
            })
            .map(|(path, _)| path.clone())
            .collect();
    }
    let content = |value: &Metadata| (value.size, value.mtime);
    let renamed_from = old
        .iter()
        .filter(|(path, _)| !new.contains_key(*path))
        .map(|(_, item)| (item.file_id(), content(item)))
        .collect::<HashSet<_>>();
    new.iter()
        .filter(|(k, v)| match old.get(*k) {
            Some(prev) => content(v) != content(prev),
            None => !renamed_from.contains(&(v.file_id(), content(v))),
        })
        .map(|(k, _)| k.clone())
        .collect()
}

pub(crate) fn source_paths(
    state: &Path,
    folder: &ConnectedFolder,
    source: &Value,
) -> crate::EngineResult<Vec<PathBuf>> {
    match field(source, "kind")? {
        "tree" => Ok(snapshot(state, folder, source)?
            .into_keys()
            .map(Into::into)
            .collect()),
        "paths" => Ok(source["paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(Into::into)
            .collect()),
        _ => Err(invalid("Unsupported file selector.").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_and_arrived_paths_distinguish_renames_edits_and_replacements() {
        let entry = |ino, size| Metadata {
            dev: 1,
            ino,
            size,
            mtime: (7, 3),
            ctime: (17, 10),
        };
        let snapshots = [
            (
                "rename",
                vec![("original.md", entry(1, 8))],
                vec![("renamed.md", entry(1, 8))],
                vec![],
                vec![],
            ),
            (
                "rename and edit",
                vec![("original.md", entry(1, 8))],
                vec![("renamed.md", entry(1, 9))],
                vec!["renamed.md"],
                vec![],
            ),
            (
                "replacement at a moved file's name",
                vec![("original.md", entry(1, 8))],
                vec![("original.md", entry(2, 8)), ("renamed.md", entry(1, 8))],
                vec!["renamed.md"],
                vec!["original.md"],
            ),
            (
                "save by replacement",
                vec![("original.md", entry(1, 8))],
                vec![("original.md", entry(2, 9))],
                vec!["original.md"],
                vec![],
            ),
        ];
        let map = |rows: Vec<(&str, Metadata)>| {
            rows.into_iter()
                .map(|(path, info)| (path.to_owned(), info))
                .collect()
        };
        for (case, before, after, live, paused) in snapshots {
            let before = map(before);
            let after = map(after);
            assert_eq!(changes(&before, &after, None), live, "{case}");
            assert_eq!(
                changes(&before, &after, Some(&HashSet::new())),
                paused,
                "{case}"
            );
        }
    }
}
