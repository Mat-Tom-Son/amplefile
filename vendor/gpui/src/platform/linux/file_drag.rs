// Modified by AmpleFile. See PATCHES.md.

use http_client::Url;
use std::path::PathBuf;

pub(crate) const URI_LIST: &str = "text/uri-list";
pub(crate) const GNOME_FILES: &str = "x-special/gnome-copied-files";

pub(crate) struct FileDragData {
    uri_list: Vec<u8>,
    gnome_files: Vec<u8>,
}

impl FileDragData {
    pub(crate) fn new(paths: &[PathBuf]) -> Option<Self> {
        if !(1..=5_000).contains(&paths.len()) {
            return None;
        }
        let mut uri_list = Vec::new();
        let mut gnome_files = b"copy\n".to_vec();
        for path in paths {
            let uri = Url::from_file_path(path).ok()?;
            uri_list.extend_from_slice(uri.as_str().as_bytes());
            uri_list.extend_from_slice(b"\r\n");
            gnome_files.extend_from_slice(uri.as_str().as_bytes());
            gnome_files.push(b'\n');
        }
        Some(Self {
            uri_list,
            gnome_files,
        })
    }

    pub(crate) fn bytes(&self, mime: &str) -> Option<&[u8]> {
        match mime {
            URI_LIST => Some(&self.uri_list),
            GNOME_FILES => Some(&self.gnome_files),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_drag_encodes_paths_as_data_and_preserves_order() {
        let paths = [
            "/test folder/report #1\r\n.txt".into(),
            "/test folder/link".into(),
        ];
        let drag = FileDragData::new(&paths).expect("absolute paths");
        assert_eq!(
            drag.bytes(URI_LIST),
            Some(
                &b"file:///test%20folder/report%20%231%0D%0A.txt\r\nfile:///test%20folder/link\r\n"
                    [..]
            )
        );
        assert_eq!(
            drag.bytes(GNOME_FILES),
            Some(&b"copy\nfile:///test%20folder/report%20%231%0D%0A.txt\nfile:///test%20folder/link\n"[..])
        );
        assert!(FileDragData::new(&["relative.txt".into()]).is_none());
    }
}
