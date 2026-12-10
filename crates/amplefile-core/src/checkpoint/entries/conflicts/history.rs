//! History capture for original departures and published arrivals, including inverse moves.

use super::super::{transfer::Endpoint, *};
use super::{
    ConflictChoice, TransferAnswer,
    plan::{Placement, Planner, Unit},
    staging::Staged,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn capture_departures<'a>(
    state: &Path,
    reg: &Registry,
    units: impl IntoIterator<Item = &'a Unit>,
    answer: &mut TransferAnswer,
) -> crate::CoreResult<()> {
    let mut leaving: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for unit in units {
        let source = Endpoint::new(state, reg, &unit.source, true)?;
        let target = Endpoint::new(state, reg, &unit.target, unit.existing.is_some())?;
        if let Some(scope) = &source.scope
            && target.scope.as_ref().is_none_or(|f| f.id != scope.id)
        {
            let rel = scope.physical_relative(&source.path)?;
            leaving
                .entry(scope.id.clone())
                .or_default()
                .push(relative(rel)?.into());
        }
    }
    for (id, roots) in leaving {
        let scope = Scope::new(state, reg.select(&id)?, true)?;
        let history = scope.write_history()?;
        fs::flock(&history, FlockOperation::LockExclusive)?;
        let mut capture = Capture::default();
        for path in &roots {
            super::super::super::restore::targeted(&scope, &history, path, &mut capture)?;
        }
        let cp = persist(
            &scope,
            &history,
            capture,
            Plan {
                kind: "targeted",
                reason: "pre_move",
                label: Some("Before moving items out"),
                roots,
                delete: vec![],
                moves: vec![],
            },
        )?;
        answer
            .restore_points
            .push(json!({"connectedFolderId":id,"checkpointId":cp.checkpoint.checkpoint_id}));
    }
    Ok(())
}
pub(super) struct Arrival {
    source: PathBuf,
    owner: Option<String>,
    landed: PathBuf,
    moved: bool,
}
impl Arrival {
    pub(super) fn from_unit(unit: &Unit, landed: &Path, moved: bool) -> Self {
        Self {
            source: unit.physical_source.clone(),
            owner: unit.source_owner.clone(),
            landed: landed.into(),
            moved,
        }
    }
}
pub(super) fn staged_arrivals(staged: &[Staged]) -> Vec<Arrival> {
    staged
        .iter()
        .filter_map(|s| {
            Some(Arrival::from_unit(
                &s.unit,
                s.landed.as_ref()?,
                s.released || s.moved.as_ref().is_some_and(|m| m.original_removed),
            ))
        })
        .collect()
}
pub(super) fn finish_arrivals(
    state: &Path,
    reg: &Registry,
    arrivals: &[Arrival],
    answer: &mut TransferAnswer,
) {
    let result = (|| -> io::Result<()> {
        let mut affected: BTreeMap<String, (Vec<String>, Vec<Value>)> = BTreeMap::new();
        for item in arrivals {
            let landed = &item.landed;
            let Some(owner) = reg.context(
                landed
                    .parent()
                    .ok_or_else(|| invalid("Invalid published item parent."))?,
            ) else {
                continue;
            };
            let to = relative(owner.relative_path(landed)?)?;
            let (delete, moves) = affected.entry(owner.id.clone()).or_default();
            if item.moved && item.owner.as_deref() == Some(&owner.id) {
                let path = owner.relative_path(&item.source)?;
                moves.push(json!({"fromPath":to,"toPath":relative(path)?}));
            } else {
                delete.push(to.into());
            }
        }
        for (id, (delete, moves)) in affected {
            let scope = Scope::new(state, reg.select(&id)?, true)?;
            let history = scope.write_history()?;
            fs::flock(&history, FlockOperation::LockExclusive)?;
            let (reason, label) = match answer.mode.as_str() {
                "move" => ("pre_move", "Before moving items"),
                "extract" => ("pre_extract", "Before extracting an archive"),
                "compress" => ("pre_compress", "Before compressing items"),
                _ => ("pre_copy", "Before copying items"),
            };
            let cp = persist(
                &scope,
                &history,
                Capture::default(),
                Plan {
                    kind: "targeted",
                    reason,
                    label: Some(label),
                    roots: vec![],
                    delete,
                    moves,
                },
            )?;
            answer
                .restore_points
                .push(json!({"connectedFolderId":id,"checkpointId":cp.checkpoint.checkpoint_id}));
        }
        Ok(())
    })();
    if let Err(e) = result {
        answer.partial = true;
        answer.failed.get_or_insert_with(||json!({
            "error": format!("The transfer landed, but its History record could not be saved: {e}")
        }));
    }
}
/// A file-window inverse has one exact destination. Keep the same departure
/// and arrival History as a forward transfer, including cross-volume moves.
pub fn move_back(
    state: &Path,
    source: &Path,
    target: &Path,
    identity: (u64, u64),
) -> crate::CoreResult<MovedPath> {
    let reg = Registry::load(state)?;
    if reg.context(source).is_none() && reg.context(target).is_none() {
        return move_path(state, source, target, identity.0, identity.1);
    }
    let mut planner = Planner {
        state,
        registry: &reg,
        cut: source.parent() != target.parent(),
        plan: Placement::default(),
    };
    planner.item(
        source,
        target,
        ConflictChoice::Skip,
        ConflictChoice::Skip,
        false,
        0,
    )?;
    let u = planner
        .plan
        .units
        .pop()
        .ok_or_else(|| invalid("The original location is occupied."))?;
    if u.target != target
        || u.existing.is_some()
        || (u.source_pin.device, u.source_pin.inode) != identity
    {
        return Err(invalid("The moved item or its destination changed.").into());
    }
    let mut answer = TransferAnswer {
        mode: "move".into(),
        ..Default::default()
    };
    capture_departures(state, &reg, std::slice::from_ref(&u), &mut answer)?;
    let mut moved = move_path(state, source, target, identity.0, identity.1)?;
    let arrival = Arrival::from_unit(&u, &moved.path, moved.original_removed);
    finish_arrivals(state, &reg, &[arrival], &mut answer);
    moved.safety_checkpoint_id = answer
        .restore_points
        .iter()
        .find(|point| {
            point["connectedFolderId"].as_str()
                == u.source_owner.as_deref().or(u.target_owner.as_deref())
        })
        .and_then(|point| point["checkpointId"].as_str())
        .map(str::to_owned);
    if let Some(error) = answer.failed {
        moved.note = Some(format!(
            "The item was placed, but History could not save its restore point. {}",
            error["error"].as_str().unwrap_or("")
        ));
    }
    Ok(moved)
}
