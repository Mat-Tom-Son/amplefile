//! An Automation handoff pins a full checkpoint pair in the source folder.
//! Keep the registry lease through use of the object store descriptor.
use super::*;

pub struct CheckpointHandoff {
    pub(super) scope: Scope,
    pub(super) history: OwnedFd,
    pub(super) files: Vec<RecordedFile>,
}

impl CheckpointHandoff {
    pub fn files(&self) -> impl Iterator<Item = (&str, u64)> {
        self.files
            .iter()
            .map(|file| (file.path.as_str(), file.size_bytes))
    }
}

pub fn checkpoint_handoff(
    state: &Path,
    folder: &ConnectedFolder,
    before: &str,
    after: &str,
    matches: impl Fn(&str) -> bool,
) -> crate::CoreResult<CheckpointHandoff> {
    let scope = Scope::new(state, folder, false)?;
    let missing = |id| {
        invalid(&format!(
            "Checkpoint {id} is missing from the source Connected Folder's History, so the created files cannot be resolved."
        ))
    };
    let history = scope.history(false)?.ok_or_else(|| missing(before))?;
    let ledger = checkpoints(&history)?;
    let get = |id| {
        ledger
            .iter()
            .find(|record| record.summary.checkpoint_id == id && record.summary.scope == "full")
            .ok_or_else(|| missing(id))
    };
    let pre = get(before)?;
    let post = get(after)?;
    let restored = restored_during(&ledger, pre, post);
    let eligible = |path: &str| {
        !path_reserved(Path::new(path))
            && !restored
                .iter()
                .any(|root| Path::new(path).starts_with(root))
    };
    for (label, checkpoint) in [("pre-turn", pre), ("post-turn", post)] {
        let mut skipped = checkpoint.skipped_files.iter().filter(|file| {
            // Older captures could record an unreadable directory as an
            // untyped skip, including a lossy spelling for its name.
            let legacy_subtree = file.reason == "unreadable"
                && (file.size_bytes == 0 || file.path.contains(['\\', '\u{fffd}']));
            eligible(&file.path)
                && (file.descendants_omitted.unwrap_or(legacy_subtree) || matches(&file.path))
        });
        if let Some(first) = skipped.next() {
            let count = skipped.count() + 1;
            return Err(invalid(&format!(
                "The {label} checkpoint skipped {count} file(s) matching this handoff (first: {}), so the created files cannot be proven complete. Check that path in History or select the source paths explicitly.",
                first.path
            )).into());
        }
    }
    let prior: std::collections::HashMap<_, _> = pre
        .files
        .iter()
        .map(|file| (file.path.as_str(), &file.hash_sha256))
        .collect();
    let mut files = post
        .files
        .iter()
        .filter(|file| {
            eligible(&file.path)
                && matches(&file.path)
                && prior
                    .get(file.path.as_str())
                    .is_none_or(|old| **old != file.hash_sha256)
        })
        .cloned()
        .collect::<Vec<_>>();
    for file in &files {
        let path = Path::new(&file.path);
        relative(path)?;
        scope.contains(path)?;
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(CheckpointHandoff {
        scope,
        history,
        files,
    })
}
