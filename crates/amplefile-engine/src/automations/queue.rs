//! Capacity is shared by Run Now and automatic triggers. A pending admission
//! pins its grant and cause, but holds no folder leases until it can launch.
use super::{Automations, State, record, referenced};
use crate::{Uuid, invalid, lock};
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
    pub(super) fn record_scheduled_overlap(
        &self,
        state: &mut State,
        row: &Value,
        key: Uuid,
        cause: Value,
        one_time: bool,
    ) -> std::io::Result<()> {
        let id = super::field(&row["declaration"], "id")?;
        let run = format!("run-{key}");
        let detail = "Another run of this automation is already pending or active.";
        let mut receipt = json!({
            "scope":"run","runId":run,"automationId":id,"cause":cause,
            "digest":row["digest"],"title":row["declaration"]["title"],
            "outcome":"accepted",
        });
        if let Some(existing) = self.run_record(&run)? {
            if one_time || existing["outcome"] != "accepted" {
                return Ok(());
            }
            receipt = existing;
        } else if !one_time {
            receipt = self.append(receipt)?;
        }
        if !one_time && let Err(error) = self.claim_slot(state, id, &receipt) {
            lock(&self.inner.runs).records.remove(&run);
            return Err(error.into());
        }
        receipt["outcome"] = "skipped".into();
        receipt["detail"] = if one_time {
            format!("{detail} The one-time slot remains pending until the manual copy settles.")
                .into()
        } else {
            detail.into()
        };
        if let Err(error) = self.append(receipt) {
            lock(&self.inner.runs).records.remove(&run);
            return Err(error.into());
        }
        Ok(())
    }

    pub(super) fn pending_or_active(state: &State, id: &str) -> bool {
        state.active.values().any(|run| run.automation == id)
            || state.queued.iter().any(|run| run.automation == id)
    }

    pub(super) fn drain_queue(&self) {
        loop {
            let mut state = lock(&self.inner.state);
            if self.next_runnable(&state).is_none() {
                return;
            }
            // The first look may release the state lock for filesystem I/O.
            // Leave the head in the queue until the lock is held again.
            state = self.take_first_looks(state);
            let Some(index) = self.next_runnable(&state) else {
                return;
            };
            let Some(admission) = state.queued.remove(index) else {
                return;
            };
            let row = record(&state.file, &admission.automation).and_then(|row| {
                if !admission.holds(row) {
                    return Err(invalid(
                        "This automation's enablement was revoked before the run could start.",
                    )
                    .into());
                }
                self.exact(row)?;
                self.preflight_models(&row["declaration"])?;
                Ok(row.clone())
            });
            match row {
                Ok(row) => {
                    if let Err(error) = self.launch_locked(
                        state,
                        admission.run.clone(),
                        &admission.automation,
                        admission.cause.clone(),
                        row,
                    ) {
                        // A durable accepted row owns any incomplete cadence
                        // write. Leave that interruption for startup recovery.
                        if self
                            .run_status(&admission.run)
                            .is_ok_and(|r| r["outcome"] == "queued")
                        {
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

    fn next_runnable(&self, state: &State) -> Option<usize> {
        if state.quitting || state.suspended || state.active.len() >= self.inner.capacity {
            return None;
        }
        state
            .queued
            .iter()
            .position(|run| !run.folders.iter().any(|id| state.removing.contains(id)))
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
            let paused_slot =
                (state.suspended || state.quitting) && admission.cause["slotAt"].is_string();
            let trigger = record(&state.file, &admission.automation)
                .ok()
                .filter(|row| paused_slot && admission.holds(row))
                .map(|row| &row["declaration"]["trigger"]);
            let skip_slot = trigger.is_some_and(|t| t["kind"] == "at" && t["ifMissed"] == "skip");
            let catch_up =
                trigger.is_some_and(|t| t["kind"] == "interval" || t["ifMissed"] == "run");
            if skip_slot {
                let mut skipped = admission.receipt("skipped");
                skipped["detail"] = detail.into();
                if let Err(error) = self.skip_one_time(state, skipped) {
                    eprintln!("AmpleFile could not record a skipped one-time slot: {error}");
                }
                continue;
            }
            let reason = if catch_up {
                format!("{detail} Its durable schedule remains eligible for catch-up.")
            } else {
                detail.to_owned()
            };
            self.skip_queued(admission, &reason);
        }
    }

    fn skip_queued(&self, admission: Admission, detail: &str) {
        let mut result = admission.receipt("skipped");
        result["detail"] = detail.into();
        if let Err(error) = self.append(result.clone()) {
            lock(&self.inner.runs).record(&admission.run, result);
            eprintln!("AmpleFile could not journal a skipped Automation: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;
    use amplefile_core::{Registry, save_checkpoint};
    use std::{
        collections::HashMap,
        fs::{self, File},
        io, thread,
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
    fn a_queued_run_is_receipted_before_acknowledgement_and_skipped_once_on_restart()
    -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let profile = fixture.path().join("state");
        let source = fixture.path().join("source");
        let target = fixture.path().join("target");
        fs::create_dir(&source)?;
        fs::create_dir(&target)?;
        fs::write(source.join("notes.txt"), b"source bytes")?;
        let source = Registry::connect(&profile, &source)?;
        let target = Registry::connect(&profile, &target)?;
        let engine = Engine::open_with_programs(&profile, HashMap::new())?;
        let id = "automation-queued-restart";
        let declaration = json!({
            "kind":"amplefile.automation","version":5,"id":id,"createdBy":"human",
            "createdAt":"2025-01-01T00:00:00.000Z","title":"Queued copy",
            "trigger":{"kind":"manual"},
            "steps":[{"kind":"files","id":"copy","fromConnectedFolder":source.id,
                "from":{"kind":"paths","paths":["notes.txt"]},
                "toConnectedFolder":target.id,"to":"Inbox"}]
        });
        let pinned = Automations::declaration(declaration.clone())?;
        let service = Automations::open_with_capacity(&profile, engine.clone(), 0)?;
        service.enable(
            Uuid::new_v4(),
            "cli",
            declaration,
            super::super::field(&pinned, "digest")?,
        )?;
        let request = Uuid::new_v4();
        let queued = service.run(request, "cli", id)?;
        assert_eq!(queued["outcome"], "queued");
        assert!(service.receipts(Some(id))?.contains(&queued));
        drop(service); // Model a lost process without its graceful Quit path.

        let run = super::super::field(&queued, "runId")?;
        for _ in 0..2 {
            let reopened = Automations::open(&profile, engine.clone())?;
            let result = reopened.run_status(run)?;
            let status_error = reopened.status_view(id, run).unwrap_err();
            assert_eq!(status_error.kind(), io::ErrorKind::NotFound);
            assert_eq!(
                status_error.to_string(),
                "The running app does not know this run of this automation: it may have run before AmpleFile last started, or be too old to keep in memory. Its record is in 'automations receipts --automation <id>'."
            );
            assert_eq!(result["outcome"], "skipped");
            assert_eq!(
                result["detail"],
                "AmpleFile exited before this queued run could start."
            );
            assert_eq!(result["cause"], queued["cause"]);
            assert_eq!(
                reopened
                    .receipts(Some(id))?
                    .iter()
                    .filter(|row| row["runId"] == run)
                    .map(|row| row["outcome"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                ["queued", "skipped"]
            );
            let projected = reopened.receipt_projection(Some(id))?;
            let outcomes = projected["receipts"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["runId"] == run)
                .map(|row| row["outcome"].as_str().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(outcomes, ["skipped", "queued"]);
            assert!(!target.root.join("Inbox").exists());
        }
        Ok(())
    }

    #[test]
    fn evicted_runs_remain_durable_without_replaying_admission() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let profile = fixture.path().join("profile");
        let root = fixture.path().join("Source");
        let target = fixture.path().join("Target");
        fs::create_dir(&root)?;
        fs::create_dir(&target)?;
        fs::write(root.join("notes.txt"), b"fixture")?;
        let source = Registry::connect(&profile, &root)?;
        let target = Registry::connect(&profile, &target)?;
        let engine = Engine::open_with_programs(&profile, HashMap::new())?;
        let service = Automations::open_with_capacity(&profile, engine.clone(), 0)?;
        let declaration = |id: &str| {
            json!({
                "kind":"amplefile.automation","version":5,"id":id,"createdBy":"human",
                "createdAt":"2025-01-01T00:00:00.000Z","title":"Queued copy",
                "trigger":{"kind":"manual"},
                "steps":[{"kind":"files","id":"copy","fromConnectedFolder":source.id,
                    "from":{"kind":"paths","paths":["notes.txt"]},
                    "toConnectedFolder":target.id,"to":"Inbox"}]
            })
        };
        let old = "automation-old-receipt";
        let busy = "automation-busy-receipts";
        for id in [old, busy] {
            let declaration = declaration(id);
            let pinned = Automations::declaration(declaration.clone())?;
            service.enable(
                Uuid::new_v4(),
                "cli",
                declaration,
                pinned["digest"].as_str().unwrap(),
            )?;
        }
        let old_request = Uuid::new_v4();
        let old_receipt = service.run(old_request, "cli", old)?;
        let old_run = old_receipt["runId"].as_str().unwrap();
        {
            let mut state = lock(&service.inner.state);
            service.cancel_queued(&mut state, |_| true, "Fixture settled.");
        }
        let live = service.run(Uuid::new_v4(), "cli", busy)?;
        let live_run = live["runId"].as_str().unwrap();
        let mut newest = Value::Null;
        for _ in 0..super::super::RECENT_RUNS + 1 {
            newest = service.run(Uuid::new_v4(), "cli", busy)?;
        }
        let newest_run = newest["runId"].as_str().unwrap();
        assert_eq!(
            lock(&service.inner.runs).records.len(),
            super::super::RECENT_RUNS
        );
        assert_eq!(
            service.status_view(busy, live_run)?["run"]["state"],
            "queued"
        );
        assert_eq!(
            service.status_view(busy, newest_run)?["run"]["state"],
            "settled"
        );
        assert_eq!(
            service.status_view(old, old_run).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );

        let before = service.receipts(Some(old))?;
        assert_eq!(service.run(old_request, "cli", old)?["outcome"], "skipped");
        assert_eq!(service.receipts(Some(old))?, before);
        for _ in 0..2 {
            let summaries = service.settings_summaries()?;
            assert_eq!(
                summaries
                    .iter()
                    .find(|row| row["automationId"] == old)
                    .unwrap()["lastRun"]["outcome"],
                "skipped"
            );
        }
        drop(service);
        let reopened = Automations::open(&profile, engine)?;
        assert!(lock(&reopened.inner.runs).records.is_empty());
        assert_eq!(reopened.run_status(old_run)?["outcome"], "skipped");
        assert_eq!(reopened.run_status(live_run)?["outcome"], "skipped");
        assert!(!target.root.join("Inbox").exists());
        Ok(())
    }

    #[test]
    fn scheduled_and_manual_admissions_share_free_slots_and_honor_revocation() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let profile = scratch.path().join("state");
        let source = scratch.path().join("source");
        let destination = scratch.path().join("destination");
        let removing = scratch.path().join("removing");
        fs::create_dir(&source)?;
        fs::create_dir(&destination)?;
        fs::create_dir(&removing)?;
        fs::write(source.join("note.txt"), b"Copy these notes.")?;
        fs::write(
            removing.join("note.txt"),
            b"Leave these notes behind the fence.",
        )?;
        let source = Registry::connect(&profile, &source)?;
        let destination = Registry::connect(&profile, &destination)?;
        let removing = Registry::connect(&profile, &removing)?;
        let engine = Engine::open_with_programs(&profile, HashMap::new())?;
        let service = Automations::open_with_capacity(&profile, engine, 1)?;
        let running = "automation-queue-running";
        let scheduled = "automation-queue-scheduled";
        let manual = "automation-queue-manual";
        let revoked = "automation-queue-revoked";
        let blocked = "automation-queue-blocked";
        let one_time = "automation-queue-once";
        let catch_up = "automation-queue-catch-up";
        let no_catch_up = "automation-queue-no-catch-up";
        let one_time_due = super::super::now() + 120_000;
        let one_time_slot = super::super::stamp(one_time_due);
        for (id, trigger) in [
            (running, json!({"kind":"interval","intervalMinutes":1})),
            (scheduled, json!({"kind":"interval","intervalMinutes":1})),
            (manual, json!({"kind":"manual"})),
            (revoked, json!({"kind":"manual"})),
            (blocked, json!({"kind":"manual"})),
            (
                one_time,
                json!({"kind":"at","at":one_time_slot,"ifMissed":"skip"}),
            ),
            (
                catch_up,
                json!({"kind":"at","at":one_time_slot,"ifMissed":"run"}),
            ),
            (
                no_catch_up,
                json!({"kind":"at","at":one_time_slot,"ifMissed":"skip"}),
            ),
        ] {
            let declaration = json!({
                "kind":"amplefile.automation","version":5,"id":id,"createdBy":"human",
                "createdAt":"2025-01-01T00:00:00.000Z","title":id,"trigger":trigger,
                "steps":[{"kind":"files","id":"copy","fromConnectedFolder":if id == blocked {&removing.id} else {&source.id},
                    "from":{"kind":"paths","paths":["note.txt"]},
                    "toConnectedFolder":destination.id,"to":id}]
            });
            let pinned = Automations::declaration(declaration.clone())?;
            service.enable(
                Uuid::new_v4(),
                "cli",
                declaration,
                pinned["digest"].as_str().unwrap(),
            )?;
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
        wait_for(
            || {
                Ok(service
                    .receipts(Some(running))?
                    .iter()
                    .any(|row| row["scope"] == "hop" && row["outcome"] == "accepted"))
            },
            "the first Files hop did not start",
        )?;
        let held = service.run(Uuid::new_v4(), "cli", blocked)?;
        let held_run = held["runId"].as_str().unwrap();
        lock(&service.inner.state)
            .removing
            .insert(removing.id.clone());

        let due =
            super::super::millis(&service.show(scheduled)?["lastScheduledAt"]).unwrap() + 60_000;
        let running_due =
            super::super::millis(&service.show(running)?["lastScheduledAt"]).unwrap() + 60_000;
        let interval_slot = super::super::stamp(running_due);
        service.tick_at(due.max(running_due))?;
        service.tick_at(due)?;
        assert_eq!(service.show(running)?["lastScheduledAt"], interval_slot);
        assert_eq!(
            service
                .receipts(Some(running))?
                .iter()
                .filter(|row| row["outcome"] == "skipped" && row["cause"]["slotAt"] == interval_slot)
                .count(),
            1
        );
        let key = Uuid::new_v4();
        let waiting = service.run(key, "cli", manual)?;
        let run = waiting["runId"].as_str().unwrap();
        assert_eq!(service.status_view(manual, run)?["run"]["state"], "queued");
        assert_eq!(service.run(key, "cli", manual)?["runId"], run);
        assert_eq!(
            service.run(Uuid::new_v4(), "cli", manual)?["detail"],
            "Another run of this automation is already pending or active."
        );
        let dropped = service.run(Uuid::new_v4(), "cli", revoked)?;
        service.disable(Uuid::new_v4(), "cli", revoked)?;
        assert_eq!(
            service.run_status(dropped["runId"].as_str().unwrap())?["outcome"],
            "skipped"
        );
        assert!(!destination.root.join(scheduled).exists());
        assert!(
            service
                .receipts(Some(manual))?
                .iter()
                .all(|row| row["scope"] != "hop")
        );

        history.unlock()?;
        wait_for(
            || Ok(service.run_status(run)?["outcome"] == "succeeded"),
            "queued runs did not drain",
        )?;
        let receipts = service.receipts(None)?;
        let order: Vec<_> = receipts
            .iter()
            .filter(|row| row["scope"] == "run" && row["outcome"] == "accepted")
            .map(|row| row["automationId"].as_str().unwrap())
            .collect();
        assert_eq!(order, [running, running, scheduled, manual]);
        assert!(receipts.iter().any(|row| row["automationId"] == scheduled
            && row["cause"]["kind"] == "scheduled"
            && row["cause"]["slotAt"] == super::super::stamp(due)));
        for id in order {
            assert_eq!(
                fs::read(destination.root.join(id).join("note.txt"))?,
                b"Copy these notes."
            );
        }
        assert!(!destination.root.join(revoked).exists());
        assert_eq!(service.run_status(held_run)?["outcome"], "queued");
        assert!(!destination.root.join(blocked).exists());
        lock(&service.inner.state).removing.remove(&removing.id);
        service.drain_queue();
        wait_for(
            || Ok(service.run_status(held_run)?["outcome"] == "succeeded"),
            "the previously reserved admission did not start",
        )?;
        assert_eq!(
            fs::read(destination.root.join(blocked).join("note.txt"))?,
            b"Leave these notes behind the fence."
        );

        history.lock()?;
        let manual = service.run(Uuid::new_v4(), "cli", one_time)?;
        service.tick_one(&service.show(one_time)?, one_time_due)?;
        service.tick_one(&service.show(one_time)?, one_time_due)?;
        let receipts = service.receipts(Some(one_time))?;
        let overlaps: Vec<_> = receipts
            .iter()
            .filter(|row| row["outcome"] == "skipped")
            .collect();
        assert_eq!(overlaps.len(), 1);
        assert_eq!(overlaps[0]["cause"]["slotAt"], one_time_slot);
        assert_eq!(
            overlaps[0]["detail"],
            "Another run of this automation is already pending or active. The one-time slot remains pending until the manual copy settles."
        );
        assert!(service.show(one_time)?["atOccurrence"].is_null());
        history.unlock()?;
        wait_for(
            || Ok(service.run_status(manual["runId"].as_str().unwrap())?["outcome"] == "succeeded"),
            "the manual copy of the one-time Automation did not settle",
        )?;
        service.tick_one(&service.show(one_time)?, one_time_due)?;
        let claimed = service.show(one_time)?;
        assert_eq!(claimed["health"], "completed");
        assert_eq!(claimed["atOccurrence"]["slotAt"], one_time_slot);
        assert_ne!(claimed["atOccurrence"]["runId"], overlaps[0]["runId"]);
        wait_for(
            || {
                Ok(
                    service.run_status(claimed["atOccurrence"]["runId"].as_str().unwrap())?["outcome"]
                        == "succeeded",
                )
            },
            "the scheduled one-time Automation did not settle",
        )?;

        history.lock()?;
        let holding = service.run(Uuid::new_v4(), "cli", running)?;
        service.tick_one(&service.show(catch_up)?, one_time_due)?;
        service.tick_one(&service.show(no_catch_up)?, one_time_due)?;
        assert_eq!(lock(&service.inner.state).queued.len(), 2);
        service.suspend_locked(&mut lock(&service.inner.state));
        for id in [catch_up, no_catch_up] {
            let receipts = service.receipts(Some(id))?;
            assert!(receipts.iter().all(|row| row["scope"] != "hop"));
            assert!(receipts.iter().any(|row| row["outcome"] == "skipped"));
        }
        let skipped = service.show(no_catch_up)?;
        let receipts = service.receipts(Some(no_catch_up))?;
        assert!(receipts.iter().all(|row| row["outcome"] != "accepted"));
        assert_eq!(skipped["health"], "completed");
        assert_eq!(skipped["atOccurrence"]["slotAt"], one_time_slot);
        assert!(receipts.iter().any(|row| row["outcome"] == "skipped"
            && row["occurrenceId"] == skipped["atOccurrence"]["occurrenceId"]));
        assert!(
            receipts
                .iter()
                .any(|row| row["scope"] == "automation" && row["outcome"] == "completed")
        );
        assert_eq!(service.show(catch_up)?["health"], "enabled");
        assert!(service.show(catch_up)?["atOccurrence"].is_null());
        history.unlock()?;
        wait_for(
            || {
                Ok(
                    service.run_status(holding["runId"].as_str().unwrap())?["outcome"]
                        == "interrupted",
                )
            },
            "the capacity holder did not interrupt",
        )?;
        let wake = one_time_due + 1_000;
        service.resume_locked(&mut lock(&service.inner.state), wake);
        let ready = wake + super::super::schedule::catch_up_delay(catch_up);
        service.tick_one(&service.show(catch_up)?, ready - 1)?;
        assert!(service.show(catch_up)?["atOccurrence"].is_null());
        service.tick_one(&service.show(catch_up)?, ready)?;
        let resumed = service.show(catch_up)?;
        assert_eq!(resumed["atOccurrence"]["slotAt"], one_time_slot);
        wait_for(
            || {
                Ok(
                    service.run_status(resumed["atOccurrence"]["runId"].as_str().unwrap())?["outcome"]
                        == "succeeded",
                )
            },
            "the queued one-time slot did not resume",
        )?;
        assert_eq!(
            fs::read(destination.root.join(catch_up).join("note.txt"))?,
            b"Copy these notes."
        );
        assert!(!destination.root.join(no_catch_up).exists());
        service.shutdown();
        Ok(())
    }
}
