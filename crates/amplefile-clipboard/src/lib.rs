//! Linux file-manager selections shared with Nautilus, Dolphin, Thunar and GTK.
#![cfg(target_os = "linux")]

use std::{collections::HashSet, io, path::PathBuf, sync::Arc};
use url::Url;

mod x11;
pub use x11::X11;

const GNOME: &str = "x-special/gnome-copied-files";
const URI: &str = "text/uri-list";
const KDE: &str = "application/x-kde-cutselection";
const TEXT: &str = "text/plain;charset=utf-8";
const TOKEN: &str = "application/x-amplefile-file-selection";
const MAX_PATHS: usize = 5000;
pub const MAX_BYTES: usize = 24 << 20;
pub const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Files {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
    pub token: Option<String>,
}

type EncodedFormat = (&'static str, Arc<[u8]>);

impl Files {
    /// Encode the native formats shared by the X11 and Wayland clipboards.
    pub fn formats(&self) -> io::Result<Vec<EncodedFormat>> {
        if self.paths.is_empty() || self.paths.len() > MAX_PATHS {
            return Err(io::Error::other(
                "Choose between one and 5,000 files or folders.",
            ));
        }
        let mut uris = Vec::with_capacity(self.paths.len());
        let mut size = 0;
        for p in &self.paths {
            let uri = Url::from_file_path(p)
                .map_err(|_| io::Error::other("Choose an absolute file path."))?
                .to_string();
            size += uri.len() + 2;
            if size > MAX_BYTES - 8 {
                return Err(too_large());
            }
            uris.push(uri);
        }
        let text = self
            .paths
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        let text: Arc<[u8]> = Arc::from(text.into_bytes());
        let operation = if self.cut { "cut" } else { "copy" };
        let mut formats = vec![
            (
                GNOME,
                Arc::from(format!("{operation}\n{}", uris.join("\n")).into_bytes()),
            ),
            (
                URI,
                Arc::from(format!("{}\r\n", uris.join("\r\n")).into_bytes()),
            ),
            (KDE, Arc::from(if self.cut { &b"1"[..] } else { &b"0"[..] })),
            (TEXT, text.clone()),
            ("text/plain", text.clone()),
            ("UTF8_STRING", text),
        ];
        if let Some(token) = &self.token {
            formats.push((TOKEN, Arc::from(token.as_bytes())));
        }
        Ok(formats)
    }
}

fn too_large() -> io::Error {
    io::Error::other("The clipboard file list exceeds its size limit.")
}
fn paths(body: &str) -> io::Result<Vec<PathBuf>> {
    let mut seen = HashSet::new();
    let paths: Vec<_> = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            // Reject malformed percent escapes, encoded path separators and NUL before decoding.
            for (i, b) in line.as_bytes().iter().enumerate() {
                if *b == b'%' {
                    let digits = line.as_bytes().get(i + 1..i + 3)?;
                    if !digits.iter().all(u8::is_ascii_hexdigit)
                        || digits.eq_ignore_ascii_case(b"2f")
                        || digits == b"00"
                    {
                        return None;
                    }
                }
            }
            let uri = Url::parse(line).ok()?;
            if uri.scheme() != "file"
                || uri
                    .host_str()
                    .is_some_and(|h| !h.eq_ignore_ascii_case("localhost"))
            {
                return None;
            }
            let path = uri.to_file_path().ok()?;
            (path.is_absolute() && seen.insert(path.clone())).then_some(path)
        })
        .take(MAX_PATHS + 1)
        .collect();
    if paths.len() > MAX_PATHS {
        return Err(too_large());
    }
    Ok(paths)
}
fn gnome(data: &[u8]) -> io::Result<Option<(bool, Vec<PathBuf>)>> {
    let Some((operation, body)) = std::str::from_utf8(data)
        .ok()
        .and_then(|s| s.trim_end_matches('\0').split_once('\n'))
    else {
        return Ok(None);
    };
    let cut = match operation.trim() {
        "cut" => true,
        "copy" => false,
        _ => return Ok(None),
    };
    let paths = paths(body)?;
    Ok((!paths.is_empty()).then_some((cut, paths)))
}
/// Read a local file selection using each desktop's advertised formats.
pub fn read_files(mut get: impl FnMut(&str) -> io::Result<Option<Vec<u8>>>) -> io::Result<Files> {
    let token = get(TOKEN)?.and_then(|bytes| {
        let s = String::from_utf8(bytes).ok()?;
        (s.len() <= 128 && s.is_ascii()).then_some(s)
    });
    if let Some((cut, paths)) = get(GNOME)?.as_deref().map(gnome).transpose()?.flatten() {
        return Ok(Files { cut, paths, token });
    }
    if let Some(body) = get(URI)? {
        let ps = paths(std::str::from_utf8(&body).unwrap_or_default())?;
        if !ps.is_empty() {
            let cut = get(KDE)?.is_some_and(|v| v.trim_ascii() == b"1");
            return Ok(Files {
                paths: ps,
                cut,
                token,
            });
        }
    }
    for target in [TEXT, "UTF8_STRING", "text/plain"] {
        if let Some(b) = get(target)?
            && let Some((cut, paths)) = b
                .strip_prefix(b"x-special/nautilus-clipboard\n")
                .or_else(|| b.strip_prefix(b"x-special/nautilus-clipboard\r\n"))
                .map(gnome)
                .transpose()?
                .flatten()
        {
            return Ok(Files { paths, cut, token });
        }
    }
    Ok(Files::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;
    #[test]
    fn copied_files_round_trip_opaque_names() {
        let files = Files {
            paths: vec![
                PathBuf::from("/tmp/$ #?%.txt"),
                PathBuf::from(std::ffi::OsString::from_vec(b"/tmp/byte-\xff".to_vec())),
            ],
            cut: true,
            token: Some("private-key".into()),
        };
        let formats = files.formats().unwrap();
        assert_eq!(
            read_files(|k| Ok(formats
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_vec())))
            .unwrap(),
            files
        );
    }
    #[test]
    fn oversized_external_selection_is_refused_in_full() {
        let paths = (0..=MAX_PATHS)
            .map(|i| format!("file:///tmp/{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        for mime in [GNOME, URI] {
            let text = if mime == GNOME {
                format!("cut\n{paths}")
            } else {
                paths.clone()
            };
            assert!(read_files(|k| Ok((k == mime).then(|| text.as_bytes().to_vec()))).is_err());
        }
    }
    #[test]
    fn desktop_markers_and_local_paths() {
        let uri=b"# Ignore\r\nfile://localhost/tmp/a%20b\r\nfile:///tmp/a%20b\r\nfile://remote/tmp/x\nfile:///tmp/a%2fb\nfile:///tmp/%00\nhttps://example.invalid/\nfile:///tmp/%xf";
        let got = read_files(|k| {
            Ok(match k {
                URI => Some(uri.to_vec()),
                KDE => Some(b"1".to_vec()),
                _ => None,
            })
        })
        .unwrap();
        assert_eq!(got.paths, [PathBuf::from("/tmp/a b")]);
        assert!(got.cut);
        for (text, cut) in [
            ("file:///tmp/ordinary-copied-text", false),
            ("x-special/nautilus-clipboard\r\ncut\r\nfile:///tmp/x", true),
        ] {
            let got = read_files(|k| Ok((k == TEXT).then(|| text.as_bytes().to_vec()))).unwrap();
            assert_eq!(got.cut, cut);
            assert_eq!(got.paths.len(), usize::from(cut));
        }
    }
}
