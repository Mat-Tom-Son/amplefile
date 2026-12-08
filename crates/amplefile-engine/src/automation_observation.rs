//! Compare a successful observer scan before deciding whether it can fire.
//! The same comparison establishes the baseline before the first run step.
use super::{Automations, Snapshot, State, Watch, automation_watch, now, saved_snapshot};
use serde_json::Value;
use std::{io, path::Path};

impl Watch {
    pub(super) fn refresh(
        &mut self,
        root: &Path,
        id: &str,
        trigger: &Value,
        scan: io::Result<Snapshot>,
        ms: u64,
    ) -> io::Result<()> {
        let saved = saved_snapshot::Saved::new(root, id, trigger)?;
        let keep = trigger["ifMissed"] == "run";
        let current = match scan {
            Ok(current) => current,
            Err(error) => {
                self.begin_gap("unavailable", keep);
                self.error = Some(error.to_string());
                return Err(error);
            }
        };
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
    pub(super) fn take_first_looks(&self, state: &mut State) {
        let State { file, watch, .. } = state;
        for row in file["automations"].as_array().into_iter().flatten() {
            let declaration = &row["declaration"];
            let trigger = &declaration["trigger"];
            if row["health"] != "enabled" || trigger["kind"] != "files-changed" {
                continue;
            }
            let (Some(id), Some(folder)) = (
                declaration["id"].as_str(),
                trigger["connectedFolder"].as_str(),
            ) else {
                continue;
            };
            let w = watch.entry(id.to_owned()).or_default();
            if w.baseline.is_some() && !w.working && w.gap.is_none() {
                continue;
            }
            let scan = self.folder(folder).and_then(|folder| {
                automation_watch::snapshot(&self.inner.root, &folder, &trigger["watch"])
            });
            if let Err(error) = w.refresh(&self.inner.root, id, trigger, scan, now()) {
                eprintln!(
                    "AmpleFile could not observe the Automation folder before a run: {error}"
                );
            }
        }
    }
}
