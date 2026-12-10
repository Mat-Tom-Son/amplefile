//! A reservation spans admission, execution, durable settlement and any follow-up
//! admitted by that work. The last reservation may retire a detached host.
use super::{Engine, lock};
use std::{
    sync::{Arc, Mutex},
    thread,
};

#[derive(Default)]
pub(super) struct Activity {
    count: usize,
    retired: bool,
}

#[must_use]
pub struct EngineWork(Arc<Mutex<Activity>>);

impl Drop for EngineWork {
    fn drop(&mut self) {
        lock(&self.0).count -= 1;
    }
}

impl Engine {
    /// Host requests and scheduler ticks hold this until all their effects have
    /// completed or transferred to another reservation.
    pub fn begin_work(&self) -> crate::EngineResult<EngineWork> {
        let mut current = lock(&self.inner.activity);
        if current.retired {
            return Err(crate::EngineError::failure("AmpleFile Engine is quitting"));
        }
        current.count += 1;
        Ok(EngineWork(self.inner.activity.clone()))
    }

    /// Atomically close admission at an idle boundary. The caller owns the
    /// exclusive desktop lease throughout this decision and Engine teardown.
    pub fn retire_if_idle(&self) -> bool {
        let mut current = lock(&self.inner.activity);
        if current.count == 0 {
            current.retired = true;
            true
        } else {
            false
        }
    }

    pub(super) fn spawn_work(
        &self,
        name: String,
        task: impl FnOnce() + Send + 'static,
    ) -> crate::EngineResult<thread::JoinHandle<()>> {
        let work = self.begin_work()?;
        thread::Builder::new()
            .name(name)
            .spawn(move || {
                let _work = work;
                task();
            })
            .map_err(Into::into)
    }
}
