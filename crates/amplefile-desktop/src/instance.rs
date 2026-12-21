use super::*;
use amplefile_platform::OpenTarget;
use rustix::fs::{FlockOperation, flock};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        net::UnixListener,
    },
    sync::Arc,
    time::{Duration, Instant},
};

const FORWARD_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Server {
    #[cfg(target_os = "macos")]
    pub launch_events: async_channel::Sender<Intent>,
    _lock: File,
    path: PathBuf,
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub enum Intent {
    Folders(Vec<Vec<u8>>),
    Agent(Option<(i32, i32)>),
    NewWindow,
    Quit,
}
impl Intent {
    pub fn folders(paths: &[PathBuf]) -> Self {
        Self::Folders(
            paths
                .iter()
                .map(|p| p.as_os_str().as_bytes().to_vec())
                .collect(),
        )
    }
    pub fn targets(&self) -> Vec<OpenTarget> {
        let Self::Folders(paths) = self else {
            return Vec::new();
        };
        let paths = paths
            .iter()
            .map(|bytes| Path::new(std::ffi::OsStr::from_bytes(bytes)));
        OpenTarget::grouped(paths, false)
    }
    fn valid(&self) -> bool {
        match self {
            Self::Folders(paths) => {
                paths.len() <= 64
                    && paths
                        .iter()
                        .all(|p| Path::new(std::ffi::OsStr::from_bytes(p)).is_absolute())
            }
            _ => true,
        }
    }
    pub fn deliver(self, cx: &mut App) {
        match self {
            Self::Agent(at) => {
                if let Ok(s) = state_root() {
                    agent::toggle(s, at, cx)
                }
            }
            Self::NewWindow => cx.dispatch_action(&NewWindow),
            Self::Quit => cx.dispatch_action(&Quit),
            Self::Folders(_) => window_book::receive_targets(self.targets(), cx),
        }
    }
}
pub fn enter(
    state: &Path,
    intent: &Intent,
) -> io::Result<Option<(Arc<Server>, async_channel::Receiver<Intent>)>> {
    enter_with_timeout(state, intent, FORWARD_TIMEOUT)
}

fn enter_with_timeout(
    state: &Path,
    intent: &Intent,
    timeout: Duration,
) -> io::Result<Option<(Arc<Server>, async_channel::Receiver<Intent>)>> {
    let dir = state.join("native-window");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .mode(0o600)
        .read(true)
        .write(true)
        .open(dir.join("window.lock"))?;
    #[cfg(not(target_os = "linux"))]
    let (path, address) = {
        let md = lock.metadata()?;
        let rendezvous = PathBuf::from("/tmp").join(format!("amplefile-window-{}", md.uid()));
        match std::fs::DirBuilder::new().mode(0o700).create(&rendezvous) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        let r = std::fs::symlink_metadata(&rendezvous)?;
        if !r.is_dir() || r.uid() != md.uid() || r.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Window socket directory must be private",
            ));
        }
        let path = rendezvous.join(format!("{:x}-{:x}.sock", md.dev(), md.ino()));
        (path.clone(), path)
    };
    // Linux can bind through an open directory, keeping long profiles below
    // sockaddr_un's path limit without a predictable directory in shared /tmp.
    #[cfg(target_os = "linux")]
    let (path, address, _directory) = {
        use rustix::fs::{Mode, OFlags, open};
        use std::os::fd::AsRawFd;

        let rendezvous = dir.join("instance");
        match std::fs::DirBuilder::new().mode(0o700).create(&rendezvous) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        let directory = File::from(open(
            &rendezvous,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        let meta = directory.metadata()?;
        if meta.uid() != nix::unistd::Uid::effective().as_raw() || meta.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Window socket directory must be private",
            ));
        }
        let address = PathBuf::from(format!(
            "/proc/self/fd/{}/window.sock",
            directory.as_raw_fd()
        ));
        (rendezvous.join("window.sock"), address, directory)
    };
    if !lock_or_forward(&lock, &address, intent, timeout)? {
        return Ok(None);
    }
    if std::fs::symlink_metadata(&path).is_ok() {
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&address)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = async_channel::bounded(32);
    #[cfg(target_os = "macos")]
    let launch_events = tx.clone();
    std::thread::Builder::new()
        .name("AmpleFile window requests".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut bytes = Vec::new();
                let valid = (&mut stream)
                    .take(256 * 1024 + 1)
                    .read_to_end(&mut bytes)
                    .is_ok()
                    && bytes.len() <= 256 * 1024;
                let intent = valid
                    .then(|| {
                        serde_json::from_slice::<Intent>(&bytes).ok().or_else(|| {
                            serde_json::from_slice::<Vec<Vec<u8>>>(&bytes)
                                .ok()
                                .map(Intent::Folders)
                        })
                    })
                    .flatten();
                let ok = intent
                    .filter(Intent::valid)
                    .is_some_and(|intent| enqueue(&tx, intent));
                let _ = stream.write_all(&[u8::from(ok)]);
                if tx.is_closed() {
                    break;
                }
            }
        })?;
    Ok(Some((
        Arc::new(Server {
            _lock: lock,
            path,
            #[cfg(target_os = "macos")]
            launch_events,
        }),
        rx,
    )))
}

