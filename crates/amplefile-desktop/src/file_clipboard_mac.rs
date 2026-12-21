//! Native file selections use one URL per pasteboard item, as in Finder.
//! A Cut is private to this process and expires with the pasteboard generation.
use super::*;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL};
use objc2_foundation::{NSArray, NSString};
use std::os::unix::fs::MetadataExt;
use url::Url;

struct Cut {
    generation: isize,
    files: Selection,
    identities: Vec<(u64, u64)>,
}
impl Global for Cut {}

fn identities(paths: &[PathBuf]) -> io::Result<Vec<(u64, u64)>> {
    paths
        .iter()
        .map(|path| {
            let meta = path.symlink_metadata()?;
            Ok((meta.dev(), meta.ino()))
        })
        .collect()
}

pub fn install(_: &Window, _: &mut App) {}

pub fn write_png(bytes: Vec<u8>, cx: &mut App) -> io::Result<()> {
    let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes);
    cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
    forget_cut(cx);
    Ok(())
}

fn write_files(board: &NSPasteboard, paths: &[PathBuf]) -> io::Result<isize> {
    // SAFETY: AppKit exports this immutable file URL type on every supported Mac.
    let file_url = unsafe { NSPasteboardTypeFileURL };
    let mut items = Vec::with_capacity(paths.len());
    for path in paths {
        let url = Url::from_file_path(path)
            .map_err(|_| io::Error::other("Copy requires an absolute path."))?;
        let item = NSPasteboardItem::new();
        if !item.setString_forType(&NSString::from_str(url.as_str()), file_url) {
            return Err(io::Error::other("Could not prepare the files for Finder."));
        }
        items.push(ProtocolObject::from_retained(item));
    }
    if items.is_empty() {
        return Err(io::Error::other("Choose files to copy."));
    }
    let items = NSArray::from_retained_slice(&items);
    let generation = board.clearContents();
    if !board.writeObjects(&items) || board.changeCount() != generation {
        return Err(io::Error::other("Could not copy the selection. Try again."));
    }
    Ok(generation)
}

/// Opening a menu must not ask another app to materialize its selection.
/// Check the advertised types only. Paste validates the actual items.
#[allow(deprecated)]
fn offers_files(board: &NSPasteboard) -> bool {
    // SAFETY: immutable file types exported by AppKit, including the
    // legacy file list for older source applications.
    let types = unsafe {
        NSArray::from_slice(&[
            NSPasteboardTypeFileURL,
            objc2_app_kit::NSFilenamesPboardType,
        ])
    };
    board.availableTypeFromArray(&types).is_some()
}

pub fn can_paste(_: &mut App) -> Task<bool> {
    Task::ready(offers_files(&NSPasteboard::generalPasteboard()))
}

fn read_files(board: &NSPasteboard, generation: isize) -> io::Result<Vec<PathBuf>> {
    let paths = gpui::ExternalPaths::from_mac_pasteboard(board);
    if board.changeCount() != generation {
        return Err(io::Error::other("The clipboard changed. Paste again."));
    }
    paths
        .map(|selection| selection.paths().to_vec())
        .ok_or_else(|| {
            io::Error::other("The clipboard contains an incomplete or invalid file selection.")
        })
}

fn forget_cut(cx: &mut App) {
    if cx.try_global::<Cut>().is_some() {
        cx.remove_global::<Cut>();
        cx.refresh_windows();
    }
}

pub fn write(paths: Vec<PathBuf>, cut: bool, cx: &mut App) -> io::Result<()> {
    let pinned = cut.then(|| identities(&paths)).transpose()?;
    let generation = write_files(&NSPasteboard::generalPasteboard(), &paths)?;
    forget_cut(cx);
    if let Some(identities) = pinned {
        cx.set_global(Cut {
            generation,
            files: Selection {
                paths,
                cut,
                token: Some(Uuid::new_v4().to_string()),
            },
            identities,
        });
        cx.refresh_windows();
    }
    Ok(())
}

