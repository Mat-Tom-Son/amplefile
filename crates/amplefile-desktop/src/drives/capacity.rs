//! Keep filesystem calls that can block on a share away from the drive inventory.
use gpui::BackgroundExecutor;
use std::path::Path;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{
        collections::HashSet,
        io::Read,
        path::PathBuf,
        process::{Child, Command, Stdio},
        sync::{LazyLock, Mutex},
        time::Duration,
    };

    const LIMIT: usize = 16;
    const TIMEOUT: Duration = Duration::from_millis(500);

    #[derive(Default)]
    struct Jobs {
        running: HashSet<PathBuf>,
        // A process in a kernel filesystem call may outlive SIGKILL. Keep its
        // slot until the kernel releases it, rather than starting another.
        stopping: Vec<(PathBuf, Child)>,
    }
    static JOBS: LazyLock<Mutex<Jobs>> = LazyLock::new(|| Mutex::new(Jobs::default()));

    struct Probe {
        path: PathBuf,
        child: Option<Child>,
    }

    impl Probe {
        fn start(path: &Path, mut command: Command) -> Option<Self> {
            let mut jobs = JOBS.lock().ok()?;
            let Jobs { running, stopping } = &mut *jobs;
            stopping.retain_mut(|(path, child)| {
                if child.try_wait().ok().flatten().is_some() {
                    running.remove(path);
                    false
                } else {
                    true
                }
            });
            if running.len() >= LIMIT || running.contains(path) {
                return None;
            }
            let child = command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            running.insert(path.into());
            Some(Self {
                path: path.into(),
                child: Some(child),
            })
        }

        async fn measure(mut self, executor: &BackgroundExecutor) -> Option<(u64, u64)> {
            let deadline = executor.now() + TIMEOUT;
            let child = self.child.as_mut()?;
            let status = loop {
                if let Some(status) = child.try_wait().ok()? {
                    break status;
                }
                if executor.now() >= deadline {
                    return None;
                }
                executor.timer(Duration::from_millis(15)).await;
            };
            if !status.success() {
                return None;
            }
            let mut text = String::new();
            child
                .stdout
                .take()?
                .take(128)
                .read_to_string(&mut text)
                .ok()?;
            parse(&text)
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            let Some(mut child) = self.child.take() else {
                return;
            };
            let mut stopped = child.try_wait().ok().flatten().is_some();
            if !stopped {
                let _ = child.kill();
                stopped = child.try_wait().ok().flatten().is_some();
            }
            if let Ok(mut jobs) = JOBS.lock() {
                if stopped {
                    jobs.running.remove(&self.path);
                } else {
                    jobs.stopping.push((std::mem::take(&mut self.path), child));
                }
            }
        }
    }

    fn parse(text: &str) -> Option<(u64, u64)> {
        let mut fields = text.split_whitespace();
        let available = fields.next()?.parse::<u64>().ok()?;
        let blocks = fields.next()?.parse::<u64>().ok()?;
        let block_size = fields.next()?.parse::<u64>().ok()?;
        if fields.next().is_some() || block_size == 0 {
            return None;
        }
        Some((
            available.min(blocks).saturating_mul(block_size),
            blocks.saturating_mul(block_size),
        ))
    }

    pub(super) async fn read(path: &Path, executor: &BackgroundExecutor) -> Option<(u64, u64)> {
        let mut command = Command::new("stat");
        command
            .args(["--file-system", "--format=%a %b %S", "--"])
            .arg(path);
        Probe::start(path, command)?.measure(executor).await
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn an_unresponsive_path_keeps_its_slot_without_blocking_another_path() {
            let folder = tempfile::tempdir().expect("probe fixture");
            let slow = folder.path().join("slow");
            let fast = folder.path().join("fast");
            let mut command = Command::new("sleep");
            command.arg("10");
            let stuck = Probe::start(&slow, command).expect("slow command");
            assert!(Probe::start(&slow, Command::new("false")).is_none());
            let mut command = Command::new("printf");
            command.arg("2 7 4096");
            let mut ready = Probe::start(&fast, command).expect("fast command");
            let child = ready.child.as_mut().expect("child");
            assert!(child.wait().expect("fast command exits").success());
            let mut output = String::new();
            child
                .stdout
                .take()
                .expect("stdout")
                .read_to_string(&mut output)
                .expect("space");
            assert_eq!(parse(&output), Some((8192, 28672)));
            drop(stuck);
        }
    }
}

pub(crate) async fn read(path: &Path, executor: &BackgroundExecutor) -> Option<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        linux::read(path, executor).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = executor;
        let disk = rustix::fs::statvfs(path).ok()?;
        Some((
            disk.f_bavail
                .min(disk.f_blocks)
                .saturating_mul(disk.f_frsize),
            disk.f_blocks.saturating_mul(disk.f_frsize),
        ))
    }
}
