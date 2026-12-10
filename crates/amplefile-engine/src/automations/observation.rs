//! Compare a successful observer scan before deciding whether it can fire.
//! The same comparison establishes the baseline before the first run step.
use super::{Automations, Snapshot, State, Watch, automation_watch, now, saved_snapshot};
use serde_json::Value;
use std::{
    io,
    path::Path,
    sync::{Arc, MutexGuard},
};

impl Watch {
    pub(super) fn refresh(
        &mut self,
        root: &Path,
        id: &str,
        trigger: &Value,
        scan: io::Result<Snapshot>,
        ms: u64,
    ) -> crate::EngineResult<()> {
        let saved = saved_snapshot::Saved::new(root, id, trigger)?;
        let keep = trigger["ifMissed"] == "run";
        let current = match scan {
            Ok(current) => current,
            Err(error) => {
                self.begin_gap("unavailable", keep);
                self.error = Some(error.to_string());
                return Err(error.into());
            }
        };
        self.observation_revision = Arc::default();
        let gap = self.gap.take();
        let first = self.baseline.is_none();
        let restored = keep && first && saved.load(self);
        let changed_baseline = self.baseline.as_ref() != Some(&current);
        let before_pending = self.pending.len();
        if let Some(previous) = self.baseline.as_ref() {
            let changes = automation_watch::changes(
                previous,
                &current,
                self.working.then_some(&self.vacated),
            )
            .into_iter()
            .filter(|path| {
                current
                    .get(path)
                    .is_some_and(|item| !self.suppressed.contains(&item.file_id()))
            })
            .collect::<Vec<_>>();
            if !changes.is_empty() && !self.followup {
                if keep && self.owed_catchup.is_none() {
                    self.owed_catchup = gap.or(restored.then_some("closed")).map(str::to_owned);
                }
                self.owed_followup |= self.working;
                self.pending.extend(changes);
                self.due = ms + trigger["debounceSeconds"].as_u64().unwrap_or(1) * 1000;
            }
        }
        self.pending.retain(|path| current.contains_key(path));
        if self.pending.is_empty() {
            self.owed_catchup = None;
            self.owed_followup = false;
        }
        self.working = false;
        self.followup = false;
        self.suppressed.clear();
        self.vacated.clear();
        self.baseline = Some(current);
        self.error = None;
        self.last_observed = Some(ms);
        if keep
            && (first || changed_baseline || before_pending != self.pending.len() || saved.dirty())
        {
            saved.save(self, ms)?;
        }
        Ok(())
    }
}

impl Automations {
    pub(super) fn take_first_looks<'a>(
        &'a self,
        mut state: MutexGuard<'a, State>,
    ) -> MutexGuard<'a, State> {
        while state.active.is_empty() && !state.suspended && !state.quitting {
            let epoch = state.watch_epoch;
            let plans: Vec<_> = state.file["automations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    let declaration = &row["declaration"];
                    let trigger = &declaration["trigger"];
                    if row["health"] != "enabled" || trigger["kind"] != "files-changed" {
                        return None;
                    }
                    let id = declaration["id"].as_str()?;
                    let folder = trigger["connectedFolder"].as_str()?;
                    let watch = state.watch.get(id);
                    if state.removing.contains(folder)
                        || watch
                            .is_some_and(|w| w.baseline.is_some() && !w.working && w.gap.is_none())
                    {
                        return None;
                    }
                    Some((
                        id.to_owned(),
                        folder.to_owned(),
                        trigger.clone(),
                        watch.map(|w| w.observation_revision.clone()),
                    ))
                })
                .collect();
            if plans.is_empty() {
                break;
            }
            drop(state);
            let scans: Vec<_> = plans
                .into_iter()
                .map(|(id, folder, trigger, revision)| {
                    let scan = self.folder(&folder).and_then(|folder| {
                        automation_watch::snapshot(&self.inner.root, &folder, &trigger["watch"])
                    });
                    (id, trigger, scan, revision)
                })
                .collect();
            self.observe_resume(super::suspend_offset());
            state = crate::lock(&self.inner.state);
            if state.watch_epoch != epoch {
                continue;
            }
            for (id, trigger, scan, revision) in scans {
                let current = state
                    .watch
                    .get(&id)
                    .map(|watch| &watch.observation_revision);
                let same_revision = match (current, revision.as_ref()) {
                    (Some(current), Some(planned)) => Arc::ptr_eq(current, planned),
                    (None, None) => true,
                    _ => false,
                };
                if !same_revision {
                    continue; // A concurrent observation already updated this watch.
                }
                let watch = state.watch.entry(id.clone()).or_default();
                if let Err(error) = watch.refresh(
                    &self.inner.root,
                    &id,
                    &trigger,
                    scan.map_err(std::io::Error::from),
                    now(),
                ) {
                    eprintln!(
                        "AmpleFile could not observe the Automation folder before a run: {error}"
                    );
                }
            }
            break;
        }
        state
    }
}
