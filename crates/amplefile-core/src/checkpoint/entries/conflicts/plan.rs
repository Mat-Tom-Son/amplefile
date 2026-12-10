//! Conflict policy and no-clobber placement planning for transfers and archives.

use super::super::{transfer::Endpoint, *};
use super::archive;
use super::{ConflictChoice, ConflictPolicy, DepartureJournal, TransferReview, pins::*};
use crate::portable::directory_identity as dir_pin;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
pub(super) struct Unit {
    pub(super) source: PathBuf,
    pub(super) physical_source: PathBuf,
    pub(super) source_owner: Option<String>,
    pub(super) target_owner: Option<String>,
    pub(super) same_mount: bool,
    pub(super) target: PathBuf,
    pub(super) source_pin: Pin,
    pub(super) source_parent: (u64, u64),
    pub(super) target_parent: (u64, u64),
    pub(super) existing: Option<Pin>,
    pub(super) target_tree: Option<Vec<u8>>,
}
impl Unit {
    pub(super) fn crosses_places(&self) -> bool {
        self.source_owner != self.target_owner
    }

    pub(super) fn begin_departure(
        &self,
        journal: &mut Option<&mut dyn DepartureJournal>,
    ) -> crate::CoreResult<Option<String>> {
        if let Some(journal) = journal.as_deref_mut()
            && self.crosses_places()
        {
            return journal
                .begin(
                    &self.source,
                    self.source_owner.as_deref(),
                    self.target_owner.as_deref(),
                )
                .map(Some)
                .map_err(Into::into);
        }
        Ok(None)
    }

    pub(super) fn departure_data(&self) -> Value {
        json!({
            "connectedFolderId": self.source_owner.as_ref().or(self.target_owner.as_ref()),
            "path": self.source,
        })
    }

