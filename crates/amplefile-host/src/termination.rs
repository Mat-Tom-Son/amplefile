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
        // send is async-signal-safe. The process owns the sender for its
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

pub fn watch_termination(notify: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let (mut receiver, sender) = UnixStream::pair()?;
    let fd = sender.as_raw_fd();
    SENDER
        .set(sender)
        .map_err(|_| io::Error::other("SIGTERM is already watched."))?;
    SEND_FD.store(fd, Ordering::Relaxed);
    // sigaction is the only process-wide state changed by this bridge.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = term as *const () as usize;
    action.sa_flags = libc::SA_RESTART;
    unsafe {
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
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
