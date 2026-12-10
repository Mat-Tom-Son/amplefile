//! Keep the released Electron app out of the profile while the Engine owns it.
use std::{
    fs::{self, File},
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

fn reclaim(state: &Path, hostname: &str) -> crate::HostResult<()> {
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
    for link in [socket, cookie, lock].into_iter().flatten() {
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
        let hostname = fs::read_to_string("/proc/sys/kernel/hostname")?;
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

#[cfg(test)]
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
