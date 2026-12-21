//! One supervisor owns the group leader until all native signals have been
//! issued. Terminal jobs use a real PTY so stdin, output and line discipline
//! survive the turn that launched the job.
use super::{Engine, JobOutput, JobRecord, job_output, lock, now, stamp, store};
use rustix::process::{Pid, WaitIdOptions, waitid};
use std::{
    fs::File,
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    path::Path,
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

struct Group {
    child: std::process::Child,
    reaped: bool,
}
impl Group {
    fn signal(&self, signum: i32) {
        if !self.reaped {
            // SAFETY: the owned child is unreaped and its PID identifies its process group.
            unsafe {
                libc::kill(-(self.child.id() as i32), signum);
            }
        }
    }
}
impl Drop for Group {
    fn drop(&mut self) {
        if !self.reaped {
            self.signal(libc::SIGKILL);
            let _ = self.child.wait();
        }
    }
}
pub(super) fn signal_name(signal: i32) -> String {
    match signal {
        libc::SIGTERM => "SIGTERM",
        libc::SIGKILL => "SIGKILL",
        libc::SIGINT => "SIGINT",
        libc::SIGHUP => "SIGHUP",
        libc::SIGPIPE => "SIGPIPE",
        libc::SIGSEGV => "SIGSEGV",
        _ => return format!("SIG{signal}"),
    }
    .to_owned()
}
#[cfg(target_os = "linux")]
fn start_ticks(stat: &str) -> Option<u64> {
    // comm is parenthesized and may itself contain spaces and parentheses.
    // The first word after its final ")" is field 3, so starttime (22)
    // is the twentieth word.
    stat.rsplit_once(')')?
        .1
        .split_ascii_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

#[cfg(target_os = "linux")]
fn fingerprint(pid: i32) -> Option<String> {
    let ticks = start_ticks(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?;
    let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(format!("linux:{}:{ticks}", boot.trim()))
}

/// Older Linux versions stored the C-locale start time from ps. Derive that
/// representation from the kernel data for recovery of those jobs.
#[cfg(target_os = "linux")]
fn legacy_fingerprint(pid: i32) -> Option<String> {
    let ticks = start_ticks(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?;
    let boot: u64 = std::fs::read_to_string("/proc/stat")
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .parse()
        .ok()?;
    // SAFETY: _SC_CLK_TCK is a supported selector and takes no pointer arguments.
    let frequency = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    let start = boot.checked_add(ticks.checked_div(frequency)?)?;
    let start = start.try_into().ok()?;
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: start is initialized and local points to writable tm storage.
    if unsafe { libc::localtime_r(&start, local.as_mut_ptr()) }.is_null() {
        return None;
    }
    // SAFETY: localtime_r initialized the whole result on success.
    let local = unsafe { local.assume_init() };
    let day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
        .get(usize::try_from(local.tm_wday).ok()?)?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .get(usize::try_from(local.tm_mon).ok()?)?;
    Some(format!(
        "{day} {month} {:2} {:02}:{:02}:{:02} {}",
        local.tm_mday,
        local.tm_hour,
        local.tm_min,
        local.tm_sec,
        local.tm_year + 1900
    ))
}

fn has_fingerprint(pid: i32, expected: &str) -> bool {
    #[cfg(target_os = "linux")]
    if !expected.starts_with("linux:") {
        return legacy_fingerprint(pid).as_deref() == Some(expected);
    }
    fingerprint(pid).as_deref() == Some(expected)
}

#[cfg(not(target_os = "linux"))]
fn fingerprint(pid: i32) -> Option<String> {
    let output = Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "lstart="])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!text.is_empty() && output.status.success()).then_some(text)
}
pub(super) fn recover(r: &JobRecord) {
    // Never act on a bare PID: the command may have been replaced by another
    // user's process since the record was written.
    let Some(pid) = r
        .pid
        .as_ref()
        .copied()
        .and_then(|v| i32::try_from(v).ok())
        .filter(|v| *v > 1)
    else {
        return;
    };
    // SAFETY: getpgid only queries the validated positive PID.
    let is_leader = unsafe { libc::getpgid(pid) } == pid;
    if is_leader
        && let Some(expected) = r.process_started_at.as_deref()
        && has_fingerprint(pid, expected)
    {
        // SAFETY: the process group leader matches the recorded process identity.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
}
fn channels(command: &mut Command, pty: bool) -> crate::EngineResult<(File, Option<File>)> {
    if pty {
        let mut master = -1;
        let mut slave = -1;
        // SAFETY: master and slave are writable descriptors and null selects the PTY defaults.
        if unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } != 0
        {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: successful openpty transfers ownership of both fresh descriptors.
        let read = unsafe { File::from_raw_fd(master) };
        // SAFETY: slave is the second fresh descriptor returned by openpty.
        let child = unsafe { File::from_raw_fd(slave) };
        rustix::io::fcntl_setfd(&read, rustix::io::FdFlags::CLOEXEC)?;
        rustix::io::fcntl_setfd(&child, rustix::io::FdFlags::CLOEXEC)?;
        command
            .stdin(child.try_clone()?)
            .stdout(child.try_clone()?)
            .stderr(child);
        // SAFETY: only async-signal-safe syscalls run between fork and exec.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let write = read.try_clone()?;
        Ok((read, Some(write)))
    } else {
        let (read, write) = UnixStream::pair()?;
        let child = File::from(OwnedFd::from(write));
        command
            .stdin(Stdio::null())
            .stdout(child.try_clone()?)
            .stderr(child)
            .process_group(0);
        Ok((File::from(OwnedFd::from(read)), None))
    }
}
pub(super) fn run(e: &Engine, r: &JobRecord) -> crate::EngineResult<(ExitStatus, JobOutput)> {
    let jobs = &e.inner.jobs;
    let id = r
        .job_id
        .as_deref()
        .ok_or_else(|| crate::invalid("Missing job id."))?;
    let dir = jobs.dir.join(id);
    let cwd = r
        .cwd
        .as_deref()
        .ok_or_else(|| crate::invalid("Missing job working folder."))?;
    let mut cmd = Command::new(if Path::new("/bin/bash").is_file() {
        "/bin/bash"
    } else {
        "/bin/sh"
    });
    let source = r
        .command
        .as_deref()
        .ok_or_else(|| crate::invalid("Missing job command."))?;
    if source.len() < 64 * 1024 {
        cmd.args(["-c", source]);
    } else {
        let file = dir.join("command.sh");
        store::atomic(&file, source.as_bytes())?;
        cmd.arg(file);
    }
    cmd.env("PATH", e.runtime_path()?)
        .current_dir(cwd)
        .env("AMPLEFILE_JOB_ID", id)
        .env("AMPLEFILE_CLI_STATE_DIR", &e.inner.store.base);
    let (mut pipe, input) = channels(&mut cmd, r.interactive.as_ref() == Some(&true))?;
    rustix::fs::fcntl_setfl(
        &pipe,
        rustix::fs::fcntl_getfl(&pipe)? | rustix::fs::OFlags::NONBLOCK,
    )?;
    #[cfg(target_os = "linux")]
    {
        let parent = std::process::id() as i32;
        // SAFETY: the child uses only syscalls and creates an error from static text on failure.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0
                    || libc::getppid() != parent
                {
                    return Err(io::Error::other("The job owner exited."));
                }
                Ok(())
            });
        }
    }
    let mut writer = job_output::Writer::new(&dir)?;
    let mut st = lock(&jobs.state);
    if st.live.get(id).is_none_or(|l| l.stop.is_some()) {
        return Err(crate::EngineError::with_kind(
            io::ErrorKind::Interrupted,
            "The job was stopped before its command ran.",
        ));
    }
    let mut proc = Group {
        child: cmd.spawn()?,
        reaped: false,
    };
    drop(cmd);
    // An interactive job owns a separate terminal session. Closing its PTY
    // master on Engine exit already delivers a hangup to that session.
    #[cfg(target_os = "macos")]
    let _owner_pipe = if input.is_none() {
        Some(crate::mac_owner::OwnerPipe::attach(&proc.child)?)
    } else {
        None
    };
    let pid = proc.child.id() as i32;
    let child_pid =
        Pid::from_raw(pid).ok_or_else(|| crate::invalid("Missing child process id."))?;
    let start = Instant::now();
    let mut running = r.clone();
    running.state = "running".into();
    running.pid = i64::from(pid).into();
    running.process_started_at = fingerprint(pid).into();
    let at = stamp(now());
    running.started_at = at.clone().into();
    running.updated_at = at.into();
    jobs.save(&mut st, &running)?;
    st.live
        .get_mut(id)
        .ok_or_else(|| crate::invalid("The active job is missing."))?
        .input = input;
    drop(st);
    let mut terminated = false;
    let mut read_buf = [0; 16384];
    let mut serving_tail = String::new();
    let serving = regex::Regex::new(r"https?://(?:localhost|127\.0\.0\.1|\[::1\]):[0-9]{1,5}")
        .expect("The loopback URL pattern is a valid static regex");
    loop {
        let mut st = lock(&jobs.state);
        let mut dirty = false;
        for _ in 0..32 {
            match pipe.read(&mut read_buf) {
                Ok(0) => break,
                Ok(n) => {
                    writer.write(&read_buf[..n])?;
                    dirty = true;
                    if running.serving.as_ref().is_none() {
                        serving_tail.push_str(&String::from_utf8_lossy(&read_buf[..n]));
                        if let Some(m) = serving.find(&serving_tail) {
                            running.serving = m.as_str().into();
                        }
                        let cut = serving_tail
                            .floor_char_boundary(serving_tail.len().saturating_sub(256));
                        serving_tail.drain(..cut);
                    }
                }
                Err(err)
                    if err.kind() == io::ErrorKind::WouldBlock
                        || err.raw_os_error() == Some(libc::EIO) =>
                {
                    break;
                }
                Err(err) => return Err(err.into()),
            }
        }
        let live = st
            .live
            .get_mut(id)
            .ok_or_else(|| crate::invalid("The active job is missing."))?;
        if r.timeout_seconds
            .as_ref()
            .and_then(serde_json::Number::as_f64)
            .is_some_and(|seconds| start.elapsed().as_secs_f64() >= seconds)
        {
            live.stop.get_or_insert(("timeout", Instant::now()));
        }
        if let Some((_, since)) = live.stop {
            if !terminated {
                proc.signal(libc::SIGTERM);
                terminated = true;
            } else if since.elapsed() >= Duration::from_secs(5) {
                proc.signal(libc::SIGKILL);
            }
        }
        if dirty {
            running.output = writer.counters().into();
            st.records.insert(id.into(), running.clone());
            jobs.signal(&mut st);
        }
        drop(st);
        if waitid(
            rustix::process::WaitId::Pid(child_pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        )?
        .is_some()
        {
            // A retained group leader keeps the group id unavailable for reuse.
            proc.signal(libc::SIGKILL);
            let status = proc.child.wait()?;
            proc.reaped = true;
            let mut state = lock(&jobs.state);
            loop {
                match pipe.read(&mut read_buf) {
                    Ok(0) => break,
                    Ok(n) => writer.write(&read_buf[..n])?,
                    Err(err)
                        if err.kind() == io::ErrorKind::WouldBlock
                            || err.raw_os_error() == Some(libc::EIO) =>
                    {
                        break;
                    }
                    Err(err) => return Err(err.into()),
                }
            }
            let counts = writer.counters();
            running.output = counts.clone().into();
            state.records.insert(id.into(), running);
            jobs.signal(&mut state);
            return Ok((status, counts));
        }
        let mut poll = libc::pollfd {
            fd: pipe.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll receives one initialized, writable pollfd.
        unsafe {
            libc::poll(&mut poll, 1, 100);
        }
        if poll.revents & libc::POLLHUP != 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod identity_tests {
    use super::*;

    #[test]
    fn stat_keeps_start_time_after_a_command_with_parentheses() {
        let mut stat = String::from("42 (a name) with ) chars) R");
        for field in 4..=23 {
            stat.push_str(&format!(" {field}"));
        }
        assert_eq!(start_ticks(&stat), Some(22));
        assert_eq!(start_ticks("42 (incomplete) S"), None);
    }

    #[test]
    fn process_fingerprint_matches_the_live_process_and_rejects_a_different_start() {
        let pid = i32::try_from(std::process::id()).expect("Linux PID fits i32");
        let expected = fingerprint(pid).expect("current process has a start time");
        assert!(has_fingerprint(pid, &expected));
        assert!(!has_fingerprint(pid, &format!("{expected}0")));
    }
}