    pub(super) fn release_after_copy(&self) -> bool {
        !self.same_mount && self.source_owner.is_some() && self.source_owner != self.target_owner
    }
}
#[derive(Default)]
pub(super) struct Placement {
    pub(super) units: Vec<Unit>,
    pub(super) merged: Vec<(PathBuf, PathBuf, Pin)>,
    pub(super) skipped: Vec<Value>,
    reserved: BTreeMap<PathBuf, HashSet<String>>,
    count: usize,
}
pub(super) struct Planner<'a> {
    pub(super) registry: &'a Registry,
    pub(super) state: &'a Path,
    pub(super) cut: bool,
    pub(super) plan: Placement,
}
impl Planner<'_> {
    pub(super) fn item(
        &mut self,
        source: &Path,
        target: &Path,
        choice: ConflictChoice,
        inside: ConflictChoice,
        own: bool,
        depth: usize,
    ) -> crate::CoreResult<()> {
        self.plan.count += 1;
        if depth > 128 || self.plan.count > 200_000 {
            return Err(invalid("The transfer exceeds the folder walk limit.").into());
        }
        let src = Endpoint::new(self.state, self.registry, source, self.cut)?;
        src.check()?;
        let pin = Pin::get(&src.dir, &src.name)?;
        let parent = target
            .parent()
            .ok_or_else(|| invalid("Choose a target folder."))?;
        let to_dir = crate::portable::root_dir_no_link(&parent.canonicalize()?)?;
        let base = target
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid("Invalid destination name."))?;
        let n = name(base)?;
        let (existing, mut action) = (child_pin(&to_dir, &n)?, choice);
        let same = existing.is_some_and(|p| p.same(pin));
        let key = parent.canonicalize()?;
        let beside = src.path.parent() == Some(&key);
        if self.cut && beside {
            self.plan
                .skipped
                .push(json!({"path":source,"reason":"already-there"}));
            return Ok(());
        }
        if same || beside || src.path.starts_with(key.join(base)) {
            action = ConflictChoice::KeepBoth
        }
        let protected = self
            .registry
            .folders()
            .iter()
            .any(|f| f.occupies(&key.join(base), true));
        if protected && action != ConflictChoice::Skip {
            action = ConflictChoice::KeepBoth;
        }
        if let Some(old) = existing {
            if action == ConflictChoice::Skip {
                self.plan
                    .skipped
                    .push(json!({"path":source,"reason":"chosen"}));
                return Ok(());
            }
            if action == ConflictChoice::Merge
                && !archive::package(base)
                && pin.kind() == "folder"
                && old.kind() == "folder"
            {
                let dest = Endpoint::new(self.state, self.registry, target, true)?;
                dest.check()?;
                let a = directory(&src.dir, &src.name)?;
                let d = directory(&dest.dir, &dest.name)?;
                self.plan.merged.push((source.into(), target.into(), pin));
                for text in names(&a)? {
                    if path_reserved(Path::new(&text)) {
                        if self.cut {
                            self.plan
                                .skipped
                                .push(json!({"path":source.join(text),"reason":"identity"}));
                        }
                        continue;
                    }
                    let child = name(&text)?;
                    let nested = Pin::get(&a, &child)?.kind() == "folder"
                        && child_pin(&d, &child)?.is_some_and(|p| p.kind() == "folder");
                    self.item(
                        &source.join(&text),
                        &target.join(&text),
                        if nested {
                            ConflictChoice::Merge
                        } else {
                            inside
                        },
                        inside,
                        false,
                        depth + 1,
                    )?;
                }
                return Ok(());
            }
            if action == ConflictChoice::Merge
                || (old.kind() == "folder") != (pin.kind() == "folder") && !own
            {
                action = ConflictChoice::KeepBoth
            }
        }
        let reserved = self.plan.reserved.entry(key.clone()).or_default();
        let replacing =
            existing.is_some() && action == ConflictChoice::Replace && !reserved.contains(base);
        let actual = if replacing {
            base.to_owned()
        } else {
            fresh_name(&to_dir, reserved, base)?
        };
        reserved.insert(actual.clone());
        let dest = parent.join(&actual);
        let target = Endpoint::new(self.state, self.registry, &dest, replacing)?;
        target.check()?;
        self.plan.units.push(Unit {
            source: source.into(),
            physical_source: src.path.clone(),
            source_owner: src.scope.as_ref().map(|s| s.id.clone()),
            target_owner: target.scope.as_ref().map(|s| s.id.clone()),
            same_mount: crate::portable::same_mount(&src.dir, &to_dir)?,
            target: dest,
            source_pin: pin,
            source_parent: dir_pin(&src.dir)?,
            target_parent: dir_pin(&to_dir)?,
            target_tree: if replacing {
                Some(fingerprint(&to_dir, &n)?)
            } else {
                None
            },
            existing: if replacing { existing } else { None },
        });
        Ok(())
    }
}
pub(super) fn plan_transfer(
    state: &Path,
    reg: &Registry,
    live: &TransferReview,
    policy: &ConflictPolicy,
) -> crate::CoreResult<(Placement, bool)> {
    let mut origins = BTreeSet::new();
    for p in &live.sources {
        let parent = p
            .parent()
            .ok_or_else(|| invalid("Choose a source."))?
            .canonicalize()?;
        origins.insert(reg.context(&parent).map(|f| f.id.clone()));
    }
    let cut = live.cut && origins.len() <= 1;
    let mut planner = Planner {
        registry: reg,
        state,
        cut,
        plan: Placement::default(),
    };
    for source in &live.sources {
        let key = path_text(source)?;
        let own = policy.items.get(key);
        let choice = own.or(policy.apply.as_ref()).copied().unwrap_or_default();
        let inside = policy
            .inside_items
            .get(key)
            .copied()
            .or(policy.inside)
            .map(ConflictChoice::from)
            .unwrap_or_else(|| match policy.apply {
                Some(ConflictChoice::Replace) => ConflictChoice::Replace,
                Some(ConflictChoice::Skip) => ConflictChoice::Skip,
                _ => ConflictChoice::KeepBoth,
            });
        planner.item(
            source,
            &live.destination.join(
                source
                    .file_name()
                    .ok_or_else(|| invalid("Invalid transfer source filename."))?,
            ),
            choice,
            inside,
            own.is_some(),
            0,
        )?;
    }
    Ok((planner.plan, cut))
}
/// Includes only scopes with an original to release or a prior occupant to replace.
pub fn transfer_settled_folders(
    state: &Path,
    review: &TransferReview,
    policy: &ConflictPolicy,
) -> crate::CoreResult<Vec<String>> {
    let reg = Registry::load(state)?;
    let (plan, cut) = plan_transfer(state, &reg, review, policy)?;
    let mut ids = BTreeSet::new();
    for unit in plan.units {
        if cut && unit.source_owner != unit.target_owner {
            ids.extend(unit.source_owner);
        }
        if unit.existing.is_some() {
            ids.extend(unit.target_owner);
        }
    }
    if cut {
        for (src, dst, _) in plan.merged {
            let source = Endpoint::new(state, &reg, &src, true)?;
            let target = Endpoint::new(state, &reg, &dst, true)?;
            let source_owner = source.scope.as_ref().map(|f| &f.id);
            if source_owner != target.scope.as_ref().map(|f| &f.id) {
                ids.extend(source_owner.cloned());
            }
        }
    }
    Ok(ids.into_iter().collect())
}
