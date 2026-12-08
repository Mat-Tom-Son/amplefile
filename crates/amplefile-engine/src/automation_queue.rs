//! Capacity is shared by Run Now and automatic triggers. A pending admission
//! pins its grant and cause, but holds no folder leases until it can launch.
use super::{Automations, State, record, referenced};
use crate::{invalid, lock};
use serde_json::{Value, json};

pub(super) struct Admission {
    pub(super) run: String,
    pub(super) automation: String,
    cause: Value,
    digest: Value,
    grant: Value,
    title: Value,
    pub(super) folders: Vec<String>,
}

fn grant(row: &Value) -> &Value {
    row["grants"]
        .as_array()
        .and_then(|grants| grants.last())
        .unwrap_or(&Value::Null)
}

impl Admission {
    pub(super) fn new(run: String, automation: &str, cause: Value, row: &Value) -> Self {
        Self {
            run,
            automation: automation.into(),
            cause,
            digest: row["digest"].clone(),
            grant: grant(row).clone(),
            title: row["declaration"]["title"].clone(),
            folders: referenced(&row["declaration"])
                .into_iter()
                .map(str::to_owned)
                .collect(),
        }
    }

    pub(super) fn receipt(&self, outcome: &str) -> Value {
        json!({
            "scope": "run",
            "outcome": outcome,
            "automationId": self.automation,
            "runId": self.run,
            "digest": self.digest,
            "cause": self.cause,
            "title": self.title,
        })
    }

    fn holds(&self, row: &Value) -> bool {
        row["health"] == "enabled" && row["digest"] == self.digest && *grant(row) == self.grant
    }
}

impl Automations {
    pub(super) fn pending_or_active(state: &State, id: &str) -> bool {
        state.active.values().any(|run| run.automation == id)
            || state.queued.iter().any(|run| run.automation == id)
    }

    pub(super) fn drain_queue(&self) {
        loop {
            let mut state = lock(&self.inner.state);
            if !self.can_drain(&state) {
                return;
            }
            // The first look may release the state lock for filesystem I/O.
            // Leave the head in the queue until the lock is held again.
            state = self.take_first_looks(state);
            if !self.can_drain(&state) {
                return;
            }
            let Some(admission) = state.queued.pop_front() else {
                return;
            };
            let row = record(&state.file, &admission.automation).and_then(|row| {
                if !admission.holds(row) {
                    return Err(invalid("This automation's enablement was revoked before the run could start."));
                }
                self.exact(row)?;
                self.preflight_models(&row["declaration"])?;
                Ok(row.clone())
            });
            match row {
                Ok(row) => {
                    if let Err(error) = self.launch_locked(
                        state, admission.run.clone(), &admission.automation, admission.cause.clone(), row,
                    ) {
                        // A durable accepted row owns any incomplete cadence
                        // write. Leave that interruption for startup recovery.
                        if self.run_status(&admission.run).is_ok_and(|r| r["outcome"] == "queued") {
                            self.skip_queued(admission, &error.to_string());
                        }
                    }
                }
                Err(error) => {
                    self.skip_queued(admission, &error.to_string());
                }
            }
        }
    }

    fn can_drain(&self, state: &State) -> bool {
        !state.quitting && !state.suspended && state.active.len() < self.inner.capacity
            && state.queued.front().is_some_and(|run| {
                !run.folders.iter().any(|id| state.removing.contains(id))
            })
    }

    pub(super) fn cancel_queued(
        &self,
        state: &mut State,
        matches: impl Fn(&Admission) -> bool,
        detail: &str,
    ) {
        let mut queued = std::mem::take(&mut state.queued);
        while let Some(admission) = queued.pop_front() {
            if !matches(&admission) {
                state.queued.push_back(admission);
                continue;
            }
            let skip_slot = (state.suspended || state.quitting)
                && admission.cause["slotAt"].is_string()
                && record(&state.file, &admission.automation).is_ok_and(|row| {
                    let trigger = &row["declaration"]["trigger"];
                    admission.holds(row) && trigger["kind"] == "at" && trigger["ifMissed"] == "skip"
                });
            if skip_slot {
                let result = self.append(admission.receipt("accepted")).and_then(|mut receipt| {
                    receipt["outcome"] = "skipped".into();
                    self.claim_slot(state, &admission.automation, &receipt)
                });
                if let Err(error) = result {
                    eprintln!("AmpleFile could not record a skipped one-time slot: {error}");
                    continue;
                }
            }
            self.skip_queued(admission, detail);
        }
    }

