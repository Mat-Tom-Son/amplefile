use super::invalid;
use crate::portable::{json_at, optional};
use regex::Regex;
use std::{io, os::fd::OwnedFd, path::Path};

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
    fn compile(value: &str) -> io::Result<Self> {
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
    pub(super) fn new(patterns: &[String]) -> io::Result<Self> {
        BUILT_IN
            .iter()
            .copied()
            .chain(patterns.iter().map(String::as_str))
            .map(Rule::compile)
            .collect::<io::Result<Vec<_>>>()
            .map(Self)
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

pub(super) fn read_patterns(folder_state: &OwnedFd, strict: bool) -> io::Result<Vec<String>> {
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
        return Err(invalid("Invalid Connected Folder ignore rules."));
    }
    Ok(patterns
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .filter_map(normalize_pattern)
        .take(500)
        .collect())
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
