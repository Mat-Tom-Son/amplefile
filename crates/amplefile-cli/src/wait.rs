//! CLI waits poll read commands. Their deadline is separate from each IPC request.
use std::{
    io, thread,
    time::{Duration, Instant},
};

pub const DEFAULT_SECONDS: u64 = 3600;
pub const INVALID_SECONDS: &str = "--timeout must be an integer between 1 and 2592000 seconds.";
const MAX_SECONDS: u64 = 2_592_000;
const POLL_INTERVAL: Duration = Duration::from_secs(2);

pub fn seconds(value: &str) -> Result<u64, &'static str> {
    let seconds =
        value.trim().parse::<f64>().ok().filter(|seconds| {
            seconds.fract() == 0.0 && (1.0..=MAX_SECONDS as f64).contains(seconds)
        });
    seconds.map(|s| s as u64).ok_or(INVALID_SECONDS)
}

pub struct Wait {
    deadline: Instant,
    seconds: u64,
    group: &'static str,
}

impl Wait {
    pub fn new(group: &'static str, seconds: u64) -> Self {
        Self {
            deadline: Instant::now() + Duration::from_secs(seconds),
            seconds,
            group,
        }
    }

    pub fn pause(&self) -> io::Result<()> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "{} wait timed out after {}s. Run the same wait again to keep following the work.",
                    self.group, self.seconds
                ),
            ));
        }
        thread::sleep(POLL_INTERVAL.min(remaining));
        Ok(())
    }
}
