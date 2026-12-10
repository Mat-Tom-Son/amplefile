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

#[derive(Debug)]
enum CliFileProblem {
    TooLong(CliFile),
    DataMissing(PathBuf),
    Unreadable {
        input: CliFile,
        path: PathBuf,
        source: io::Error,
    },
    Directory(CliFile),
    NotFile(CliFile),
    NotUtf8(CliFile, PathBuf),
    ControlCharacters(CliFile, PathBuf),
    Empty(CliFile, PathBuf),
    Unresolved,
    InvalidJson(PathBuf),
}

impl CliFileProblem {
    fn kind(&self) -> io::ErrorKind {
        match self {
            Self::DataMissing(_) => io::ErrorKind::NotFound,
            Self::Unreadable {
                input: CliFile::Message,
                ..
            } => io::ErrorKind::Other,
            Self::Unreadable { source, .. } => source.kind(),
            _ => io::ErrorKind::InvalidInput,
        }
    }
}

impl std::fmt::Display for CliFileProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLong(input) => {
                let kb = input.limit() / 1024;
                let label = match input {
                    CliFile::Message => {
                        return write!(f, "--message-file exceeds {} bytes.", input.limit());
                    }
                    CliFile::Instructions => {
                        return write!(
                            f,
                            "--instructions-file must be at most {} characters.",
                            CliFile::INSTRUCTION_UNITS,
                        );
                    }
                    CliFile::Command => {
                        return write!(f, "--command-file can be at most {kb} KiB.");
                    }
                    CliFile::Data => return f.write_str("Result data can be at most 16 MiB."),
                    CliFile::Summary => "A result summary",
                    CliFile::Question => "A question",
                    CliFile::Answer => "An answer",
                };
                write!(
                    f,
                    "{label} may be at most {kb} KB of text. Settings → Automations → Limits shows this number."
                )
            }
            Self::DataMissing(path) => write!(f, "--data @{}: file not found.", path.display()),
            Self::Unreadable {
                input: CliFile::Message,
                source,
                ..
            } => source.fmt(f),
            Self::Unreadable { input, path, .. } => write!(
                f,
                "{} {}: the file could not be read. Supply a readable UTF-8 file by its absolute path or relative to the calling directory.",
                input.flag(),
                path.display(),
            ),
            Self::Directory(input) => write!(
                f,
                "{} names a directory. Choose a UTF-8 text file.",
                input.flag()
            ),
            Self::NotFile(input) => write!(f, "{} must name a regular file.", input.flag()),
            Self::NotUtf8(CliFile::Message, _) => f.write_str("--message-file must be UTF-8."),
            Self::NotUtf8(input, path) => {
                write!(f, "{} {} must be UTF-8.", input.flag(), path.display())
            }
            Self::ControlCharacters(input, path) => write!(
                f,
                "{} {} contains unsupported control characters.",
                input.flag(),
                path.display()
            ),
            Self::Empty(input, path) => write!(f, "{} {} is empty.", input.flag(), path.display()),
            Self::Unresolved => f.write_str("Act text must be resolved before the command runs."),
            Self::InvalidJson(path) => {
                write!(f, "--data @{}: the file is not valid JSON.", path.display())
            }
        }
    }
}

impl std::error::Error for CliFileProblem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unreadable { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<CliFileProblem> for crate::HostError {
    fn from(problem: CliFileProblem) -> Self {
        Self::with_kind(problem.kind(), problem)
    }
}

#[derive(Clone, Copy, Debug)]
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

    pub fn read(self, path: &Path) -> crate::HostResult<String> {
        self.read_from(Path::new(""), path)
    }

    fn read_from(self, cwd: &Path, path: &Path) -> crate::HostResult<String> {
        let unreadable = |source: io::Error| {
            if matches!(self, Self::Data) && source.kind() == io::ErrorKind::NotFound {
                CliFileProblem::DataMissing(path.into())
            } else {
                CliFileProblem::Unreadable {
                    input: self,
                    path: path.into(),
                    source,
                }
            }
        };
        let absolute = cwd.join(path);
        let classify = |metadata: &std::fs::Metadata| {
            if metadata.is_file() {
                Ok(())
            } else if matches!(self, Self::Data) {
                Err(CliFileProblem::DataMissing(path.into()))
            } else if metadata.is_dir() && !matches!(self, Self::Message) {
                Err(CliFileProblem::Directory(self))
            } else {
                Err(CliFileProblem::NotFile(self))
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
            return Err(CliFileProblem::TooLong(self).into());
        }
        let text =
            String::from_utf8(bytes).map_err(|_| CliFileProblem::NotUtf8(self, path.into()))?;
        if text.contains('\0') {
            return Err(CliFileProblem::ControlCharacters(self, path.into()).into());
        }
        if matches!(self, Self::Instructions)
            && text
                .encode_utf16()
                .take(Self::INSTRUCTION_UNITS + 1)
                .count()
                > Self::INSTRUCTION_UNITS
        {
            return Err(CliFileProblem::TooLong(self).into());
        }
        if !matches!(self, Self::Instructions | Self::Message | Self::Data)
            && text.trim().is_empty()
        {
            return Err(CliFileProblem::Empty(self, path.into()).into());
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
            Self::File(_) => Err(CliFileProblem::Unresolved.into()),
        }
    }
}

pub(crate) fn result_data(file: &InputPath) -> crate::HostResult<Value> {
    let text = CliFile::Data.read_from(&file.cwd, &file.path)?;
    serde_json::from_str(&text).map_err(|_| CliFileProblem::InvalidJson(file.path.clone()).into())
}