    fn skip_queued(&self, admission: Admission, detail: &str) {
        let mut result = admission.receipt("skipped");
        result["detail"] = detail.into();
        if let Err(error) = self.append(result.clone()) {
            lock(&self.inner.runs).insert(admission.run, result);
            eprintln!("AmpleFile could not journal a skipped Automation: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, Uuid};
    use amplefile_core::{Registry, save_checkpoint};
    use std::{
        collections::HashMap,
        fs::{self, File},
        io,
        thread,
        time::{Duration, Instant},
    };

    fn wait_for(mut ready: impl FnMut() -> io::Result<bool>, message: &str) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready()? {
            assert!(Instant::now() < deadline, "{message}");
            thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    #[test]
    fn scheduled_and_manual_admissions_share_free_slots_and_honor_revocation() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let profile = scratch.path().join("state");
        let source = scratch.path().join("source");
        let destination = scratch.path().join("destination");
        fs::create_dir(&source)?;
        fs::create_dir(&destination)?;
        fs::write(source.join("note.txt"), b"Copy these notes.")?;
        let source = Registry::connect(&profile, &source)?;
        let destination = Registry::connect(&profile, &destination)?;
        let engine = Engine::open_with_programs(&profile, HashMap::new())?;
        let service = Automations::open_with_capacity(&profile, engine, 1)?;
        let running = "automation-queue-running";
        let scheduled = "automation-queue-scheduled";
        let manual = "automation-queue-manual";
        let revoked = "automation-queue-revoked";
        for (id, trigger) in [
            (running, json!({"kind":"manual"})),
            (scheduled, json!({"kind":"interval","intervalMinutes":1})),
            (manual, json!({"kind":"manual"})),
            (revoked, json!({"kind":"manual"})),
        ] {
            let declaration = json!({
                "kind":"amplefile.automation","version":5,"id":id,"createdBy":"human",
                "createdAt":"2025-01-01T00:00:00.000Z","title":id,"trigger":trigger,
                "steps":[{"kind":"files","id":"copy","fromConnectedFolder":source.id,
                    "from":{"kind":"paths","paths":["note.txt"]},
                    "toConnectedFolder":destination.id,"to":id}]
            });
            let pinned = Automations::declaration(declaration.clone())?;
            service.enable(Uuid::new_v4(), "cli", declaration, pinned["digest"].as_str().unwrap())?;
        }

        save_checkpoint(&profile, &destination, None)?;
        let history = fs::read_dir(profile.join("state/connected-folders"))?
            .filter_map(Result::ok)
            .map(|entry| entry.path().join("history"))
            .find(|path| path.is_dir())
            .expect("destination History");
        let history = File::open(history)?;
        history.lock()?;
        service.run(Uuid::new_v4(), "cli", running)?;
        wait_for(|| {
            Ok(service.receipts(Some(running))?.iter().any(|row| {
                row["scope"] == "hop" && row["outcome"] == "accepted"
            }))
        }, "the first Files hop did not start")?;

        let due = super::super::millis(&service.show(scheduled)?["lastScheduledAt"]).unwrap() + 60_000;
        service.tick_at(due)?;
        let key = Uuid::new_v4();
        let waiting = service.run(key, "cli", manual)?;
        let run = waiting["runId"].as_str().unwrap();
        assert_eq!(service.status_view(manual, run)?["run"]["state"], "queued");
        assert_eq!(service.run(key, "cli", manual)?["runId"], run);
        assert_eq!(service.run(Uuid::new_v4(), "cli", manual)?["detail"],
            "Another run of this automation is already pending or active.");
        let dropped = service.run(Uuid::new_v4(), "cli", revoked)?;
        service.disable(Uuid::new_v4(), "cli", revoked)?;
        assert_eq!(service.run_status(dropped["runId"].as_str().unwrap())?["outcome"], "skipped");
        assert!(!destination.root.join(scheduled).exists());
        assert!(service.receipts(Some(manual))?.iter().all(|row| row["scope"] != "hop"));

        history.unlock()?;
        wait_for(|| Ok(service.run_status(run)?["outcome"] == "succeeded"), "queued runs did not drain")?;
        let receipts = service.receipts(None)?;
        let order: Vec<_> = receipts.iter().filter(|row| {
            row["scope"] == "run" && row["outcome"] == "accepted"
        }).map(|row| row["automationId"].as_str().unwrap()).collect();
        assert_eq!(order, [running, scheduled, manual]);
        assert!(receipts.iter().any(|row| row["automationId"] == scheduled
            && row["cause"]["kind"] == "scheduled" && row["cause"]["slotAt"] == super::super::stamp(due)));
        for id in order {
            assert_eq!(fs::read(destination.root.join(id).join("note.txt"))?, b"Copy these notes.");
        }
        assert!(!destination.root.join(revoked).exists());
        service.shutdown();
        Ok(())
    }
}
