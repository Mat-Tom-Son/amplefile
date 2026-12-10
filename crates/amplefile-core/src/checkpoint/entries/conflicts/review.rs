//! Read-only transfer review, including folder summaries and the token checked at execution.

use super::super::{transfer::Endpoint, *};
use super::{ConflictItemSummary, TransferConflict, TransferReview, archive, pins::*};
use crate::portable::directory_identity as dir_pin;
use std::collections::BTreeSet;

fn quick_bytes(dir: &OwnedFd, n: &CStr, budget: &mut usize, depth: usize) -> Option<u64> {
    if *budget == 0 || depth > 128 {
        return None;
    }
    *budget -= 1;
    let pin = Pin::get(dir, n).ok()?;
    match pin.kind() {
        "file" => Some(pin.len.max(0) as u64),
        "folder" => {
            let d = directory(dir, n).ok()?;
            let mut sum = 0u64;
            for x in fs::Dir::read_from(&d).ok()? {
                let x = x.ok()?;
                let child = x.file_name();
                if !matches!(child.to_bytes(), b"." | b"..") {
                    sum = sum.saturating_add(quick_bytes(&d, child, budget, depth + 1)?);
                }
            }
            Some(sum)
        }
        _ => Some(0),
    }
}
pub(super) fn summary(dir: &OwnedFd, n: &CStr, pin: Pin) -> ConflictItemSummary {
    let size = match pin.kind() {
        "file" => Some(pin.len.max(0) as u64),
        "folder" => quick_bytes(dir, n, &mut 10_000, 0),
        _ => None,
    };
    let modified_at = DateTime::<Utc>::from_timestamp(pin.mtime, pin.mtime_ns as u32)
        .map(|d| d.to_rfc3339_opts(SecondsFormat::Millis, true))
        .unwrap_or_default();
    ConflictItemSummary {
        kind: pin.kind(),
        size_bytes: size,
        modified_at,
    }
}
fn inside(
    left: &OwnedFd,
    right: &OwnedFd,
    hash: &mut Sha256,
    budget: &mut usize,
    depth: usize,
) -> Option<usize> {
    if depth > 128 {
        return None;
    }
    let mut total = 0;
    for text in bounded_names(left, *budget).ok()? {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        if path_reserved(Path::new(&text)) {
            continue;
        }
        let n = name(&text).ok()?;
        let a = Pin::get(left, &n).ok()?;
        let b = child_pin(right, &n).ok()?;
        hash.update(n.as_bytes_with_nul());
        hash.update(serde_json::to_vec(&(a, b)).ok()?);
        if let Some(b) = b {
            if a.kind() == "folder" && b.kind() == "folder" {
                total += inside(
                    &directory(left, &n).ok()?,
                    &directory(right, &n).ok()?,
                    hash,
                    budget,
                    depth + 1,
                )?;
            } else {
                total += 1;
            }
        }
    }
    Some(total)
}
pub fn review_transfer(
    state: &Path,
    sources: &[PathBuf],
    destination: &Path,
    cut: bool,
) -> crate::CoreResult<TransferReview> {
    if sources.is_empty() || sources.len() > 5_000 {
        return Err(invalid("Choose items to copy or move.").into());
    }
    let lease = root_dir(state)?;
    fs::flock(&lease, FlockOperation::LockShared)?;
    let reg = Registry::load(state)?;
    let dest = destination.canonicalize()?;
    let target = crate::portable::root_dir_no_link(&dest)?;
    let st = fs::fstat(&target)?;
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&(
        sources,
        destination,
        &dest,
        cut,
        crate::portable::device(&st),
        st.st_ino,
    ))?);
    let mut conflicts = Vec::new();
    let mut folders = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for path in sources {
        let src = Endpoint::new(state, &reg, path, cut)?;
        src.check()?;
        let pin = Pin::get(&src.dir, &src.name)?;
        if pin.kind() == "folder" && dest.starts_with(&src.path) {
            return Err(invalid("Choose a destination outside the source.").into());
        }
        if !seen.insert(src.path.clone()) {
            return Err(invalid("Select each source only once.").into());
        }
        let file = src.name.to_str().map_err(io::Error::other)?;
        let written = destination.join(file);
        let to = Endpoint::new(state, &reg, &written, false);
        // A registered root may be an existing collision; its contents can never be replaced.
        let owned_root = reg.folders().iter().any(|f| f.root == dest.join(file));
        if !owned_root {
            to?.check()?
        }
        let dest_owner = reg.context(&dest);
        let src_id = src.scope.as_ref().map(|s| s.id.as_str());
        if let Some(f) = dest_owner {
            folders.insert(f.id.clone());
        }
        if cut && let Some(id) = src_id {
            folders.insert(id.into());
        }
        let existing = child_pin(&target, &src.name)?;
        hash.update(serde_json::to_vec(&(
            pin,
            dir_pin(&src.dir)?,
            existing,
            src_id,
            dest_owner.map(|f| &f.id),
        ))?);
        if src.path.parent() == Some(&dest) {
            continue;
        }
        if let Some(other) = existing
            && !pin.same(other)
        {
            let can_merge = !owned_root
                && !archive::package(file)
                && pin.kind() == "folder"
                && other.kind() == "folder";
            let clashes = if can_merge {
                inside(
                    &directory(&src.dir, &src.name)?,
                    &directory(&target, &src.name)?,
                    &mut hash,
                    &mut 10_000,
                    0,
                )
            } else {
                None
            };
            conflicts.push(TransferConflict {
                key: path_text(path)?.into(),
                name: file.into(),
                source: summary(&src.dir, &src.name, pin),
                existing: summary(&target, &src.name, other),
                can_merge,
                inside_clashes: clashes,
            });
        }
    }
    for path in &seen {
        if path
            .ancestors()
            .skip(1)
            .any(|ancestor| seen.contains(ancestor))
        {
            return Err(invalid("Select a folder or its contents, not both.").into());
        }
    }
    Ok(TransferReview {
        token: format!("{:x}", hash.finalize()),
        conflicts,
        affected_folders: folders.into_iter().collect(),
        sources: sources.into(),
        destination: destination.into(),
        cut,
    })
}
