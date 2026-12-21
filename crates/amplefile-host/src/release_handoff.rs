//! Keep the released Electron app out of the profile while the Engine owns it.
#[cfg(target_os = "linux")]
use std::fs::File;
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::{
        fs::{MetadataExt, symlink},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const LOCK: &str = "SingletonLock";
const SOCKET: &str = "SingletonSocket";
const COOKIE: &str = "SingletonCookie";

// The Electron executable shared by the released linux-0.4.1 RPM and
// Electron 43.9.1 Linux x64. The GNU build ID also identifies an unlinked
// executable that is still running during an RPM replacement.
#[cfg(target_os = "linux")]
const RELEASED_ELF_NOTE: &[u8] = b"\x04\0\0\0\x14\0\0\0\x03\0\0\0GNU\0\x80\x9b\xd1\x97\xff\x27\x40\xb8\x5b\x82\x8a\xf8\x0c\xf5\x71\xf7\xd7\x81\x16\xfc";

fn inode(metadata: &fs::Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

struct Link {
    path: PathBuf,
    target: PathBuf,
    identity: (u64, u64),
}

impl Link {
    fn read(path: PathBuf) -> crate::HostResult<Option<Self>> {
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if !metadata.file_type().is_symlink() {
            return Err(in_use().into());
        }
        let target = fs::read_link(&path)?;
        Ok(Some(Self {
            path,
            target,
            identity: inode(&metadata),
        }))
    }

    fn publish(path: PathBuf, target: &Path) -> crate::HostResult<Self> {
        symlink(target, &path)?;
        Self::read(path)?
            .filter(|link| link.target == target)
            .ok_or_else(in_use)
            .map_err(Into::into)
    }

    fn remove(self) -> crate::HostResult<()> {
        match fs::symlink_metadata(&self.path) {
            Ok(metadata)
                if inode(&metadata) == self.identity
                    && fs::read_link(&self.path).is_ok_and(|target| target == self.target) =>
            {
                fs::remove_file(&self.path).map_err(Into::into)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
            Ok(_) => Err(in_use().into()),
        }
    }
}

fn in_use() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "Another AmpleFile app is using this profile. Quit it before opening this copy.",
    )
}

#[cfg(target_os = "linux")]
fn released_executable(pid: u32) -> crate::HostResult<bool> {
    let path = format!("/proc/{pid}/exe");
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let identity = inode(&file.metadata()?);
    let mut header = Vec::new();
    file.take(4096).read_to_end(&mut header)?;
    if !header.starts_with(b"\x7fELF")
        || !header
            .windows(RELEASED_ELF_NOTE.len())
            .any(|v| v == RELEASED_ELF_NOTE)
    {
        return Ok(false);
    }
    match fs::metadata(path) {
        Ok(metadata) => Ok(inode(&metadata) == identity),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(target_os = "macos")]
fn released_executable(pid: u32) -> crate::HostResult<bool> {
    let pid = i32::try_from(pid).map_err(|_| in_use())?;
    if pid <= 0 {
        return Err(in_use().into());
    }
    // SAFETY: signal 0 tests for a live process. Never send a signal to
    // the previous application or reclaim a lock on an ambiguous result.
    let exists = unsafe { libc::kill(pid, 0) } == 0;
    Ok(exists || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH))
}

#[cfg(target_os = "macos")]
fn mac_hostname() -> io::Result<String> {
    let mut name = [0u8; 256];
    // SAFETY: the system receives the actual capacity of this stack buffer.
    if unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let end = name
        .iter()
        .position(|b| *b == 0)
        .filter(|n| *n > 0)
        .ok_or_else(in_use)?;
    String::from_utf8(name[..end].to_vec()).map_err(|_| in_use())
}

fn inspect(state: &Path, hostname: &str) -> crate::HostResult<[Option<Link>; 3]> {
    let lock = Link::read(state.join(LOCK))?;
    let socket = Link::read(state.join(SOCKET))?;
    let cookie = Link::read(state.join(COOKIE))?;
    if let Some(link) = &socket {
        // The target is short enough for sockaddr_un even for long profiles.
        match UnixStream::connect(&link.target) {
            Ok(_) => return Err(in_use().into()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) => {}
            Err(error) => return Err(error.into()),
        }
    }
    if let Some(lock) = &lock {
        let (host, pid) = lock
            .target
            .to_str()
            .and_then(|target| target.rsplit_once('-'))
            .ok_or_else(in_use)?;
        let pid = pid
            .parse::<u32>()
            .ok()
            .filter(|pid| *pid > 0)
            .ok_or_else(in_use)?;
        if host != hostname || released_executable(pid)? {
            return Err(in_use().into());
        }
    }
    Ok([socket, cookie, lock])
}

// Avoid waiting through an Engine start timeout when another copy is known
// to own this profile. Only the Engine, under owner.lock, can reclaim it.
#[cfg(target_os = "macos")]
pub(super) fn check_mac_profile(state: &Path) -> crate::HostResult<()> {
    inspect(state, &mac_hostname()?).map(|_| ())
}

fn reclaim(state: &Path, hostname: &str) -> crate::HostResult<()> {
    for link in inspect(state, hostname)?.into_iter().flatten() {
        link.remove()?;
    }
    Ok(())
}

pub(super) struct ProfileLock {
    _private: tempfile::TempDir,
    path: PathBuf,
    links: Vec<Link>,
    stopping: Arc<AtomicBool>,
    receiver: Option<thread::JoinHandle<()>>,
}

impl ProfileLock {
    pub(super) fn acquire(state: &Path) -> crate::HostResult<Self> {
        #[cfg(target_os = "linux")]
        let hostname = fs::read_to_string("/proc/sys/kernel/hostname")?;
        #[cfg(target_os = "macos")]
        let hostname = mac_hostname()?;
        let hostname = hostname.trim();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match reclaim(state, hostname) {
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(50));
                }
                result => {
                    result?;
                    break;
                }
            }
        }
        let private = tempfile::Builder::new()
            .prefix("amplefile-singleton-")
            .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .tempdir_in("/tmp")?;
        let path = private.path().join(SOCKET);
        let listener = UnixListener::bind(&path)?;
        let cookie = PathBuf::from(uuid::Uuid::new_v4().to_string());
        symlink(&cookie, private.path().join(COOKIE))?;
        let mut guard = Self {
            _private: private,
            path,
            links: Vec::new(),
            stopping: Arc::new(AtomicBool::new(false)),
            receiver: None,
        };
        let stopping = Arc::clone(&guard.stopping);
        guard.receiver = Some(
            thread::Builder::new()
                .name("amplefile-profile-lock".into())
                .spawn(move || {
                    for mut stream in listener.incoming().flatten() {
                        if stopping.load(Ordering::Acquire) {
                            break;
                        }
                        // The Chromium socket consumes START and acknowledges without
                        // dispatching the old application's arguments into Rust.
                        let timeout = Some(Duration::from_secs(1));
                        let mut request = Vec::new();
                        if stream.set_read_timeout(timeout).is_ok()
                            && stream.set_write_timeout(timeout).is_ok()
                            && (&mut stream)
                                .take(32 * 1024)
                                .read_to_end(&mut request)
                                .is_ok()
                            && request.starts_with(b"START\0")
                        {
                            let _ = stream.write_all(b"ACK");
                        }
                    }
                })?,
        );
        // Publish the listener before the lock. Chromium tries the socket
        // first and may reclaim a same-host lock whose listener is absent.
        let owner = PathBuf::from(format!("{hostname}-{}", std::process::id()));
        for (name, target) in [(COOKIE, &cookie), (SOCKET, &guard.path), (LOCK, &owner)] {
            guard.links.push(Link::publish(state.join(name), target)?);
        }
        Ok(guard)
    }
}

