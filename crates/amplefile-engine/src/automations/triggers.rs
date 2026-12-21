//! Tick scheduled and watched triggers against the Engine clock.
use super::*;

impl Automations {
    pub(super) fn observe_resume(&self, offset: Option<u64>) {
        let Some(offset) = offset else { return };
        let mut st = lock(&self.inner.state);
        // A tick and a folder scan can sample before taking the lock in
        // opposite orders. A stale sample must not trigger a second wake.
        let old = st.suspended_ms;
        if old.is_some_and(|old| offset <= old) {
            return;
        }
        st.suspended_ms = Some(offset);
        if old.is_none_or(|old| offset.saturating_sub(old) < 20) {
            return;
        }
        self.suspend_locked(&mut st);
        self.resume_locked(&mut st, now());
    }

    pub(super) fn suspend_locked(&self, st: &mut State) {
        if st.suspended || st.quitting {
            return;
        }
        st.suspended = true;
        st.watch_epoch = st.watch_epoch.wrapping_add(1);
        self.cancel_queued(
            st,
            |_| true,
            "Automation scheduling was suspended before this run could start.",
        );
        let State {
            file,
            watch,
            active,
            ..
        } = st;
        for run in active.values_mut() {
            run.interrupted = true;
            run.cancel.store(true, Ordering::Release);
        }
        for row in file["automations"].as_array().into_iter().flatten() {
            let declaration = &row["declaration"];
            let trigger = &declaration["trigger"];
            if row["health"] == "enabled"
                && trigger["kind"] == "files-changed"
                && let Some(id) = declaration["id"].as_str()
            {
                watch
                    .entry(id.to_owned())
                    .or_default()
                    .begin_gap("asleep", trigger["ifMissed"] == "run");
            }
        }
    }

    pub(super) fn resume_locked(&self, st: &mut State, ms: u64) {
        if st.suspended && !st.quitting {
            st.suspended = false;
            st.missed_through = ms;
        }
    }

    #[cfg(target_os = "linux")]
    pub fn power_watch(
        &self,
        on_resume: impl Fn() + Send + 'static,
    ) -> crate::EngineResult<crate::automation_power::PowerWatch> {
        let service = self.clone();
        crate::automation_power::PowerWatch::start(move |sleeping| {
            let mut state = lock(&service.inner.state);
            state.suspended_ms = suspend_offset().or(state.suspended_ms);
            if sleeping {
                service.suspend_locked(&mut state);
            } else {
                service.resume_locked(&mut state, now());
                drop(state);
                on_resume();
            }
        })
    }

    /// Poll from the app-lifetime host. One call takes at most one due slot
    /// per automation. Files are observed only for enabled, pinned watches.
    pub fn tick(&self) -> crate::EngineResult<()> {
        self.observe_resume(suspend_offset());
        self.tick_at(now())
    }

