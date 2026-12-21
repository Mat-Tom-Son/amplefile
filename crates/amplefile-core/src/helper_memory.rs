//! Memory budget for the disposable Mac document and PDF processes.
use std::{io, mem::MaybeUninit, thread, time::Duration};

fn peak_bytes() -> io::Result<u64> {
    let mut usage = MaybeUninit::<libc::rusage>::uninit();
    // SAFETY: getrusage initializes the whole structure on success.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded. Darwin reports peak resident bytes.
    Ok(unsafe { usage.assume_init() }.ru_maxrss as u64)
}

/// Only call from a helper process. Darwin rejects a finite RLIMIT_AS.
/// Check the high-water mark so a peak between two samples still counts.
pub fn watch_helper_memory(limit: u64) -> io::Result<()> {
    if peak_bytes()? > limit {
        return Err(io::ErrorKind::OutOfMemory.into());
    }
    thread::Builder::new()
        .name("Helper memory limit".into())
        .spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(10));
                if !matches!(peak_bytes(), Ok(bytes) if bytes <= limit) {
                    // Avoid process shutdown hooks or further allocation on exhaustion.
                    // SAFETY: this terminates only this disposable decoder process.
                    unsafe { libc::_exit(1) }
                }
            }
        })?;
    Ok(())
}

#[test]
fn refuses_to_decode_if_already_over_budget() {
    assert_eq!(
        watch_helper_memory(0).unwrap_err().kind(),
        io::ErrorKind::OutOfMemory
    );
}
