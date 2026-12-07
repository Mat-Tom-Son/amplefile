use crate::invalid;
use serde::{Deserialize, Serialize};
use std::{
    env,
    ffi::OsStr,
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum Harness {
    #[serde(rename = "claudeAgent")]
    ClaudeCode,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "antigravity")]
    Antigravity,
    #[serde(rename = "copilot")]
    Copilot,
    #[serde(rename = "pi")]
    Pi,
}
impl Harness {
    pub const ALL: [Self; 5] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Antigravity,
        Self::Copilot,
        Self::Pi,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claudeAgent",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Copilot => "copilot",
            Self::Pi => "pi",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Copilot => "GitHub Copilot",
            Self::Pi => "Pi",
        }
    }
    pub fn executable(self) -> Option<PathBuf> {
        let program = match self {
            Self::ClaudeCode => "claude",
            Self::Antigravity => "agy",
            _ => self.id(),
        };
        resolve(OsStr::new(program)).or_else(|| {
            (self == Self::Antigravity)
                .then(|| resolve(OsStr::new("antigravity-acp")))
                .flatten()
        })
    }
    /// An executable is on PATH. Sign-in and a working protocol are separate checks.
    pub fn available(self) -> bool {
        self.executable().is_some()
    }
}
impl FromStr for Harness {
    type Err = io::Error;
    fn from_str(s: &str) -> io::Result<Self> {
        if s == "claude" {
            return Ok(Self::ClaudeCode);
        }
        Self::ALL
            .into_iter()
            .find(|h| h.id() == s)
            .ok_or_else(|| invalid(format!("Unknown AI agent app: {s}")))
    }
}
pub fn resolve(program: &OsStr) -> Option<PathBuf> {
    let path = Path::new(program);
    if path.is_absolute() {
        return executable(path).then(|| path.to_owned());
    }
    if path.components().count() != 1 {
        return None;
    }
    env::split_paths(&env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(path))
        .find(|p| executable(p))
}
fn executable(p: &Path) -> bool {
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