pub fn read(cx: &mut App) -> Task<io::Result<Selection>> {
    let board = NSPasteboard::generalPasteboard();
    let generation = board.changeCount();
    if let Some(cut) = cx.try_global::<Cut>()
        && cut.generation == generation
    {
        if identities(&cut.files.paths).is_ok_and(|ids| ids == cut.identities) {
            return Task::ready(Ok(cut.files.clone()));
        }
        let _ = cancel(None, cx);
        return Task::ready(Err(io::Error::other(
            "A cut item changed. Cut the files again.",
        )));
    }
    forget_cut(cx);
    Task::ready(read_files(&board, generation).map(|paths| Selection {
        paths,
        cut: false,
        token: Some(format!("pasteboard-{generation}")),
    }))
}

pub fn consumed(selection: &Selection, cx: &mut App) -> io::Result<()> {
    if selection.cut
        && let Some(token) = selection.token.as_deref()
    {
        cancel(Some(token), cx)?;
    }
    Ok(())
}

fn clear_if_current(board: &NSPasteboard, generation: isize) {
    if board.changeCount() == generation {
        board.clearContents();
    }
}

pub fn cancel(token: Option<&str>, cx: &mut App) -> io::Result<()> {
    if let Some(cut) = cx.try_global::<Cut>()
        && token.is_none_or(|t| Some(t) == cut.files.token.as_deref())
    {
        clear_if_current(&NSPasteboard::generalPasteboard(), cut.generation);
        forget_cut(cx);
    }
    Ok(())
}

pub fn has_cut(cx: &App) -> bool {
    cx.try_global::<Cut>()
        .is_some_and(|cut| cut.generation == NSPasteboard::generalPasteboard().changeCount())
}

