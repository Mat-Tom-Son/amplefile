//! Discover the Engine through the private profile and authenticate every peer
//! before writing a request. Keep Linux addresses short by opening the socket
//! directory by descriptor.
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
};

const LOCATION: &str = "socket-path";
const PROFILE_SOCKET: &str = "engine.sock";

fn uid() -> libc::uid_t {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() }
}

fn private_owner(
    metadata: &fs::Metadata,
    expected: libc::uid_t,
    path: &Path,
) -> crate::HostResult<()> {
    if metadata.is_dir() && metadata.uid() == expected && metadata.mode() & 0o077 == 0 {
        Ok(())
    } else {
        Err(crate::HostError::with_kind(
            io::ErrorKind::PermissionDenied,
            format!(
                "Engine state needs a private directory owned by this user: {}",
                path.display()
            ),
        ))
    }
}

fn open_private(path: &Path) -> crate::HostResult<File> {
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    private_owner(&dir.metadata()?, uid(), path)?;
    Ok(dir)
}

pub(super) fn private_directory(path: &Path) -> crate::HostResult<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    open_private(path).map(|_| ())
}

pub(super) fn state_directory(root: &Path) -> crate::HostResult<PathBuf> {
    Ok(root.canonicalize()?.join("native-host"))
}

fn descriptor_path(directory: &File, _path: &Path) -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = directory;
        _path.to_owned()
    }
}

#[derive(Clone)]
pub(super) struct Endpoint {
    path: PathBuf,
}

impl Endpoint {
    pub(super) fn listen(state: &Path) -> crate::HostResult<(Self, UnixListener)> {
        #[cfg(target_os = "linux")]
        let runtime = env::var_os("XDG_RUNTIME_DIR");
        #[cfg(target_os = "macos")]
        let runtime = env::var_os("TMPDIR");
        let runtime = runtime
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .and_then(|path| path.canonicalize().ok())
            .filter(|path| open_private(path).is_ok());

        let path = if let Some(runtime) = runtime {
            let directory = runtime.join(amplefile_core::identity::CLI_COMMAND);
            private_directory(&directory)?;
            let profile = state
                .parent()
                .ok_or_else(|| io::Error::other("Missing Engine profile"))?;
            let hash = format!("{:x}", Sha256::digest(profile.as_os_str().as_bytes()));
            #[cfg(target_os = "macos")]
            let name = format!("{}.sock", &hash[..24]);
            #[cfg(not(target_os = "macos"))]
            let name = format!("{}.sock", &hash[..40]);
            directory.join(name)
        } else {
            state.join(PROFILE_SOCKET)
        };
        let endpoint = Self { path };
        let listener = endpoint.bind()?;
        Ok((endpoint, listener))
    }

    pub(super) fn window(&self) -> Self {
        Self {
            path: self.path.with_extension("window.sock"),
        }
    }

    pub(super) fn prefer_window(self) -> crate::HostResult<Self> {
        let window = self.window();
        match window.at_address(|address| fs::symlink_metadata(address)) {
            Ok(_) => Ok(window),
            // A preview Engine from the previous build can still be running.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(self),
            Err(error) => Err(error),
        }
    }

    pub(super) fn bind(&self) -> crate::HostResult<UnixListener> {
        self.at_address(|address| {
            match fs::symlink_metadata(address) {
                Ok(meta) if !meta.file_type().is_socket() => {
                    return Err(io::Error::other("Engine socket path is occupied"));
                }
                Ok(_) => fs::remove_file(address)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            let listener = UnixListener::bind(address)?;
            fs::set_permissions(address, fs::Permissions::from_mode(0o600))?;
            Ok(listener)
        })
    }

    pub(super) fn publish(&self, state: &Path) -> crate::HostResult<()> {
        let temporary = state.join(format!("socket-{}", uuid::Uuid::new_v4()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&temporary)?;
        let result = (|| {
            file.write_all(self.path.as_os_str().as_bytes())?;
            fs::rename(&temporary, state.join(LOCATION))
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result.map_err(Into::into)
    }

    pub(super) fn locate(state: &Path) -> crate::HostResult<Self> {
        let dir = open_private(state)?;
        let actual = descriptor_path(&dir, state).join(LOCATION);
        let mut bytes = Vec::new();
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(actual)?
            .take(4097)
            .read_to_end(&mut bytes)?;
        let path = PathBuf::from(OsString::from_vec(bytes));
        if !path.is_absolute() || path.as_os_str().as_bytes().len() > 4096 {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::InvalidData,
                "Invalid Engine socket location",
            ));
        }
        Ok(Self { path })
    }

    fn at_address<T>(
        &self,
        use_address: impl FnOnce(&Path) -> io::Result<T>,
    ) -> crate::HostResult<T> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("Missing socket directory"))?;
        let name = self
            .path
            .file_name()
            .ok_or_else(|| io::Error::other("Missing socket name"))?;
        if name != OsStr::new(PROFILE_SOCKET) {
            let runtime = parent
                .parent()
                .ok_or_else(|| io::Error::other("Missing runtime directory"))?;
            open_private(runtime)?;
        }
        let dir = open_private(parent)?;
        use_address(&descriptor_path(&dir, parent).join(name)).map_err(Into::into)
    }

