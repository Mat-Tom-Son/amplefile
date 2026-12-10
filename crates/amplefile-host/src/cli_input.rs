//! Bounded file-backed CLI input from the calling directory.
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
    File(InputPath),
}

#[derive(Deserialize, Serialize)]
pub struct InputPath {
    pub cwd: PathBuf,
    pub path: PathBuf,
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

#[derive(Clone, Copy)]
pub enum CliFile {
    Message,
    Instructions,
    Command,
    Summary,
    Question,
    Answer,
    Data,
}

impl CliFile {
    fn flag(self) -> &'static str {
        match self {
            Self::Message => "--message-file",
            Self::Instructions => "--instructions-file",
            Self::Command => "--command-file",
            Self::Summary => "--summary-file",
            Self::Question => "--question-file",
            Self::Answer => "--answer-file",
            Self::Data => "--data",
        }
    }

    const INSTRUCTION_UNITS: usize = 1024 * 1024;

    fn limit(self) -> usize {
        use amplefile_engine::limits::*;
        match self {
            Self::Message => 16 * 1024 * 1024,
            // Three bytes per UTF-16 unit cover the longest valid text.
            Self::Instructions => 3 * Self::INSTRUCTION_UNITS,
            Self::Command => COMMAND_BYTES,
            Self::Summary => SUMMARY_BYTES,
            Self::Question => QUESTION_BYTES,
            Self::Answer => ANSWER_BYTES,
            Self::Data => RESULT_DATA_BYTES,
        }
    }

    fn too_long(self) -> io::Error {
        let kb = self.limit() / 1024;
        let label = match self {
            Self::Message => {
                return invalid(format!("--message-file exceeds {} bytes.", self.limit()));
            }
            Self::Instructions => {
                return invalid(format!(
                    "--instructions-file must be at most {} characters.",
                    Self::INSTRUCTION_UNITS,
                ));
            }
            Self::Command => return invalid(format!("--command-file can be at most {kb} KiB.")),
            Self::Summary => "A result summary",
            Self::Question => "A question",
            Self::Answer => "An answer",
            Self::Data => return invalid("Result data can be at most 16 MiB."),
        };
        invalid(format!(
            "{label} may be at most {kb} KB of text. Settings → Automations → Limits shows this number."
        ))
    }

    pub fn read(self, path: &Path) -> crate::HostResult<String> {
        self.read_from(Path::new(""), path)
    }

    fn read_from(self, cwd: &Path, path: &Path) -> crate::HostResult<String> {
        let flag = self.flag();
        let unreadable = |error: io::Error| {
            if matches!(self, Self::Data) && error.kind() == io::ErrorKind::NotFound {
                io::Error::new(
                    error.kind(),
                    format!("--data @{}: file not found.", path.display()),
                )
            } else if matches!(self, Self::Message) {
                io::Error::other(error.to_string())
            } else {
                io::Error::new(
                    error.kind(),
                    format!(
                        "{flag} {}: the file could not be read. Supply a readable UTF-8 file by its absolute path or relative to the calling directory.",
                        path.display(),
                    ),
                )
            }
        };
        let absolute = cwd.join(path);
        let classify = |metadata: &std::fs::Metadata| {
            if metadata.is_file() {
                Ok(())
            } else if matches!(self, Self::Data) {
                Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("--data @{}: file not found.", path.display()),
                ))
            } else if metadata.is_dir() && !matches!(self, Self::Message) {
                Err(invalid(format!(
                    "{flag} names a directory. Choose a UTF-8 text file."
                )))
            } else {
                Err(invalid(format!("{flag} must name a regular file.")))
            }
        };
        use rustix::fs::{Mode, OFlags, open};
        #[cfg(target_os = "linux")]
        let pinned = {
            let file = File::from(
                open(&absolute, OFlags::PATH | OFlags::CLOEXEC, Mode::empty())
                    .map_err(|error| unreadable(error.into()))?,
            );
            classify(&file.metadata().map_err(unreadable)?)?;
            file
        };
        #[cfg(target_os = "linux")]
        let absolute = {
            use std::os::fd::AsRawFd;
            PathBuf::from(format!("/proc/self/fd/{}", pinned.as_raw_fd()))
        };
        #[cfg(not(target_os = "linux"))]
        classify(&std::fs::metadata(&absolute).map_err(unreadable)?)?;

        let file = File::from(
            open(
                &absolute,
                OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|error| unreadable(error.into()))?,
        );
        classify(&file.metadata().map_err(unreadable)?)?;
        let mut bytes = Vec::new();
        file.take(self.limit() as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        if bytes.len() > self.limit() {
            return Err(self.too_long().into());
        }
        let text = String::from_utf8(bytes).map_err(|_| {
            if matches!(self, Self::Message) {
                invalid("--message-file must be UTF-8.")
            } else {
                invalid(format!("{flag} {} must be UTF-8.", path.display()))
            }
        })?;
        if text.contains('\0') {
            return Err(invalid(format!(
                "{flag} {} contains unsupported control characters.",
                path.display()
            ))
            .into());
        }
        if matches!(self, Self::Instructions)
            && text
                .encode_utf16()
                .take(Self::INSTRUCTION_UNITS + 1)
                .count()
                > Self::INSTRUCTION_UNITS
        {
            return Err(self.too_long().into());
        }
        if !matches!(self, Self::Instructions | Self::Message | Self::Data)
            && text.trim().is_empty()
        {
            return Err(invalid(format!("{flag} {} is empty.", path.display())).into());
        }
        Ok(text)
    }
}

impl ActText {
    pub(crate) fn resolve_file(&mut self, input: CliFile) -> crate::HostResult<()> {
        if let Self::File(InputPath { cwd, path }) = self {
            *self = Self::Inline(input.read_from(cwd, path)?);
        }
        Ok(())
    }

    pub(crate) fn inline(&self) -> crate::HostResult<&str> {
        match self {
            Self::Inline(text) => Ok(text),
            Self::File(_) => {
                Err(invalid("Act text must be resolved before the command runs.").into())
            }
        }
    }
}

pub(crate) fn result_data(file: &InputPath) -> crate::HostResult<Value> {
    let text = CliFile::Data.read_from(&file.cwd, &file.path)?;
    serde_json::from_str(&text)
        .map_err(|_| {
            invalid(format!(
                "--data @{}: the file is not valid JSON.",
                file.path.display()
            ))
        })
        .map_err(crate::HostError::from)
}