pub fn is_cut(path: &Path, cx: &App) -> bool {
    cx.try_global::<Cut>()
        .is_some_and(|cut| cut.files.paths.iter().any(|p| p == path) && has_cut(cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    // pasteboardWithUniqueName can return the same name to tests running
    // on different threads in the same instant. Never use the general board.
    fn test_board() -> objc2::rc::Retained<NSPasteboard> {
        let name = NSString::from_str(&format!("AmpleFile-Test-{}", Uuid::new_v4()));
        NSPasteboard::pasteboardWithName(&name)
    }

    #[test]
    fn finder_items_round_trip_and_a_fresh_copy_survives_cancel() -> io::Result<()> {
        let board = test_board();
        let paths = [
            PathBuf::from("/tmp/one two#%.txt"),
            PathBuf::from("/tmp/ 🦊.txt "),
            PathBuf::from("/tmp/Café 🌈.txt"),
            PathBuf::from("/tmp/Cafe\u{301} 🌈.txt"),
            PathBuf::from("/tmp/Report #1? 100%00.txt"),
        ];
        assert!(!offers_files(&board));
        let first = write_files(&board, &paths)?;
        assert!(offers_files(&board));
        assert_eq!(board.pasteboardItems().unwrap().len(), paths.len());
        assert_eq!(read_files(&board, first)?, paths);
        let second = write_files(&board, &paths)?;
        assert_ne!(first, second);
        clear_if_current(&board, first);
        assert!(read_files(&board, first).is_err());
        assert_eq!(read_files(&board, second)?, paths);
        clear_if_current(&board, second);
        assert!(!offers_files(&board));
        assert!(read_files(&board, board.changeCount())?.is_empty());
        Ok(())
    }

    fn offer(board: &NSPasteboard, values: &[(&NSString, &str)]) -> io::Result<Vec<PathBuf>> {
        let items: Vec<_> = values
            .iter()
            .map(|(kind, text)| {
                let item = NSPasteboardItem::new();
                assert!(item.setString_forType(&NSString::from_str(text), kind));
                ProtocolObject::from_retained(item)
            })
            .collect();
        board.clearContents();
        assert!(board.writeObjects(&NSArray::from_retained_slice(&items)));
        read_files(board, board.changeCount())
    }

    #[test]
    #[allow(deprecated)]
    fn menus_recognize_advertised_files_without_any_contents() {
        let board = test_board();
        // SAFETY: there is no owner and no deferred provider. A recipient
        // that tried to read the files could not obtain any actual data.
        unsafe {
            for kind in [
                NSPasteboardTypeFileURL,
                objc2_app_kit::NSFilenamesPboardType,
            ] {
                let generation = board.declareTypes_owner(&NSArray::from_slice(&[kind]), None);
                assert!(offers_files(&board));
                assert_eq!(board.changeCount(), generation);
            }
        }
        board.clearContents();
    }

    #[test]
    fn a_text_label_on_a_file_item_keeps_the_file() -> io::Result<()> {
        let board = test_board();
        let item = NSPasteboardItem::new();
        // SAFETY: these immutable pasteboard types are supplied by AppKit.
        let (file, text) = unsafe {
            (
                NSPasteboardTypeFileURL,
                objc2_app_kit::NSPasteboardTypeString,
            )
        };
        assert!(item.setString_forType(&NSString::from_str("file:///tmp/Report"), file));
        assert!(item.setString_forType(&NSString::from_str("Annual report"), text));
        board.clearContents();
        assert!(board.writeObjects(&NSArray::from_retained_slice(&[
            ProtocolObject::from_retained(item)
        ])));
        assert!(offers_files(&board));
        assert_eq!(
            read_files(&board, board.changeCount())?,
            [PathBuf::from("/tmp/Report")]
        );
        board.clearContents();
        Ok(())
    }

    #[test]
    fn mixed_file_and_text_offers_never_copy_a_subset() {
        let board = test_board();
        // SAFETY: immutable pasteboard types exported by AppKit.
        let (file, text) = unsafe {
            (
                (NSPasteboardTypeFileURL, "file:///tmp/First"),
                (objc2_app_kit::NSPasteboardTypeString, "file:///tmp/Last"),
            )
        };
        for values in [&[file, text][..], &[text, file], &[file, text, file]] {
            assert!(offer(&board, values).is_err());
        }
        board.clearContents();
    }

    #[test]
    fn a_malformed_or_nonlocal_url_rejects_the_whole_offer() -> io::Result<()> {
        let board = test_board();
        // SAFETY: immutable pasteboard type exported by AppKit.
        let kind = unsafe { NSPasteboardTypeFileURL };
        let local = (kind, "file://localhost/tmp/Report%20%231%3F.txt");
        assert_eq!(
            offer(&board, &[local])?,
            [PathBuf::from("/tmp/Report #1?.txt")]
        );
        for bad in [
            "https://example.invalid/Notes",
            "file://example.invalid/Notes",
            "file://me@localhost/tmp/one",
            "file://localhost:30/tmp/one",
            "file:///tmp/Report?date",
            "file:///tmp/Report#1",
            "file:///tmp/Report%00Tail",
            "file:///tmp/Report\0Tail",
            "file:Report.txt",
            "file://",
            "file://localhost",
        ] {
            assert!(offer(&board, &[local, (kind, bad)]).is_err(), "{bad:?}");
        }
        board.clearContents();
        Ok(())
    }

    #[test]
    #[allow(deprecated)]
    fn legacy_names_and_modern_items_must_cover_the_same_files() -> io::Result<()> {
        let board = test_board();
        let legacy = |values: &[&str]| {
            let list: Vec<_> = values.iter().map(|name| NSString::from_str(name)).collect();
            let names = NSArray::from_retained_slice(&list);
            // SAFETY: AppKit's legacy format is a property list of strings,
            // owned by this named test board without a deferred provider.
            unsafe {
                let kind = objc2_app_kit::NSFilenamesPboardType;
                board.declareTypes_owner(&NSArray::from_slice(&[kind]), None);
                assert!(board.setPropertyList_forType(&names, kind));
            }
            read_files(&board, board.changeCount())
        };
        let paths = ["/tmp/Report #1?.txt", "/tmp/B 100%.csv"];
        assert_eq!(legacy(&paths)?, paths.map(PathBuf::from));
        for bad in ["relative", "/tmp/a\0b", ""] {
            assert!(legacy(&["/tmp/one", bad]).is_err(), "{bad:?}");
        }
        assert!(legacy(&[])?.is_empty());
        board.clearContents();
        Ok(())
    }

    #[test]
    fn text_that_looks_like_a_file_url_is_not_a_file() -> io::Result<()> {
        let board = test_board();
        let text = NSString::from_str("file:///tmp/plain");
        board.clearContents();
        assert!(board.writeObjects(&NSArray::from_slice(&[ProtocolObject::from_ref(&*text)])));
        assert!(!offers_files(&board));
        assert!(read_files(&board, board.changeCount())?.is_empty());
        board.clearContents();
        Ok(())
    }
}
