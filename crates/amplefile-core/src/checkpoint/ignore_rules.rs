use super::{ConnectedFolder, Scope, invalid};
use crate::portable::{atomic_json, json_at, optional};
use icu_collator::{Collator, options::CollatorOptions};
use regex::Regex;
use rustix::fs::{self, AtFlags, FileType, FlockOperation};
use serde::Serialize;
use std::{collections::HashSet, io, os::fd::OwnedFd, path::Path};

const FILE: &str = "ignore.json";
const MAX_BYTES: usize = 1024 * 1024;
const BUILT_IN: &[&str] = &[
    ".amplefile",
    ".work-fold",
    ".pi",
    ".DS_Store",
    "Thumbs.db",
    "~$*",
    ".~lock.*#",
];

#[derive(Default)]
pub(super) struct IgnoreRules(Vec<Rule>);

struct Rule {
    negated: bool,
    pattern: String,
    folder: bool,
    basename: bool,
    glob: Option<Regex>,
}

fn normalize_path(value: &str) -> String {
    let value = value.trim().replace('\\', "/");
    let mut path = value.as_str();
    while let Some(rest) = path.strip_prefix("./") {
        path = rest;
    }
    path.trim_matches('/').to_owned()
}

fn normalize_pattern(value: &str) -> Option<String> {
    let value = value.trim();
    let path = normalize_path(value.strip_prefix('!').unwrap_or(value));
    if path.is_empty() || path.contains("..") {
        return None;
    }
    let negated = if value.starts_with('!') { "!" } else { "" };
    let folder = if value.ends_with(['/', '\\']) {
        "/"
    } else {
        ""
    };
    Some(format!("{negated}{path}{folder}"))
}

impl Rule {
    fn compile(value: &str) -> crate::CoreResult<Self> {
        let negated = value.starts_with('!');
        let folder = value.ends_with('/');
        let pattern = value
            .strip_prefix('!')
            .unwrap_or(value)
            .trim_end_matches('/');
        let glob = if pattern.contains(['*', '?']) {
            let mut expression = String::from(r"\A");
            let mut chars = pattern.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '*' if chars.next_if_eq(&'*').is_some() => {
                        expression.push_str(r"[^\n\r\u{2028}\u{2029}]*");
                    }
                    '*' => expression.push_str("[^/]*"),
                    '?' => expression.push_str("[^/]"),
                    _ => expression.push_str(&regex::escape(c.encode_utf8(&mut [0; 4]))),
                }
            }
            expression.push_str(r"\z");
            Some(Regex::new(&expression).map_err(io::Error::other)?)
        } else {
            None
        };
        Ok(Self {
            negated,
            pattern: pattern.into(),
            folder,
            basename: !pattern.contains('/'),
            glob,
        })
    }

    fn matches(&self, path: &str) -> bool {
        let fits = |text| {
            self.glob
                .as_ref()
                .map_or_else(|| self.pattern == text, |glob| glob.is_match(text))
        };
        fits(path)
            || (self.folder
                && path
                    .strip_prefix(&self.pattern)
                    .is_some_and(|rest| rest.starts_with('/')))
            || (self.basename && path.split('/').any(fits))
    }
}

impl IgnoreRules {
    pub(super) fn new(patterns: &[String]) -> crate::CoreResult<Self> {
        BUILT_IN
            .iter()
            .copied()
            .chain(patterns.iter().map(String::as_str))
            .map(Rule::compile)
            .collect::<crate::CoreResult<Vec<_>>>()
            .map(Self)
            .map_err(Into::into)
    }

    pub(super) fn ignores(&self, path: &Path) -> bool {
        let Some(path) = path.to_str() else {
            return false;
        };
        // The walkers already build relative paths. Allocate only for input
        // that needs the release's whitespace or separator normalization.
        let normalized;
        let path = if path.trim() != path || path.starts_with("./") || path.contains('\\') {
            normalized = normalize_path(path);
            normalized.as_str()
        } else {
            path
        };
        !path.is_empty()
            && (crate::folder::path_reserved(Path::new(path))
                || self
                    .0
                    .iter()
                    .rev()
                    .find(|r| r.matches(path))
                    .is_some_and(|r| !r.negated))
    }
}

