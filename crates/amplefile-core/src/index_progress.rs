//! Desktop-only snapshots of a refresh. Committed index rows supply the counts. Only the holder of the refresh lease writes.
use super::*;
use std::time::Instant;

pub(super) const SNAPSHOT: &str = "index-progress.json";
const INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum IndexPhase {
    Checking,
    ReadingFiles,
    ReadingChats,
    Meaning,
    Failed,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IndexProgress {
    pub phase: IndexPhase,
    pub done: usize,
    pub total: Option<usize>,
    pub seconds_left: Option<u64>,
}

pub(super) fn read(scope: &Scope, running: bool) -> Option<IndexProgress> {
    let record = scope.folder_state.as_ref()?;
    let snapshot = json_at::<IndexProgress>(record, SNAPSHOT, 1024).ok();
    if running {
        Some(
            snapshot
                .filter(|progress| progress.phase != IndexPhase::Failed)
                .unwrap_or_else(|| IndexProgress::new(IndexPhase::Checking, None)),
        )
    } else {
        snapshot.filter(|progress| progress.phase == IndexPhase::Failed)
    }
}

impl IndexProgress {
    fn new(phase: IndexPhase, total: Option<usize>) -> Self {
        Self {
            phase,
            done: 0,
            total,
            seconds_left: None,
        }
    }
}

pub(super) struct Pass<'a> {
    record: &'a OwnedFd,
    snapshot: IndexProgress,
    started: Instant,
    initial: usize,
    published: Instant,
}

impl<'a> Pass<'a> {
    pub(super) fn start(record: &'a OwnedFd) -> Self {
        let now = Instant::now();
        let mut pass = Self {
            record,
            snapshot: IndexProgress::new(IndexPhase::Checking, None),
            started: now,
            initial: 0,
            published: now,
        };
        pass.publish(now);
        pass
    }

    pub(super) fn phase(&mut self, phase: IndexPhase, total: Option<usize>) {
        self.phase_at(phase, total, 0);
    }

    pub(super) fn phase_at(&mut self, phase: IndexPhase, total: Option<usize>, done: usize) {
        self.snapshot = IndexProgress::new(phase, total);
        self.snapshot.done = done;
        self.initial = done;
        self.started = Instant::now();
        self.publish(self.started);
    }

    pub(super) fn advance(&mut self, done: usize) {
        self.advance_at(done, Instant::now());
    }

    fn advance_at(&mut self, done: usize, now: Instant) {
        if now.duration_since(self.published) < INTERVAL {
            return;
        }
        self.snapshot.done = done;
        self.snapshot.seconds_left = self.snapshot.total.and_then(|total| {
            let elapsed = now.duration_since(self.started).as_secs_f64();
            let processed = done.saturating_sub(self.initial);
            (processed > 0 && done < total && elapsed >= 2.0)
                .then(|| (elapsed * (total - done) as f64 / processed as f64).ceil() as u64)
        });
        self.publish(now);
    }

    pub(super) fn fail(&mut self) {
        self.phase(IndexPhase::Failed, None);
    }

    fn publish(&mut self, now: Instant) {
        let _ = atomic_json(self.record, SNAPSHOT, &self.snapshot, true);
        self.published = now;
    }
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        if self.snapshot.phase != IndexPhase::Failed {
            let _ = fs::unlinkat(self.record, SNAPSHOT, AtFlags::empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advance_publishes_completed_work_and_estimates_only_remaining_work() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let record = root_dir(folder.path())?;
        let mut pass = Pass::start(&record);
        pass.phase_at(IndexPhase::ReadingFiles, Some(100), 80);
        let started = pass.started;
        let read = || json_at::<IndexProgress>(&record, SNAPSHOT, 1024);

        pass.advance_at(82, started + Duration::from_millis(500));
        assert_eq!(read()?.done, 80);
        pass.advance_at(84, started + Duration::from_millis(1500));
        assert_eq!((read()?.done, read()?.seconds_left), (84, None));

        pass.advance_at(85, started + Duration::from_secs(3));
        let reading = read()?;
        assert_eq!(
            (
                reading.phase,
                reading.done,
                reading.total,
                reading.seconds_left
            ),
            (IndexPhase::ReadingFiles, 85, Some(100), Some(9))
        );

        pass.advance_at(100, started + Duration::from_secs(5));
        assert_eq!((read()?.done, read()?.seconds_left), (100, None));

        pass.phase(IndexPhase::ReadingChats, None);
        pass.advance_at(25, pass.started + Duration::from_secs(5));
        let chats = read()?;
        assert_eq!(
            (chats.phase, chats.done, chats.total, chats.seconds_left),
            (IndexPhase::ReadingChats, 25, None, None)
        );
        drop(pass);
        assert!(!folder.path().join(SNAPSHOT).exists());
        Ok(())
    }
}
