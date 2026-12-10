use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketType};
use std::{io, os::unix::net::UnixStream, path::Path};

/// Try the listener's backlog once. The returned stream uses blocking I/O.
pub fn try_connect(path: &Path) -> crate::PlatformResult<UnixStream> {
    #[cfg(target_os = "linux")]
    let socket = net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        net::SocketFlags::CLOEXEC | net::SocketFlags::NONBLOCK,
        None,
    )?;
    #[cfg(not(target_os = "linux"))]
    let socket = {
        let socket = net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
        rustix::io::fcntl_setfd(&socket, rustix::io::FdFlags::CLOEXEC)?;
        rustix::fs::fcntl_setfl(&socket, rustix::fs::OFlags::NONBLOCK)?;
        socket
    };
    net::connect(&socket, &SocketAddrUnix::new(path)?).map_err(|error| match error {
        rustix::io::Errno::WOULDBLOCK | rustix::io::Errno::INPROGRESS => io::Error::new(
            io::ErrorKind::WouldBlock,
            "The local socket queue is full. Try again.",
        ),
        error => error.into(),
    })?;
    let stream = UnixStream::from(socket);
    stream.set_nonblocking(false)?;
    Ok(stream)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn a_full_backlog_returns_busy_without_waiting_for_accept() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("socket");
    let listener = net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
    net::bind(&listener, &SocketAddrUnix::new(&path)?)?;
    net::listen(&listener, 1)?;
    let _queued = [try_connect(&path)?, try_connect(&path)?];
    let error = try_connect(&path).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    let _peer = net::accept(&listener)?;
    try_connect(&path)?;
    Ok(())
}