impl Drop for ProfileLock {
    fn drop(&mut self) {
        while let Some(link) = self.links.pop() {
            let _ = link.remove();
        }
        self.stopping.store(true, Ordering::Release);
        let _ = UnixStream::connect(&self.path);
        if let Some(receiver) = self.receiver.take() {
            let _ = receiver.join();
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn same_name_process_without_the_released_inode_is_stale() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let executable = fixture.path().join("amplefile-desktop");
    fs::copy("/usr/bin/sleep", &executable)?;
    // Another test thread may fork while the copy is still open for writing;
    // exec then fails with "text file busy" until that child execs.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut process = loop {
        match std::process::Command::new(&executable).arg("20").spawn() {
            Err(error)
                if error.kind() == io::ErrorKind::ExecutableFileBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            result => break result?,
        }
    };
    let hostname = fs::read_to_string("/proc/sys/kernel/hostname")?;
    symlink(
        format!("{}-{}", hostname.trim(), process.id()),
        fixture.path().join(LOCK),
    )?;
    let reclaimed = reclaim(fixture.path(), hostname.trim());
    process.kill()?;
    process.wait()?;
    reclaimed?;
    assert!(Link::read(fixture.path().join(LOCK))?.is_none());
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn mac_releases_exclude_another_writer_and_answer_a_forwarded_launch() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let guard = ProfileLock::acquire(root.path())?;
        let result = check_mac_profile(root.path()).unwrap_err();
        assert_eq!(result.kind(), io::ErrorKind::WouldBlock);
        let mut stream = UnixStream::connect(root.path().join(SOCKET))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.write_all(b"START\0/tmp\0ignored\0")?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply)?;
        assert_eq!(reply, b"ACK");
        drop(guard);
        check_mac_profile(root.path())?;
        assert_eq!(fs::read_dir(root.path())?.count(), 0);
        Ok(())
    }

    #[test]
    fn mac_lock_recovery_requires_a_dead_local_owner() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join(LOCK);
        let hostname = mac_hostname()?;
        for target in [
            format!("{hostname}-{}", std::process::id()),
            format!("{hostname}-0"),
            format!("{hostname}-4294967295"),
            "other-computer-12".to_owned(),
            "malformed".to_owned(),
        ] {
            symlink(&target, &path)?;
            assert!(reclaim(root.path(), &hostname).is_err());
            assert_eq!(fs::read_link(&path)?, PathBuf::from(target));
            fs::remove_file(&path)?;
        }
        let mut owner = std::process::Command::new("/usr/bin/true").spawn()?;
        symlink(format!("{hostname}-{}", owner.id()), &path)?;
        owner.wait()?;
        check_mac_profile(root.path())?;
        assert!(path.is_symlink(), "preflight must be read-only");
        reclaim(root.path(), &hostname)?;
        assert!(!path.is_symlink());
        Ok(())
    }
}
