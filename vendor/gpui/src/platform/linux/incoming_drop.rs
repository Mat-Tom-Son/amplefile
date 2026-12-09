// Modified by AmpleFile. See PATCHES.md.

use crate::{ExternalPaths, ExternalText, FileDropEvent, Pixels, Point};
use http_client::Url;

pub(super) const MAX_DROP_BYTES: usize = 4 * 1024 * 1024;

pub(super) fn event(
    position: Point<Pixels>,
    payload: Vec<u8>,
    uri_list: bool,
) -> Option<FileDropEvent> {
    let text = String::from_utf8(payload).ok()?;
    if text.trim().is_empty() || text.as_bytes().contains(&0) {
        return None;
    }
    let mut paths = ExternalPaths::default();
    if uri_list {
        for line in text.lines().map(str::trim) {
            if let Ok(url) = Url::parse(line) {
                if let Ok(path) = url.to_file_path() {
                    paths.paths.push(path);
                } else if matches!(url.scheme(), "http" | "https") {
                    paths.links.push(line.to_owned());
                }
            }
        }
    }
    if paths.paths().is_empty() {
        Some(FileDropEvent::TextEntered {
            position,
            text: ExternalText(text.into()),
        })
    } else {
        Some(FileDropEvent::Entered { position, paths })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_list_comments_and_plain_text_survive_platform_decoding() {
        let position = Point::default();
        let list = b"# drag from browser\r\nhttps://example.com/home?id=4\r\n".to_vec();
        let Some(FileDropEvent::TextEntered { text, .. }) = event(position, list, true) else {
            panic!("expected URI list");
        };
        assert_eq!(
            text.text(),
            "# drag from browser\r\nhttps://example.com/home?id=4\r\n"
        );
        let Some(FileDropEvent::Entered { paths, .. }) = event(
            position,
            b"file:///test/a%20b\r\nhttps://example.com/guide\r\nfile:///test/link\r\n".to_vec(),
            true,
        ) else {
            panic!("expected local files");
        };
        assert_eq!(
            paths.paths(),
            [std::path::PathBuf::from("/test/a b"), "/test/link".into()]
        );
        assert_eq!(paths.links(), ["https://example.com/guide"]);
        let Some(FileDropEvent::TextEntered { text, .. }) =
            event(position, b"file:///test/a%20b".to_vec(), false)
        else {
            panic!("plain text must not become a file payload");
        };
        assert_eq!(text.text(), "file:///test/a%20b");
        assert!(event(position, b"\0https://example.com".to_vec(), false).is_none());
    }
}
