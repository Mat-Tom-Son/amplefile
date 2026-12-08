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
    File { cwd: PathBuf, path: PathBuf },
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

fn read(
    absolute: &Path,
    path: &Path,
    flag: &str,
    limit: usize,
    too_long: &str,
) -> io::Result<String> {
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
            absolute,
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
    pub(crate) fn resolve_file(&mut self, flag: &str, noun: &str, limit: usize) -> io::Result<()> {
        let Self::File { cwd, path } = self else {
            return Ok(());
        };
        let too_long = format!(
            "{noun} may be at most {} KB of text. Settings → Automations → Limits shows this number.",
            limit / 1024,
        );
        let text = read(&cwd.join(&*path), path, flag, limit, &too_long)?;
        if text.contains('\0') {
            return Err(invalid(format!(
                "{flag} {} contains unsupported control characters.",
                path.display()
            )));
        }
        if text.trim().is_empty() {
            return Err(invalid(format!("{flag} {} is empty.", path.display())));
        }
        *self = Self::Inline(text);
        Ok(())
    }

    pub(crate) fn inline(&self) -> io::Result<&str> {
        match self {
            Self::Inline(text) => Ok(text),
            Self::File { .. } => Err(invalid(
                "Act text must be resolved before the command runs.",
            )),
        }
    }
}

pub(crate) fn result_data(path: &Path) -> io::Result<Value> {
    let text = read(
        path,
        path,
        "--data",
        amplefile_engine::limits::RESULT_DATA_BYTES,
        "Result data can be at most 16 MiB.",
    )?;
    serde_json::from_str(&text).map_err(|_| invalid("--data must contain valid JSON."))
}
