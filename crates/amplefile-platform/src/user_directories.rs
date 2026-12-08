//! Linux Standard Folder locations from the person's user-dirs.dirs file.
use std::{
    collections::HashMap,
    env, fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
};

pub fn linux_user_directories(home: &Path) -> HashMap<&'static str, PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let Ok(file) = fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(config.join("user-dirs.dirs"))
    else {
        return HashMap::new();
    };
    let mut text = String::new();
    if !file.metadata().is_ok_and(|m| m.is_file())
        || file
            .take(1024 * 1024 + 1)
            .read_to_string(&mut text)
            .is_err()
        || text.len() > 1024 * 1024
    {
        return HashMap::new();
    }
    parse(&text, home)
}

fn parse(text: &str, home: &Path) -> HashMap<&'static str, PathBuf> {
    let mut directories = HashMap::new();
    for line in text.lines() {
        let Some((key, quoted)) = line.trim_start().split_once('=') else {
            continue;
        };
        let kind = match key {
            "XDG_DESKTOP_DIR" => "desktop",
            "XDG_DOCUMENTS_DIR" => "documents",
            "XDG_DOWNLOAD_DIR" => "downloads",
            "XDG_PICTURES_DIR" => "pictures",
            _ => continue,
        };
        if let Some(path) = directory_path(quoted, home) {
            directories.insert(kind, path);
        }
    }
    directories
}

fn directory_path(quoted: &str, home: &Path) -> Option<PathBuf> {
    let body = quoted.strip_prefix('"')?;
    let (base, body) = if let Some(tail) = body.strip_prefix("$HOME")
        && (tail.starts_with('/') || tail.starts_with('"'))
    {
        (home, tail.trim_start_matches('/'))
    } else {
        (Path::new(""), body)
    };
    let mut chars = body.char_indices();
    let mut value = String::new();
    loop {
        let (index, ch) = chars.next()?;
        match ch {
            '"' => {
                let tail = body[index + 1..].trim_start();
                if !tail.is_empty() && !tail.starts_with('#') {
                    return None;
                }
                break;
            }
            '\\' => {
                let (_, escaped) = chars.next()?;
                if escaped.is_ascii_control() {
                    return None;
                }
                if !matches!(escaped, '\\' | '"' | '$' | '\x60') {
                    value.push('\\');
                }
                value.push(escaped);
            }
            '$' | '\x60' => return None,
            c if c.is_ascii_control() => return None,
            c => value.push(c),
        }
    }
    let path = base.join(value);
    if !path.is_absolute() {
        return None;
    }
    // Resolve dot components without following a configured symlink.
    let mut normalized = PathBuf::new();
    for component in path.components() {
        if component == Component::ParentDir {
            normalized.pop();
        } else {
            normalized.push(component);
        }
    }
    Some(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_directories_expand_only_home_and_keep_disabled_or_missing_distinct() {
        let dirs = parse(
            r#"
XDG_DESKTOP_DIR="$HOME/Bureau"
XDG_DOCUMENTS_DIR="/media/team/../Meine Unterlagen" # moved
XDG_DOWNLOAD_DIR="$HOME/"
XDG_PICTURES_DIR="$HOME/Images \"famille\"\$"
XDG_DESKTOP_DIR="$HOME/$(other)"
XDG_DOCUMENTS_DIR="relative"
"#,
            Path::new("/home/user"),
        );
        assert_eq!(dirs["desktop"], Path::new("/home/user/Bureau"));
        assert_eq!(dirs["documents"], Path::new("/media/Meine Unterlagen"));
        assert_eq!(dirs["downloads"], Path::new("/home/user"));
        assert_eq!(
            dirs["pictures"],
            Path::new("/home/user/Images \"famille\"$")
        );
        assert!(
            directory_path("\"$HOME\"", Path::new("/home/user"))
                .is_some_and(|p| p == Path::new("/home/user"))
        );
    }
}
