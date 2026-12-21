use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketType};
use std::{io, os::unix::net::UnixStream, path::Path};

/// Darwin rejects SO_RCVTIMEO once the writer has closed its socket, even
/// when the entire reply is still queued. Only allow a read without changing
/// the timeout if the next read can return data or EOF immediately.
pub fn set_read_timeout(stream: &UnixStream, timeout: std::time::Duration) -> io::Result<()> {
    let result = stream.set_read_timeout(Some(timeout));
    #[cfg(target_os = "macos")]
    if !timeout.is_zero()
        && let Err(error) = &result
        && error.raw_os_error() == Some(rustix::io::Errno::INVAL.raw_os_error())
    {
        use net::RecvFlags;
        if net::recv(
            stream,
            &mut [0u8; 1][..],
            RecvFlags::PEEK | RecvFlags::DONTWAIT,
        )
        .is_ok()
        {
            return Ok(());
        }
    }
    result
}

#[test]
fn a_fast_peer_can_close_before_the_reader_arms_its_timeout() -> io::Result<()> {
    use std::{
        io::{Read, Write},
        time::Duration,
    };
    let (mut tx, mut rx) = UnixStream::pair()?;
    tx.write_all(b"ok")?;
    drop(tx);
    let mut body = [0; 2];
    set_read_timeout(&rx, Duration::from_secs(1))?;
    rx.read_exact(&mut body)?;
    assert_eq!(&body, b"ok");
    set_read_timeout(&rx, Duration::from_secs(1))?;
    assert_eq!(rx.read(&mut body)?, 0);
    assert!(set_read_timeout(&rx, Duration::ZERO).is_err());
    Ok(())
}

/// Try the listener's backlog once. The returned stream uses blocking I/O.
pub fn try_connect(path: &Path) -> io::Result<UnixStream> {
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
