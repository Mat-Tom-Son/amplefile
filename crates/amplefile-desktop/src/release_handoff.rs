//! Prevent simultaneous desktop writers during the Electron-to-Rust handoff.
use std::{
    ffi::OsStr,
    fs, io,
    path::Path,
    time::{Duration, Instant},
};

pub(super) fn wait_for_electron(state: &Path) -> io::Result<()> {
    let hostname = fs::read_to_string("/proc/sys/kernel/hostname")?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while electron_owns_profile(state, hostname.trim()) {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "AmpleFile 0.4.1 is still using this profile. Quit it, or choose Restart to Update in its window.",
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn electron_owns_profile(state: &Path, hostname: &str) -> bool {
    let Ok(lock) = fs::read_link(state.join("SingletonLock")) else {
        return false;
    };
    let Some((host, pid)) = lock.to_str().and_then(|target| target.rsplit_once('-')) else {
        return false;
    };
    let Ok(pid) = pid.parse::<u32>() else {
        return false;
    };
    if host != hostname || pid == std::process::id() {
        return false;
    }
    let executable = fs::read_link(format!("/proc/{pid}/exe")).ok();
    executable
        .as_deref()
        .and_then(Path::file_name)
        .is_some_and(|name| {
            name == OsStr::new("amplefile-desktop")
                || name == OsStr::new("amplefile-desktop (deleted)")
        })
}

#[cfg(test)]
#[test]
fn a_live_released_owner_blocks_the_handoff_but_a_stale_lock_does_not() -> io::Result<()> {
    use std::{os::unix::fs::symlink, process::Command};
    let state = tempfile::tempdir()?;
    let executable = state.path().join("amplefile-desktop");
    fs::copy("/usr/bin/sleep", &executable)?;
    let mut old = Command::new(&executable).arg("20").spawn()?;
    let hostname = fs::read_to_string("/proc/sys/kernel/hostname")?;
    symlink(
        format!("{}-{}", hostname.trim(), old.id()),
        state.path().join("SingletonLock"),
    )?;
    let refusal = wait_for_electron(state.path());
    old.kill()?;
    old.wait()?;
    assert_eq!(refusal.unwrap_err().kind(), io::ErrorKind::WouldBlock);
    wait_for_electron(state.path())?;
    assert!(state.path().join("SingletonLock").is_symlink());
    Ok(())
}
