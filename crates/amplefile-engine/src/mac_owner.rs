//! On Darwin a crashed Engine leaves its children running. A pipe reader
//! in each owned group observes EOF even if the Engine dies by SIGKILL.
//! It addresses only its own group, never a PID recovered from disk.
use std::{
    io,
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
};

pub(crate) struct OwnerPipe(Child);

impl OwnerPipe {
    /// The caller keeps this group leader unreaped through group shutdown.
    pub(crate) fn attach(leader: &Child) -> io::Result<Self> {
        let group = libc::pid_t::try_from(leader.id()).map_err(io::Error::other)?;
        // An exited leader can already be invisible to getpgid on Darwin.
        // Its unreaped PID still pins the group. Let setpgid check membership.
        // SAFETY: getpgrp only reads this process's group.
        if group <= 1 || unsafe { libc::getpgrp() == group } {
            return Err(io::Error::other("The child does not own a process group."));
        }
        let mut monitor = Command::new("/bin/sh");
        monitor
            // No interpolation, inherited environment, working folder or input
            // from the harness. The Engine owns the only write end and never
            // sends data. Retain the monitor through graceful group shutdown.
            .args(["-c", "trap '' TERM; read -r owner || kill -KILL 0"])
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(group);
        // SAFETY: only an async-signal-safe query after setpgid and before
        // exec. A failed group check must never reach the signal command.
        unsafe {
            monitor.pre_exec(move || {
                if libc::getpgrp() != group {
                    return Err(io::Error::from_raw_os_error(libc::EPERM));
                }
                Ok(())
            });
        }
        monitor.spawn().map(Self)
    }
}

impl Drop for OwnerPipe {
    fn drop(&mut self) {
        // Normal stop already signalled the whole group. Reap the reader too.
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn a_fast_exit_before_attach_keeps_the_original_status() -> io::Result<()> {
        use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

        let mut leader = Command::new("/usr/bin/true").process_group(0).spawn()?;
        let pid = Pid::from_raw(leader.id() as i32).unwrap();
        waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
        )?;
        let guard = OwnerPipe::attach(&leader)?;
        drop(guard);
        assert!(leader.wait()?.success());
        Ok(())
    }

    #[test]
    fn closing_the_owner_pipe_stops_only_the_owned_group() -> io::Result<()> {
        let mut other = Command::new("/bin/sleep").arg("4").spawn()?;
        let refused = OwnerPipe::attach(&other).is_err();
        let mut leader = Command::new("/bin/sleep")
            .arg("4")
            .process_group(0)
            .spawn()?;
        let mut guard = OwnerPipe::attach(&leader)?;
        drop(guard.0.stdin.take());
        let status = leader.wait()?;
        let still_alive = other.try_wait()?.is_none();
        let _ = other.kill();
        other.wait()?;
        assert!(refused && still_alive);
        assert_eq!(status.signal(), Some(libc::SIGKILL));
        Ok(())
    }
}