fn enqueue(queue: &async_channel::Sender<Intent>, mut intent: Intent) -> bool {
    let deadline = Instant::now() + FORWARD_TIMEOUT;
    loop {
        match queue.try_send(intent) {
            Ok(()) => return true,
            Err(async_channel::TrySendError::Full(pending)) if Instant::now() < deadline => {
                intent = pending;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return false,
        }
    }
}

fn lock_or_forward(
    lock: &File,
    address: &Path,
    intent: &Intent,
    timeout: Duration,
) -> io::Result<bool> {
    let deadline = Instant::now() + timeout;
    let timeout_error = || {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "The running AmpleFile window did not acknowledge this launch. Check the open window and try again.",
        )
    };
    let remaining = || {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|time| !time.is_zero())
            .ok_or_else(timeout_error)
    };
    let mut socket = loop {
        match flock(lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(true),
            Err(error) if error == rustix::io::Errno::WOULDBLOCK => {}
            Err(error) => return Err(error.into()),
        }
        match amplefile_platform::unix_socket::try_connect(address) {
            Ok(socket) => break socket,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::ConnectionRefused
                        | io::ErrorKind::WouldBlock
                ) =>
            {
                // A lock holder can disappear before binding the socket.
                std::thread::sleep(Duration::from_millis(30).min(remaining()?));
            }
            Err(error) => return Err(error),
        }
    };
    socket.set_write_timeout(Some(Duration::from_secs(3).min(remaining()?)))?;
    // Finish encoding before the first write so a short request can go
    // out in one write. The receiver still accepts fragmented requests.
    socket.write_all(&serde_json::to_vec(intent)?)?;
    socket.shutdown(std::net::Shutdown::Write)?;
    // A valid launch waits for space under the same deadline as connecting.
    amplefile_platform::unix_socket::set_read_timeout(&socket, remaining()?)?;
    let mut ack = [0; 1];
    socket.read_exact(&mut ack).map_err(|error| {
        if matches!(
            error.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ) {
            timeout_error()
        } else {
            error
        }
    })?;
    if ack != [1] {
        let request = match intent {
            Intent::Quit => "quit",
            Intent::NewWindow => "open a new window",
            Intent::Agent(_) => "toggle the AmpleFile Agent",
            Intent::Folders(_) => "open the selected items",
        };
        return Err(io::Error::other(format!(
            "The running window did not accept the request to {request}."
        )));
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_window_requests_arrive_once_and_a_refused_quit_names_the_action() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let (_server, queue) = enter(tmp.path(), &Intent::NewWindow)?.expect("first desktop");
        for _ in 0..128 {
            assert!(enter(tmp.path(), &Intent::Quit)?.is_none());
            assert!(matches!(queue.try_recv(), Ok(Intent::Quit)));
            assert!(queue.is_empty());
        }
        queue.close();
        let error = enter(tmp.path(), &Intent::Quit)
            .err()
            .expect("window has closed");
        assert!(error.to_string().contains("quit"));
        Ok(())
    }

    #[test]
    fn a_busy_primary_queues_another_real_launch() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let (primary, queue) = enter(tmp.path(), &Intent::NewWindow)?.expect("first desktop");
        let fill = || enter(tmp.path(), &Intent::NewWindow);
        for _ in 0..32 {
            assert!(fill()?.is_none());
        }
        let profile = tmp.path().to_owned();
        let (done, finished) = std::sync::mpsc::channel();
        let secondary = std::thread::spawn(move || {
            let result = enter(&profile, &Intent::Agent(Some((42, 16))));
            let _ = done.send(result.map(|primary| primary.is_none()));
        });
        let early = finished.recv_timeout(Duration::from_secs(4));
        // Make space even if the assertion below reports a regression.
        assert!(matches!(queue.recv_blocking(), Ok(Intent::NewWindow)));
        secondary.join().expect("secondary launch panicked");
        assert!(matches!(
            early,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ));
        assert!(
            finished
                .recv_timeout(Duration::from_secs(2))
                .expect("forwarded launch reply")?
        );
        for _ in 0..31 {
            assert!(matches!(queue.recv_blocking(), Ok(Intent::NewWindow)));
        }
        assert!(matches!(
            queue.recv_blocking(),
            Ok(Intent::Agent(Some((42, 16))))
        ));
        queue.close();
        assert!(fill().is_err());
        drop(primary);
        Ok(())
    }

    #[test]
    fn a_wedged_primary_reports_a_launch_timeout() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let (_primary, queue) = enter(tmp.path(), &Intent::NewWindow)?.expect("first desktop");
        for _ in 0..32 {
            assert!(enter(tmp.path(), &Intent::NewWindow)?.is_none());
        }
        let (done, result) = std::sync::mpsc::channel();
        let profile = tmp.path().to_owned();
        let launch = std::thread::spawn(move || {
            let _ = done.send(enter_with_timeout(
                &profile,
                &Intent::NewWindow,
                Duration::from_millis(200),
            ));
        });
        let timed = result.recv_timeout(Duration::from_secs(2));
        queue.close();
        launch.join().expect("secondary launch panicked");
        let error = timed
            .expect("wedged primary must return a launch error")
            .err()
            .expect("the full queue must not acknowledge this launch");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(
            error
                .to_string()
                .contains("did not acknowledge this launch")
        );
        Ok(())
    }
}