    pub(super) fn connect(&self) -> crate::HostResult<UnixStream> {
        self.at_address(|address| {
            let stream = amplefile_platform::unix_socket::try_connect(address)?;
            verify_peer(&stream, uid())?;
            Ok(stream)
        })
    }

    pub(super) fn remove(&self, state: &Path) {
        let _ = fs::remove_file(state.join(LOCATION));
        self.remove_socket();
    }

    pub(super) fn remove_socket(&self) {
        let _ = self.at_address(|address| fs::remove_file(address));
    }
}

fn verify_peer(stream: &UnixStream, expected: libc::uid_t) -> crate::HostResult<()> {
    if peer_uid(stream)? == expected {
        Ok(())
    } else {
        Err(crate::HostError::with_kind(
            io::ErrorKind::PermissionDenied,
            "Engine socket peer belongs to another user",
        ))
    }
}

#[cfg(target_os = "linux")]
fn peer_uid(stream: &UnixStream) -> crate::HostResult<libc::uid_t> {
    let mut credentials = std::mem::MaybeUninit::<libc::ucred>::uninit();
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the live socket and output buffer are valid for getsockopt.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            credentials.as_mut_ptr().cast(),
            &mut length,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error().into());
    }
    if length as usize != std::mem::size_of::<libc::ucred>() {
        return Err(crate::HostError::with_kind(
            io::ErrorKind::InvalidData,
            "Invalid Engine peer credentials",
        ));
    }
    // SAFETY: getsockopt wrote a complete ucred, as checked above.
    Ok(unsafe { credentials.assume_init() }.uid)
}

#[cfg(target_os = "macos")]
fn peer_uid(stream: &UnixStream) -> crate::HostResult<libc::uid_t> {
    let (mut user, mut group) = (0, 0);
    // SAFETY: the live socket and both output pointers are valid for getpeereid.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut user, &mut group) } == 0 {
        Ok(user)
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_foreign_owner_and_unprivate_directory() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let parent = temp.path().join("endpoint");
        private_directory(&parent)?;
        assert_eq!(
            private_owner(&fs::metadata(&parent)?, uid() ^ 1, &parent)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied,
        );
        let endpoint = Endpoint {
            path: parent.join(PROFILE_SOCKET),
        };
        let _listener = endpoint.at_address(|address| UnixListener::bind(address))?;
        endpoint.connect()?;
        for mode in [0o720, 0o702] {
            fs::set_permissions(&parent, fs::Permissions::from_mode(mode))?;
            assert_eq!(
                endpoint.connect().unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o700))
    }

    #[test]
    fn rejects_a_peer_uid_different_from_the_expected_uid() -> io::Result<()> {
        let (stream, _peer) = UnixStream::pair()?;
        verify_peer(&stream, uid())?;
        assert_eq!(
            verify_peer(&stream, uid() ^ 1).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn connects_to_a_socket_in_a_long_profile_path() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let parent = temp.path().join("long-profile-".repeat(16));
        private_directory(&parent)?;
        let endpoint = Endpoint {
            path: parent.join(PROFILE_SOCKET),
        };
        let listener = endpoint.at_address(|address| UnixListener::bind(address))?;
        endpoint.publish(&parent)?;
        let _client = Endpoint::locate(&parent)?.connect()?;
        listener.accept()?;
        endpoint.remove(&parent);
        assert!(!parent.join(LOCATION).exists());
        assert!(!endpoint.path.exists());
        Ok(())
    }
}
