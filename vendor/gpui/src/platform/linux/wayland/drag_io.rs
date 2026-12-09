// Modified by AmpleFile. See PATCHES.md.

use futures::{AsyncWriteExt as _, future, pin_mut};
use std::{io, os::fd::OwnedFd, time::Duration};

pub(super) async fn write_drop(fd: OwnedFd, bytes: &[u8], deadline: Duration) -> io::Result<()> {
    let mut stream = smol::Async::new(std::fs::File::from(fd))?;
    let write = stream.write_all(bytes);
    let timeout = smol::Timer::after(deadline);
    pin_mut!(write, timeout);
    match future::select(write, timeout).await {
        future::Either::Left((result, _)) => result,
        future::Either::Right(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "drag write timed out",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    #[test]
    fn five_thousand_paths_time_out_when_receiver_never_reads() -> io::Result<()> {
        let (reader, writer) = io::pipe()?;
        let uri_list: String = (0..5000)
            .map(|i| {
                format!("file:///drag/connected-folder/long%20nested%20path/file-{i:04}.txt\r\n")
            })
            .collect();
        let result = smol::block_on(write_drop(
            writer.into(),
            uri_list.as_bytes(),
            Duration::from_millis(50),
        ));
        assert_eq!(
            result.expect_err("the receiver left the pipe full").kind(),
            io::ErrorKind::TimedOut
        );
        let mut partial = Vec::new();
        let count = std::fs::File::from(OwnedFd::from(reader)).read_to_end(&mut partial)?;
        assert!((1..uri_list.len()).contains(&count));
        assert!(uri_list.as_bytes().starts_with(&partial));
        Ok(())
    }
}