pub(super) fn read_patterns(
    folder_state: &OwnedFd,
    strict: bool,
) -> crate::CoreResult<Vec<String>> {
    let data = optional(json_at::<serde_json::Value>(folder_state, FILE, MAX_BYTES));
    let Some(data) = (if strict {
        data?
    } else {
        data.unwrap_or_default()
    }) else {
        return Ok(Vec::new());
    };
    let patterns = data["patterns"].as_array();
    if strict && patterns.is_none_or(|rows| rows.iter().any(|row| !row.is_string())) {
        return Err(invalid("Invalid Connected Folder ignore rules.").into());
    }
    Ok(patterns
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .filter_map(normalize_pattern)
        .take(500)
        .collect())
}

#[derive(Serialize)]
pub struct IgnoreUpdate {
    pub ignored: bool,
    pub paths: Vec<String>,
    pub patterns: Vec<String>,
}

pub fn set_ignored(
    state: &Path,
    folder: &ConnectedFolder,
    paths: &[String],
    ignored: bool,
) -> crate::CoreResult<IgnoreUpdate> {
    let mut seen = HashSet::new();
    let paths: Vec<_> = paths
        .iter()
        .map(|path| normalize_path(path))
        .filter(|path| !path.is_empty() && seen.insert(path.clone()))
        .take(100)
        .collect();
    if paths.is_empty() || paths.iter().any(|path| path == ".") {
        return Err(invalid("Choose at least one Connected Folder item.").into());
    }

    let scope = Scope::new(state, folder, true)?;
    let dir = scope
        .folder_state
        .as_ref()
        .ok_or_else(|| invalid("The Connected Folder profile is unavailable."))?;
    fs::flock(dir, FlockOperation::LockExclusive)?;
    let mut patterns = read_patterns(dir, false)?;
    for path in &paths {
        let (parent, name) = scope.parent(Path::new(path))?;
        let info =
            fs::statat(&parent, name.as_str(), AtFlags::SYMLINK_NOFOLLOW).map_err(|error| {
                if error == rustix::io::Errno::NOENT {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("Connected Folder item not found: {path}"),
                    )
                } else {
                    error.into()
                }
            })?;
        let kind = FileType::from_raw_mode(info.st_mode);
        if kind == FileType::Directory {
            scope.assert_own_dir(&crate::portable::child_dir(&parent, &name)?)?;
        }
        let pattern = if kind == FileType::Directory {
            format!("{path}/")
        } else {
            path.clone()
        };
        let negated = format!("!{pattern}");
        patterns.retain(|rule| rule != &pattern && rule != &negated);
        if ignored {
            patterns.push(pattern);
        } else if IgnoreRules::new(&patterns)?.ignores(Path::new(path)) {
            patterns.push(negated);
        }
    }

    let collator = Collator::try_new(Default::default(), CollatorOptions::default())
        .map_err(|error| io::Error::other(error.to_string()))?;
    patterns.sort_by(|left, right| collator.compare(left, right));
    patterns.dedup();
    let record = serde_json::json!({"version": 1, "patterns": &patterns});
    if serde_json::to_vec_pretty(&record)?.len() >= MAX_BYTES {
        return Err(invalid("Reduce the ignore rules to 1 MiB or less and try again.").into());
    }
    scope.verify_root()?;
    atomic_json(dir, FILE, &record, true)?;
    Ok(IgnoreUpdate {
        ignored,
        paths,
        patterns,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_globs_treat_gitignore_syntax_as_literal() -> io::Result<()> {
        let patterns = [
            "#backup",
            "[ab].txt",
            "/only",
            "data/*.log",
            "a/**/trace?",
            "cache/",
            "drop-*",
            "!drop-keep",
            "spaces/  ",
            "temp/../other",
        ];
        let patterns: Vec<_> = patterns
            .iter()
            .filter_map(|s| normalize_pattern(s))
            .collect();
        let rules = IgnoreRules::new(&patterns)?;
        for (path, ignored) in [
            ("deep/#backup", true),
            ("a.txt", false),
            ("[ab].txt", true),
            ("x/only", true),
            ("data/run.log", true),
            ("data/deep/run.log", false),
            ("a/trace1", false),
            ("a/sub/deep/trace2", true),
            ("a/sub/trace22", false),
            ("cache", true),
            ("cache/keep/item", true),
            ("sub/cache/keep/item", true),
            ("x/drop-one", true),
            ("x/drop-keep", false),
            ("spaces/file", true),
            ("other", false),
            ("first/.amplefile/file", true),
        ] {
            assert_eq!(rules.ignores(Path::new(path)), ignored, "{path}");
        }
        Ok(())
    }
}
