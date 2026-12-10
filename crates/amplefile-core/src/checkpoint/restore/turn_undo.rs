//! Restore exactly the paths from one observed Worker interval. A later edit,
//! a changed file kind, or either end of a subsequently changed move is kept.
use super::*;

struct Difference {
    added: BTreeSet<String>,
    changed: BTreeSet<String>,
    removed: BTreeSet<String>,
    moved: Vec<(String, String)>,
    no_earlier: BTreeSet<String>,
}
impl Difference {
    fn project(&self) -> Value {
        json!({"added":self.added,"changed":self.changed,"removed":self.removed,
            "moved":self.moved.iter().map(|(from,to)|json!({"fromPath":from,"toPath":to})).collect::<Vec<_>>(),
            "noEarlierVersion":self.no_earlier})
    }
}
fn difference(before: &Checkpoint, after: &Checkpoint, restored: &[&Path]) -> Difference {
    let offline: BTreeMap<_, _> = before
        .skipped_files
        .iter()
        .filter(|f| f.reason == "not_downloaded")
        .map(|f| (f.path.as_str(), f.size_bytes))
        .collect();
    let skipped: Vec<_> = before
        .skipped_files
        .iter()
        .filter(|f| f.reason != "not_downloaded")
        .chain(&after.skipped_files)
        .collect();
    let counted = |p: &str| {
        !restored.iter().any(|root| Path::new(p).starts_with(root))
            && !skipped.iter().any(|f| covers(&f.path, p))
    };
    let prior: BTreeMap<_, _> = before
        .files
        .iter()
        .filter(|f| counted(&f.path))
        .map(|f| (f.path.clone(), f))
        .collect();
    let later: BTreeMap<_, _> = after
        .files
        .iter()
        .filter(|f| counted(&f.path))
        .map(|f| (f.path.clone(), f))
        .collect();
    let mut added: BTreeSet<_> = later
        .keys()
        .filter(|p| !prior.contains_key(*p) && !offline.contains_key(p.as_str()))
        .cloned()
        .collect();
    let mut removed: BTreeSet<_> = prior
        .keys()
        .filter(|p| !later.contains_key(*p))
        .cloned()
        .collect();
    let mut changed: BTreeSet<_> = later
        .iter()
        .filter(|(p, f)| {
            prior
                .get(*p)
                .is_some_and(|b| b.hash_sha256 != f.hash_sha256)
        })
        .map(|(p, _)| p.clone())
        .collect();
    let mut arrivals = BTreeMap::<&str, Vec<&str>>::new();
    for p in &added {
        arrivals.entry(&later[p].hash_sha256).or_default().push(p);
    }
    let mut departures = BTreeMap::<&str, Vec<&str>>::new();
    for p in &removed {
        departures.entry(&prior[p].hash_sha256).or_default().push(p);
    }
    let mut moved: Vec<(String, String)> = departures
        .into_iter()
        .filter_map(
            |(hash, from)| match (from.as_slice(), arrivals.get(hash)?.as_slice()) {
                ([from], [to]) => Some((from.to_string(), to.to_string())),
                _ => None,
            },
        )
        .collect();
    moved.sort_by(|a, b| a.1.cmp(&b.1));
    for (from, to) in &moved {
        removed.remove(from);
        added.remove(to);
    }
    let mut no_earlier = BTreeSet::new();
    let mut missing_sizes = BTreeSet::new();
    for (p, size) in offline.into_iter().filter(|(p, _)| counted(p)) {
        if let Some(f) = later.get(p) {
            let times = (
                DateTime::parse_from_rfc3339(&f.modified_at),
                DateTime::parse_from_rfc3339(&before.summary.created_at),
            );
            if size != f.size_bytes || !matches!(times,(Ok(m),Ok(b)) if m < b) {
                changed.insert(p.into());
                no_earlier.insert(p.into());
            }
        } else {
            missing_sizes.insert(size);
            removed.insert(p.into());
            no_earlier.insert(p.into());
        }
    }
    no_earlier.extend(
        added
            .iter()
            .filter(|p| missing_sizes.contains(&later[*p].size_bytes))
            .cloned(),
    );
    Difference {
        added,
        changed,
        removed,
        moved,
        no_earlier,
    }
}
fn pair(
    history: &OwnedFd,
    before: &str,
    after: &str,
) -> crate::CoreResult<(Checkpoint, Checkpoint, Difference)> {
    let mut rows = checkpoints(history)?;
    let mut take = |id: &str| -> io::Result<_> {
        let index = rows
            .iter()
            .position(|r| r.summary.checkpoint_id == id && r.summary.scope == "full")
            .ok_or_else(|| invalid("Missing full Worker checkpoint."))?;
        Ok(rows.swap_remove(index))
    };
    let same = before == after;
    let before = take(before)?;
    let after = if same { before.clone() } else { take(after)? };
    let changes = difference(&before, &after, &restored_during(&rows, &before, &after));
    Ok((before, after, changes))
}
pub fn worker_changes(
    state: &Path,
    folder: &ConnectedFolder,
    before: &str,
    after: &str,
) -> crate::CoreResult<Value> {
    let scope = Scope::new(state, folder, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    fs::flock(&history, FlockOperation::LockShared)?;
    let (_, _, changes) = pair(&history, before, after)?;
    Ok(changes.project())
}
pub fn undo_worker_changes(
    state: &Path,
    folder: &ConnectedFolder,
    before: &str,
    after: &str,
) -> crate::CoreResult<Value> {
    let scope = Scope::new(state, folder, false)?;
    let history = scope
        .history(false)?
        .ok_or_else(|| invalid("No History."))?;
    fs::flock(&history, FlockOperation::LockExclusive)?;
    let (mut before, after, changes) = pair(&history, before, after)?;
    let later: BTreeMap<_, _> = after
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.hash_sha256.as_str()))
        .collect();
    let mut kept = BTreeSet::new();
    let mut expected = BTreeMap::new();
    let move_paths = changes.moved.iter().flat_map(|(a, b)| [a, b]);
    for p in changes
        .added
        .iter()
        .chain(&changes.changed)
        .chain(&changes.removed)
        .chain(move_paths)
    {
        if changes.no_earlier.contains(p) {
            continue;
        }
        check_ownership(&scope, p, true)?;
        let kind = file_kind(&scope, Path::new(p))?;
        let hash = later.get(p.as_str()).copied();
        let matches = match (hash, kind) {
            (None, None) => true,
            (Some(h), Some(DiskType::RegularFile)) => {
                let (dir, name) = scope.parent(Path::new(p))?;
                sha(&mut file_at(&dir, &name)?)? == h
            }
            _ => false,
        };
        if matches {
            expected.insert(p.clone(), hash.map(str::to_owned));
        } else {
            kept.insert(p.clone());
        }
    }
    for (from, to) in &changes.moved {
        if !expected.contains_key(from) || !expected.contains_key(to) {
            for p in [from, to] {
                expected.remove(p);
                kept.insert(p.clone());
            }
        }
    }
    if expected.is_empty() {
        if !kept.is_empty() {
            let paths = kept.into_iter().collect::<Vec<_>>().join(", ");
            return Err(invalid(&format!(
                "Everything the Worker changed has changed again since, so nothing was undone: {paths}."
            )).into());
        }
        if !changes.no_earlier.is_empty() {
            let paths = changes
                .no_earlier
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ");
            return Err(invalid(&format!(
                "History holds no earlier version of what the Worker changed, because it was online-only when the turn began, so nothing was undone: {paths}."
            )).into());
        }
        return Err(invalid("The Worker's turn changed nothing to undo.").into());
    }
    let directories: BTreeSet<_> = before.directories.iter().cloned().collect();
    before.files.retain(|f| expected.contains_key(&f.path));
    let restore: BTreeSet<_> = before.files.iter().map(|f| f.path.as_str()).collect();
    before.delete_on_restore = expected
        .keys()
        .filter(|p| !restore.contains(p.as_str()))
        .cloned()
        .collect();
    before.directories.clear();
    before.capture_roots.clear();
    before.moves_on_restore.clear();
    before.summary.scope = "targeted".into();
    let restored = apply_checkpoint(state, &scope, &history, &before, Some(&expected), None)?;
    let mut empty: Vec<_> = after
        .directories
        .iter()
        .filter(|d| !directories.contains(*d) && expected.keys().any(|p| covers(d, p)))
        .collect();
    empty.sort_by_key(|d| std::cmp::Reverse(Path::new(d).components().count()));
    for d in empty {
        if check_ownership(&scope, d, true).is_ok()
            && let Ok((dir, name)) = scope.parent(Path::new(d))
        {
            let _ = fs::unlinkat(&dir, name.as_str(), AtFlags::REMOVEDIR);
        }
    }
    Ok(json!({
        "safetyCheckpointId": restored.safety_checkpoint_id,
        "undone": expected.keys().collect::<Vec<_>>(),
        "kept": kept,
        "noEarlierVersion": changes.no_earlier
    }))
}
