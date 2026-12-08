//! Desktop entries use a data-directory-relative ID and localized names in the
//! Desktop Entry group. An action in the same file can have its own unrelated name.
use super::config::setting;
use std::{
    env,
    path::{Path, PathBuf},
};

pub(super) fn valid_id(id: &str) -> bool {
    id.len() <= 255
        && id
            .strip_suffix(".desktop")
            .is_some_and(|base| !base.is_empty())
        && !id.contains(['/', '\\'])
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub(super) fn locate(dir: &Path, id: &str) -> Option<PathBuf> {
    let direct = dir.join(id);
    if direct.is_file() {
        return Some(direct);
    }
    // The desktop ID of applications/vendor/viewer.desktop is vendor-viewer.desktop.
    for (at, _) in id.match_indices('-') {
        let prefix = &id[..at];
        if prefix.is_empty() || prefix == "." || prefix == ".." {
            continue;
        }
        let nested = dir.join(prefix);
        if nested.is_dir()
            && let Some(path) = locate(&nested, &id[at + 1..])
        {
            return Some(path);
        }
    }
    None
}

pub(super) fn locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| env::var(key).ok().filter(|s| !s.is_empty()))
}

pub(super) fn name(entry: &str, locale: Option<&str>) -> Option<String> {
    const GROUP: &str = "Desktop Entry";
    let base_name = setting(entry, GROUP, "Name")?;
    if setting(entry, GROUP, "Hidden") == Some("true") {
        return None;
    }
    // Freedesktop locale fallback: language, country and modifier; codeset is ignored.
    let locale = locale.unwrap_or_default();
    let (locale, modifier) = locale.split_once('@').unwrap_or((locale, ""));
    let locale = locale.split('.').next().unwrap_or_default();
    let language = locale.split('_').next().unwrap_or_default();
    let mut name = None;
    for (base, suffix) in [
        (locale, modifier),
        (locale, ""),
        (language, modifier),
        (language, ""),
    ] {
        if base.is_empty() {
            continue;
        }
        let key = if suffix.is_empty() {
            format!("Name[{base}]")
        } else {
            format!("Name[{base}@{suffix}]")
        };
        if let Some(localized) = setting(entry, GROUP, &key).filter(|v| !v.is_empty()) {
            name = Some(localized);
            break;
        }
    }
    let mut decoded = String::new();
    let mut chars = name.unwrap_or(base_name).chars();
    while let Some(ch) = chars.next() {
        decoded.push(if ch == '\\' {
            match chars.next()? {
                's' => ' ',
                '\\' => '\\',
                'n' | 't' | 'r' => ' ',
                _ => return None,
            }
        } else {
            ch
        });
    }
    let label = decoded.trim();
    (!label.is_empty() && label.chars().count() <= 80 && !label.chars().any(char::is_control))
        .then(|| label.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_name_uses_the_main_entry_and_desktop_escaping() {
        let entry = "[Desktop Action Show]\nName=Show\n[Desktop Entry]\nName=Files\nName[sr@latin]=Datoteke\nName[sr_RS]=Dokumenti\nName[sr_RS@latin]=Moje\\sdatoteke\n[Desktop Action New]\nName=New Window\n";
        assert_eq!(
            name(entry, Some("sr_RS.UTF-8@latin")).as_deref(),
            Some("Moje datoteke")
        );
        assert_eq!(
            name(entry, Some("sr_RS.UTF-8")).as_deref(),
            Some("Dokumenti")
        );
        assert_eq!(
            name(entry, Some("sr_BA.UTF-8@latin")).as_deref(),
            Some("Datoteke")
        );
        assert_eq!(name(entry, Some("de_DE.UTF-8")).as_deref(), Some("Files"));
        assert!(name("[Desktop Action Show]\nName=Show", None).is_none());
        assert!(name("[Desktop Entry]\nHidden=true\nName=Files", None).is_none());
        assert!(name(&format!("[Desktop Entry]\nName={}", "a".repeat(81)), None).is_none());
    }

    #[test]
    fn ids_resolve_nested_entries_and_refuse_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let apps = tmp.path();
        std::fs::create_dir(apps.join("example")).unwrap();
        let nested = apps.join("example/viewer.desktop");
        std::fs::write(&nested, b"").unwrap();
        assert_eq!(locate(apps, "example-viewer.desktop"), Some(nested));
        assert!(valid_id("org.gnome.Nautilus.desktop"));
        assert!(!valid_id("../../outside.desktop"));
        assert!(!valid_id("/outside.desktop"));
    }
}
