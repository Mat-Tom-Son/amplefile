//! Deadline and cancellation for the synchronous X11 protocol, including setup.
use std::{
    io::{self, IoSlice},
    os::fd::AsRawFd,
    time::{Duration, Instant},
};
use tokio::sync::watch;
use x11rb::{
    errors::{ConnectError, DisplayParsingError},
    reexports::x11rb_protocol::{parse_display, xauth},
    rust_connection::{DefaultStream, PollMode, RustConnection, Stream},
    utils::RawFdContainer,
};

pub(super) const TIMED_OUT: &str = "X11 timed out; its external effects are uncertain.";
const STOPPED: &str = "X11 was interrupted; its external effects are uncertain.";

#[derive(Clone, Debug)]
pub(super) struct Budget {
    deadline: Instant,
    stop: Option<watch::Receiver<bool>>,
}

impl Budget {
    pub(super) fn new(duration: Duration, stop: Option<watch::Receiver<bool>>) -> Self {
        Self {
            deadline: Instant::now() + duration,
            stop,
        }
    }

    fn remaining(&self) -> io::Result<Duration> {
        if self.stop.as_ref().is_some_and(|stop| *stop.borrow()) {
            return Err(io::Error::other(STOPPED));
        }
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, TIMED_OUT));
        }
        Ok(remaining)
    }
}

tokio::task_local! {
    pub(super) static ACTIVE: Budget;
}

#[derive(Debug)]
pub(super) struct BoundedStream {
    inner: DefaultStream,
    budget: Budget,
}

impl Stream for BoundedStream {
    fn poll(&self, mode: PollMode) -> io::Result<()> {
        let mut fd = libc::pollfd {
            fd: self.inner.as_raw_fd(),
            events: 0,
            revents: 0,
        };
        if mode.readable() {
            fd.events |= libc::POLLIN;
        }
        if mode.writable() {
            fd.events |= libc::POLLOUT;
        }
        loop {
            let remaining = self.budget.remaining()?;
            let interval = remaining.min(Duration::from_millis(50));
            // The descriptor belongs to the wrapped stream for the whole poll.
            // SAFETY: The wrapped stream owns the descriptor and fd is writable for one result.
            let result = unsafe { libc::poll(&mut fd, 1, interval.as_millis().max(1) as i32) };
            if result > 0 {
                return Ok(());
            }
            if result < 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }

    fn read(&self, buf: &mut [u8], fds: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.budget.remaining()?;
        self.inner.read(buf, fds)
    }

    fn write(&self, buf: &[u8], fds: &mut Vec<RawFdContainer>) -> io::Result<usize> {
        self.budget.remaining()?;
        self.inner.write(buf, fds)
    }

    fn write_vectored(
        &self,
        buf: &[IoSlice<'_>],
        fds: &mut Vec<RawFdContainer>,
    ) -> io::Result<usize> {
        self.budget.remaining()?;
        self.inner.write_vectored(buf, fds)
    }
}

pub(super) type BoundedConnection = RustConnection<BoundedStream>;

pub(super) fn connect() -> Result<(BoundedConnection, usize), ConnectError> {
    let display = parse_display::parse_display(None)?;
    let screen = usize::from(display.screen);
    let budget = ACTIVE
        .try_with(Budget::clone)
        .unwrap_or_else(|_| Budget::new(Duration::from_secs(15), None));
    let mut last = None;
    for address in display.connect_instruction() {
        // Computer Control owns the local desktop session. Remote TCP displays
        // cannot share its window ownership and accessibility guarantees.
        if !matches!(address, parse_display::ConnectAddress::Socket(_)) {
            continue;
        }
        budget.remaining()?;
        match DefaultStream::connect(&address) {
            Ok((inner, (family, address))) => {
                let (name, key) = xauth::get_auth(family, &address, display.display)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let stream = BoundedStream { inner, budget };
                let conn =
                    RustConnection::connect_to_stream_with_auth_info(stream, screen, name, key)?;
                return Ok((conn, screen));
            }
            Err(error) => last = Some(error),
        }
    }
    Err(last.map_or_else(
        || DisplayParsingError::Unknown.into(),
        ConnectError::IoError,
    ))
}

pub(super) fn uncertain(message: &str) -> bool {
    message.contains(TIMED_OUT) || message.contains(STOPPED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_stalled_setup_expires_and_a_fresh_connection_has_its_own_budget() -> io::Result<()> {
        let (first, _unresponsive_server) = UnixStream::pair()?;
        let (inner, _) = DefaultStream::from_unix_stream(first)?;
        let stream = BoundedStream {
            inner,
            budget: Budget::new(Duration::from_millis(30), None),
        };
        let error = RustConnection::connect_to_stream(stream, 0).unwrap_err();
        assert!(error.to_string().contains(TIMED_OUT));

        let (fresh, _server) = UnixStream::pair()?;
        let (inner, _) = DefaultStream::from_unix_stream(fresh)?;
        let (stop, cancel) = watch::channel(false);
        let stream = BoundedStream {
            inner,
            budget: Budget::new(Duration::from_secs(1), Some(cancel)),
        };
        stream.poll(PollMode::Writable)?;
        stop.send_replace(true);
        assert!(stream
            .poll(PollMode::Readable)
            .unwrap_err()
            .to_string()
            .contains(STOPPED));
        Ok(())
    }
}