    pub(super) fn tick_at(&self, ms: u64) -> crate::EngineResult<()> {
        self.drain_queue();
        let mut rows = self.list()?;
        let missed_through = lock(&self.inner.state).missed_through;
        rows.sort_by_cached_key(|row| {
            let ready =
                schedule::due_slot(row, ms, missed_through).map_or(u64::MAX, |slot| slot.ready_at);
            (
                ready,
                row["declaration"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        });
        let mut problem = None;
        for row in rows {
            if row["health"] != "enabled" {
                continue;
            }
            if let Err(e) = self.tick_one(&row, ms) {
                problem = Some(e);
            }
        }
        problem.map_or(Ok(()), Err)
    }
    pub(super) fn tick_one(&self, row: &Value, ms: u64) -> crate::EngineResult<()> {
        let v = &row["declaration"];
        let id = field(v, "id")?;
        let trigger = &v["trigger"];
        if self.exact(row).is_err() {
            let missing = referenced(v)
                .into_iter()
                .filter(|id| self.folder(id).is_err())
                .collect::<Vec<_>>();
            let still_enabled = record(&lock(&self.inner.state).file, id).is_ok_and(|current| {
                current["health"] == "enabled" && current["digest"] == row["digest"]
            });
            if still_enabled {
                for folder in missing {
                    // An external removal uses the same drain and suspension
                    // sequence. There is no registration left to remove here.
                    match self.with_folder_removal(folder, || Ok(())) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            return Ok(());
        }
        let occurrence = |slot: &str| {
            use sha2::{Digest, Sha256};
            let grant = row["grants"]
                .as_array()
                .and_then(|g| g.last())
                .and_then(|v| v["requestId"].as_str())
                .unwrap_or("");
            let bytes = Sha256::digest(format!("{id}\0{}\0{grant}\0{slot}", row["digest"]));
            Uuid::from_bytes(
                bytes[..16]
                    .try_into()
                    .expect("A SHA-256 digest has 32 bytes, and this slices exactly 16"),
            )
        };
        match field(trigger, "kind")? {
            "manual" => {}
            "interval" | "at" => {
                let mut state = lock(&self.inner.state);
                if state.quitting || state.suspended {
                    return Ok(());
                }
                let current = record(&state.file, id)?;
                if current["health"] != "enabled" || current["digest"] != row["digest"] {
                    return Ok(());
                }
                let Some(due) = schedule::due_slot(current, ms, state.missed_through) else {
                    return Ok(());
                };
                if due.ready_at > ms {
                    return Ok(());
                }
                let slot = stamp(due.at);
                if due.skip {
                    let missed = format!("missed-{id}-{}", due.at);
                    return self.skip_one_time(
                        &mut state,
                        json!({
                            "scope":"run","outcome":"skipped","automationId":id,"runId":missed,
                            "digest":row["digest"],"cause":{"kind":"resume","slotAt":slot}
                        }),
                    );
                }
                let kind = if due.resume { "resume" } else { "scheduled" };
                let key = if due.resume {
                    occurrence(&format!("{slot}:{}", state.missed_through))
                } else {
                    occurrence(&slot)
                };
                let cause = json!({"kind":kind,"slotAt":slot});
                if Self::pending_or_active(&state, id) {
                    // Rechecking an occurrence that already has a place in the
                    // FIFO must leave its admission intact.
                    if self.run_status(&format!("run-{key}")).is_ok_and(|result| {
                        result["outcome"] == "queued" && result["automationId"] == id
                    }) {
                        return Ok(());
                    }
                    let one_time = trigger["kind"] == "at";
                    let overlap = if one_time {
                        occurrence(&format!("{slot}:overlap"))
                    } else {
                        key
                    };
                    let current = current.clone();
                    self.record_scheduled_overlap(&mut state, &current, overlap, cause, one_time)?;
                    return Ok(());
                }
                return self.admit_locked(key, id, cause, state).map(|_| ());
            }
            "files-changed" => {
                let folder = self.folder(field(trigger, "connectedFolder")?)?;
                let epoch = {
                    let mut st = lock(&self.inner.state);
                    if st.quitting || st.suspended {
                        return Ok(());
                    }
                    if !st.active.is_empty() {
                        st.watch.entry(id.into()).or_default().working = true;
                        return Ok(());
                    }
                    st.watch_epoch
                };
                let current =
                    automation_watch::snapshot(&self.inner.root, &folder, &trigger["watch"]);
                self.observe_resume(suspend_offset());
                let mut st = lock(&self.inner.state);
                if st.watch_epoch != epoch || !st.active.is_empty() {
                    return Ok(());
                }
                if !record(&st.file, id).is_ok_and(|current| {
                    current["digest"] == row["digest"] && current["health"] == "enabled"
                }) {
                    return Ok(());
                }
                let w = st.watch.entry(id.into()).or_default();
                w.refresh(
                    &self.inner.root,
                    id,
                    trigger,
                    current.map_err(std::io::Error::from),
                    ms,
                )?;
                let followed = w.owed_followup;
                let mut cause = None;
                if !w.pending.is_empty()
                    && ms >= w.due
                    && ms
                        >= w.last_run.saturating_add(
                            trigger["cooldownMinutes"].as_u64().unwrap_or(0) * 60000,
                        )
                {
                    let changed = w.pending.iter().cloned().collect::<Vec<_>>();
                    let sum = digest(&json!(w.baseline))?;
                    let mut c = json!({
                        "kind": "files-changed",
                        "connectedFolderId": folder.id,
                        "snapshotDigest": sum,
                        "changedCount": changed.len(),
                        "changedPaths": changed.iter().take(crate::limits::PLACEHOLDER_ITEMS).collect::<Vec<_>>()
                    });
                    if followed {
                        c["followUp"] = json!({"count":changed.len()})
                    }
                    if let Some(reason) = &w.owed_catchup {
                        c["catchUp"] = json!({"reason":reason,"count":changed.len()});
                    }
                    cause = Some(c);
                }
                if let Some(c) = cause {
                    let key = occurrence(&format!("{}:{}", w.last_run, c["snapshotDigest"]));
                    return self.admit_locked(key, id, c, st).map(|_| ());
                }
            }
            _ => return Err(invalid("Unsupported Automation trigger.").into()),
        }
        Ok(())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn suspend_offset() -> Option<u64> {
    // Darwin's two raw clocks use the same timebase, but only MONOTONIC_RAW
    // advances while asleep. Neither clock tracks wall-time adjustments.
    #[cfg(target_os = "macos")]
    let (awake, continuous) = (libc::CLOCK_UPTIME_RAW, libc::CLOCK_MONOTONIC_RAW);
    #[cfg(target_os = "linux")]
    let (awake, continuous) = (libc::CLOCK_MONOTONIC, libc::CLOCK_BOOTTIME);

    fn milliseconds(clock: libc::clockid_t) -> Option<u64> {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: clock_gettime writes the supplied, initialized timespec.
        if unsafe { libc::clock_gettime(clock, &mut time) } != 0 {
            return None;
        }
        Some((time.tv_sec as u64) * 1_000 + (time.tv_nsec as u64) / 1_000_000)
    }
    let before = milliseconds(awake)?;
    let uptime = milliseconds(continuous)?;
    let after = milliseconds(awake)?;
    // Ignore a sample taken across scheduling delay or suspension.
    (after.saturating_sub(before) <= 2).then(|| uptime.saturating_sub(before))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn suspend_offset() -> Option<u64> {
    None
}
