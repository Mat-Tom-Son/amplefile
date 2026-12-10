//! Desktop Entry Exec fallback for systems without gio. Expand fields into
//! argv, keeping quoted shell fragments separate from selected file data.
use super::{ENTRY, Handler, setting};
use std::{ffi::OsString, io, path::Path};

type ExecWord = (Vec<(char, bool)>, bool);

fn words(value: &str) -> crate::PlatformResult<Vec<ExecWord>> {
    let mut unescaped = String::new();
    let mut raw = value.chars().peekable();
    while let Some(ch) = raw.next() {
        if ch == '\\' {
            let decoded = match raw.peek() {
                Some('s') => Some(' '),
                Some('n') => Some('\n'),
                Some('t') => Some('\t'),
                Some('r') => Some('\r'),
                Some('\\') => Some('\\'),
                _ => None,
            };
            if let Some(decoded) = decoded {
                raw.next();
                unescaped.push(decoded);
                continue;
            }
        }
        unescaped.push(ch);
    }
    let mut chars = unescaped.chars().peekable();
    let mut words = Vec::new();
    let mut word = Vec::new();
    let mut saw_quote = false;
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                quoted = !quoted;
                saw_quote = true;
            }
            '\\' if quoted
                && chars
                    .peek()
                    .is_some_and(|ch| matches!(ch, '"' | '`' | '$' | '\\')) =>
            {
                if let Some(next) = chars.next() {
                    word.push((next, true));
                }
            }
            ' ' | '\t' | '\n' if !quoted => {
                if !word.is_empty() || saw_quote {
                    words.push((std::mem::take(&mut word), saw_quote));
                    saw_quote = false;
                }
            }
            _ => word.push((ch, quoted)),
        }
    }
    if quoted {
        return Err(crate::PlatformError::failure(
            "The app's command line has an unterminated quote.",
        ));
    }
    if !word.is_empty() || saw_quote {
        words.push((word, saw_quote));
    }
    Ok(words)
}

pub(super) fn arguments(app: &Handler, file: &Path) -> crate::PlatformResult<Vec<OsString>> {
    let get = |key| setting(&app.text, ENTRY, key);
    let raw = get("Exec").ok_or_else(|| {
        io::Error::other(format!(
            "{} can only be started by the desktop's launcher (gio).",
            app.name
        ))
    })?;
    let mut args = Vec::new();
    let mut sent_file = false;
    for (word, saw_quote) in words(raw)? {
        if word.as_slice() == [('%', false), ('i', false)] && !saw_quote {
            if let Some(icon) = get("Icon") {
                args.push("--icon".into());
                args.push(icon.into());
            }
            continue;
        }
        let mut result = OsString::new();
        let mut chars = word.into_iter().peekable();
        while let Some((ch, quoted)) = chars.next() {
            if ch == '%'
                && let Some(&(field, field_quoted)) = chars.peek()
                && quoted == field_quoted
            {
                chars.next();
                if quoted && matches!(field, 'f' | 'F' | 'u' | 'U' | 'i' | 'c' | 'k') {
                    return Err(crate::PlatformError::failure(
                        "The app's command line passes the file inside a quoted argument.",
                    ));
                }
                match field {
                    '%' => result.push("%"),
                    'c' if !quoted => result.push(&app.name),
                    'k' if !quoted => result.push(&app.path),
                    'i' if !quoted => result.push(get("Icon").unwrap_or_default()),
                    'f' | 'F' | 'u' | 'U' if !sent_file => {
                        if matches!(field, 'u' | 'U') {
                            let uri = url::Url::from_file_path(file).map_err(|_| {
                                io::Error::other("An absolute file path is required.")
                            })?;
                            result.push(uri.as_str());
                        } else {
                            result.push(file);
                        }
                        sent_file = true;
                    }
                    _ if quoted => {
                        result.push("%");
                        result.push(field.to_string());
                    }
                    _ => {}
                }
            } else {
                result.push(ch.to_string());
            }
        }
        if !result.is_empty() || saw_quote {
            args.push(result);
        }
    }
    if args.is_empty() {
        return Err(crate::PlatformError::failure(
            "The app has no command to run.",
        ));
    }
    if !sent_file {
        args.push(file.as_os_str().to_owned());
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substitutes_a_single_uri_without_shell_interpolation() {
        let app = Handler {
            id: "test.desktop".into(),
            path: "/some apps/test.desktop".into(),
            name: "Fixture Viewer".into(),
            text: "[Desktop Entry]\nIcon=fixture\nExec=\"/some apps/viewer\" %i %c %k %U %f %%\n"
                .into(),
        };
        let file = Path::new("/files/a & b");
        let args = arguments(&app, file).unwrap();
        assert_eq!(
            args,
            [
                "/some apps/viewer",
                "--icon",
                "fixture",
                "Fixture Viewer",
                "/some apps/test.desktop",
                "file:///files/a%20&%20b",
                "%"
            ]
        );
        let mut app = app;
        app.text = "[Desktop Entry]\nExec=sh -c \"viewer %f\"\n".into();
        assert!(
            arguments(&app, file)
                .unwrap_err()
                .to_string()
                .contains("quoted argument")
        );
    }
}
