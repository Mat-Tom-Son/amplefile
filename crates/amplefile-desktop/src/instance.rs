use super::*;
use rustix::fs::{FlockOperation, flock};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    sync::Arc,
    time::{Duration, Instant},
};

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
    pub fn paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Folders(paths) => paths
                .iter()
                .map(|p| PathBuf::from(std::ffi::OsString::from_vec(p.clone())))
                .collect(),
            _ => vec![],
        }
    }
    fn valid(&self) -> bool {
        match self {
            Self::Folders(v) => {
                v.len() <= 64 && self.paths().iter().all(|p| p.is_absolute() && p.is_dir())
            }
            _ => true,
        }
    }
    pub fn deliver(self, cx: &mut App) {
        match self {
            Self::Agent(at) => {
                if let Ok(s) = state_root() {
                    agent::open_at(s, at, cx)
                }
            }
            Self::NewWindow => cx.dispatch_action(&NewWindow),
            Self::Quit => cx.dispatch_action(&Quit),
            Self::Folders(_) => window_book::receive(self.paths(), cx),
        }
    }
}
pub fn enter(
    state: &Path,
    intent: &Intent,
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
    match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {}
        Err(e) if e == rustix::io::Errno::WOULDBLOCK => {
            let start = Instant::now();
            let mut socket = loop {
                match UnixStream::connect(&path) {
                    Ok(s) => break s,
                    Err(e) => {
                        if start.elapsed() >= Duration::from_secs(3) {
                            return Err(e);
                        }
                        std::thread::sleep(Duration::from_millis(30))
                    }
                }
            };
            socket.set_read_timeout(Some(Duration::from_secs(3)))?;
            socket.set_write_timeout(Some(Duration::from_secs(3)))?;
            serde_json::to_writer(&mut socket, intent)?;
            socket.shutdown(std::net::Shutdown::Write)?;
            let mut ack = [0; 1];
            socket.read_exact(&mut ack)?;
            if ack != [1] {
                return Err(io::Error::other(
                    "The running window could not open the folder.",
                ));
            }
            return Ok(None);
        }
        Err(e) => return Err(e.into()),
    }
    if std::fs::symlink_metadata(&path).is_ok() {
        std::fs::remove_file(&path)?;
    }
    let listener = UnixListener::bind(&path)?;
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
                    .is_some_and(|intent| tx.try_send(intent).is_ok());
                let _ = stream.write_all(&[u8::from(ok)]);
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
