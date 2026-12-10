//! SIGTERM arrives on an arbitrary thread. Wake a normal Rust thread so the
//! recipient can use the same save-and-stop path as the Quit action.
use std::{
    io::{self, Read},
    os::{fd::AsRawFd, unix::net::UnixStream},
    sync::{
        OnceLock,
        atomic::{AtomicI32, Ordering},
    },
};

static SENDER: OnceLock<UnixStream> = OnceLock::new();
static SEND_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn term(_: libc::c_int) {
    let fd = SEND_FD.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte = 1u8;
        // SAFETY: send is async-signal-safe. The process owns the sender for its
        // lifetime, and the signal handler never waits or raises SIGPIPE.
        unsafe {
            libc::send(
                fd,
                std::ptr::from_ref(&byte).cast(),
                1,
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            );
        }
    }
}

pub fn watch_termination(notify: impl FnOnce() + Send + 'static) -> crate::HostResult<()> {
    let (mut receiver, sender) = UnixStream::pair()?;
    let fd = sender.as_raw_fd();
    SENDER
        .set(sender)
        .map_err(|_| io::Error::other("SIGTERM is already watched."))?;
    SEND_FD.store(fd, Ordering::Relaxed);
    // SAFETY: zero is a valid initial representation for sigaction, including an empty mask.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = term as *const () as usize;
    // The kernel restores the default disposition before invoking the
    // handler, so a second SIGTERM can end a stalled shutdown immediately.
    action.sa_flags = libc::SA_RESTART | libc::SA_RESETHAND;
    // SAFETY: the initialized action lives through the call and term is a C signal handler.
    unsafe {
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
    std::thread::Builder::new()
        .name("AmpleFile termination".into())
        .spawn(move || {
            if receiver.read_exact(&mut [0]).is_ok() {
                notify();
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env, io::Write, os::unix::process::ExitStatusExt, process::Command, sync::mpsc,
        time::Duration,
    };

    #[test]
    fn a_second_sigterm_terminates_after_the_first_notifies_shutdown() -> io::Result<()> {
        const CHILD: &str = "AMPLEFILE_TEST_SIGTERM_CHILD";
        const TEST: &str =
            "termination::tests::a_second_sigterm_terminates_after_the_first_notifies_shutdown";
        if env::var_os(CHILD).is_some() {
            let (send, receive) = mpsc::channel();
            watch_termination(move || {
                let _ = send.send(());
            })?;
            // SAFETY: this subprocess intentionally exercises its installed SIGTERM handler.
            assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
            receive
                .recv_timeout(Duration::from_secs(3))
                .expect("First signal notifies shutdown");
            io::stdout().write_all(b"shutdown notified\n")?;
            io::stdout().flush()?;
            // SAFETY: the isolated subprocess deliberately tests the restored SIGTERM disposition.
            unsafe { libc::raise(libc::SIGTERM) };
            panic!("The second SIGTERM must terminate this process");
        }

        let output = Command::new(env::current_exe()?)
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, "1")
            .output()?;
        assert!(String::from_utf8_lossy(&output.stdout).contains("shutdown notified"));
        assert_eq!(output.status.signal(), Some(libc::SIGTERM), "{output:?}");
        Ok(())
    }
}
