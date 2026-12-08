//! File-backed CLI input is opened by the host, using the caller's directory.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
pub enum ActText {
    Inline(String),
    File { path: PathBuf },
}

impl From<String> for ActText {
    fn from(text: String) -> Self {
        Self::Inline(text)
    }
}

impl From<&str> for ActText {
    fn from(text: &str) -> Self {
        Self::Inline(text.to_owned())
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn read(path: &Path, flag: &str, limit: usize, too_long: &str) -> io::Result<String> {
    let unreadable = |error: io::Error| {
        io::Error::new(
            error.kind(),
            format!(
                "{flag} {}: the file could not be read. Supply a readable UTF-8 file by its absolute path or relative to the calling directory.",
                path.display()
            ),
        )
    };
    // Avoid waiting for a writer when a caller accidentally names a FIFO.
    use rustix::fs::{Mode, OFlags, open};
    let file = File::from(
        open(
            path,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|error| unreadable(error.into()))?,
    );
    let metadata = file.metadata().map_err(unreadable)?;
    if metadata.is_dir() {
        return Err(invalid(format!(
            "{flag} names a directory. Choose a UTF-8 text file."
        )));
    }
    if !metadata.is_file() {
        return Err(invalid(format!("{flag} must name a regular file.")));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > limit {
        return Err(invalid(too_long));
    }
    String::from_utf8(bytes)
        .map_err(|_| invalid(format!("{flag} {} must be UTF-8.", path.display())))
}

impl ActText {
    pub(crate) fn resolve(self, flag: &str, limit: usize, too_long: &str) -> io::Result<String> {
        let path = match self {
            Self::Inline(text) => return Ok(text),
            Self::File { path } => path,
        };
        let text = read(&path, flag, limit, too_long)?;
        if text.contains('\0') {
            return Err(invalid(format!(
                "{flag} {} contains unsupported control characters.",
                path.display()
            )));
        }
        if text.trim().is_empty() {
            return Err(invalid(format!("{flag} {} is empty.", path.display())));
        }
        Ok(text)
    }
}

pub(crate) fn result_data(path: &Path) -> io::Result<Value> {
    let text = read(
        path,
        "--data",
        amplefile_engine::limits::RESULT_DATA_BYTES,
        "Result data can be at most 16 MiB.",
    )?;
    serde_json::from_str(&text).map_err(|_| invalid("--data must contain valid JSON."))
}
