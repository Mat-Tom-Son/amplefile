//! Mac restart warnings use live run identities without loading Settings,
//! looking up models or reading the run history.
use super::{Automations, State, lock, record};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct RestartRuns {
    pub active: BTreeMap<String, String>,
    pub queued: BTreeMap<String, String>,
}

impl RestartRuns {
    fn read(state: &State) -> Self {
        let title = |id: &str| {
            record(&state.file, id)
                .ok()
                .and_then(|row| row["declaration"]["title"].as_str())
                .unwrap_or("Untitled Automation")
                .to_owned()
        };
        Self {
            active: state
                .active
                .iter()
                .map(|(id, run)| (id.clone(), title(&run.automation)))
                .collect(),
            queued: state
                .queued
                .iter()
                .map(|run| (run.run.clone(), title(&run.automation)))
                .collect(),
        }
    }

    // A run that has left the queue may already have started changing files.
    pub fn covers(&self, current: &Self) -> bool {
        current.active.keys().all(|id| self.active.contains_key(id))
            && current.queued.keys().all(|id| self.queued.contains_key(id))
    }
}

impl Automations {
    pub fn restart_runs(&self) -> RestartRuns {
        RestartRuns::read(&lock(&self.inner.state))
    }

    /// A turn can be writing its journal before it appears in the active set.
    /// Never wait for the turn writer while holding the Automation lock. If
    /// work is changing, leave both admission paths open for a fresh review.
    pub fn begin_update_shutdown(&self, turns: &BTreeSet<Uuid>, runs: &RestartRuns) -> bool {
        let engine = &self.inner.engine.inner;
        let Ok(mut automations) = self.inner.state.try_lock() else {
            return false;
        };
        if !runs.covers(&RestartRuns::read(&automations)) {
            return false;
        }
        let Ok(_writer) = engine.turn_writer.try_lock() else {
            return false;
        };
        let Ok(mut state) = engine.state.try_lock() else {
            return false;
        };
        if !state.active.keys().all(|id| turns.contains(id)) {
            return false;
        }
        state.shutting_down = true;
        automations.quitting = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Engine;
    use std::{collections::HashMap, io};

    #[test]
    fn a_started_or_replaced_run_needs_a_new_warning() {
        let mut queued = RestartRuns::default();
        queued.queued.insert("one".into(), "Weekly".into());
        let mut running = RestartRuns::default();
        running.active.insert("one".into(), "Weekly".into());
        assert!(!queued.covers(&running));
        assert!(!running.covers(&queued));
        assert!(running.covers(&running));
        assert!(running.covers(&RestartRuns::default()));
        let previous = running.clone();
        running.active.insert("two".into(), "Weekly".into());
        running.active.remove("one");
        assert!(!previous.covers(&running));
    }

    #[test]
    fn a_turn_inside_admission_leaves_both_services_open_for_review() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let engine = Engine::open_with_programs(scratch.path(), HashMap::new())?;
        let service = Automations::open(scratch.path(), engine.clone())?;
        let runs = service.restart_runs();
        let turns = BTreeSet::new();
        let automation = lock(&service.inner.state);
        assert!(!service.begin_update_shutdown(&turns, &runs));
        drop(automation);
        let writer = lock(&engine.inner.turn_writer);
        assert!(!service.begin_update_shutdown(&turns, &runs));
        assert!(!lock(&engine.inner.state).shutting_down);
        assert!(!lock(&service.inner.state).quitting);
        drop(writer);
        assert!(service.begin_update_shutdown(&turns, &runs));
        assert!(lock(&engine.inner.state).shutting_down);
        assert!(lock(&service.inner.state).quitting);
        service.shutdown();
        engine.shutdown();
        Ok(())
    }
}
