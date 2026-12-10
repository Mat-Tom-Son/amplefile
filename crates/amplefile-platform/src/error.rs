amplefile_core::backend_error!(PlatformError, Core(amplefile_core::CoreError));

pub type PlatformResult<T> = Result<T, PlatformError>;

impl From<rustix::io::Errno> for PlatformError {
    fn from(error: rustix::io::Errno) -> Self {
        Self::Io(error.into())
    }
}

impl From<std::ffi::NulError> for PlatformError {
    fn from(error: std::ffi::NulError) -> Self {
        Self::Io(error.into())
    }
}

#[cfg(target_os = "linux")]
impl From<serde_json::Error> for PlatformError {
    fn from(error: serde_json::Error) -> Self {
        Self::Io(error.into())
    }
}

#[cfg(target_os = "linux")]
impl From<tempfile::PersistError> for PlatformError {
    fn from(error: tempfile::PersistError) -> Self {
        Self::Io(error.error)
    }
}
