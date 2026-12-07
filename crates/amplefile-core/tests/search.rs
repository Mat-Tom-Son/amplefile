use amplefile_core::{Registry, SearchOptions, search_files};
use std::{fs, io, os::unix::fs::symlink, path::PathBuf};
use tempfile::tempdir;

#[test]
fn bounded_pages_find_names_and_split_content_without_crossing_private_boundaries() -> io::Result<()>
{
    let tmp = tempdir()?;
    let root = tmp.path().join("folder");
    fs::create_dir(&root)?;
    let state = tmp.path().join("state");
    let folder = Registry::connect(&state, &root)?;
    fs::write(
        root.join("FindMe.txt"),
        "header\nFINDme in this line\nfindme again\n",
    )?;
    fs::write(root.join("binary"), b"\0findme")?;
    fs::write(root.join(".amplefile/private"), "findme private")?;
    let nested = root.join("child");
    fs::create_dir(&nested)?;
    Registry::connect(&state, &nested)?;
    fs::write(nested.join("private"), "findme private")?;
    let outside = tmp.path().join("elsewhere");
    fs::write(&outside, "findme outside")?;
    symlink(outside, root.join("link"))?;
    let mut opts = SearchOptions {
        max_matches: 1,
        max_scanned_files: 2,
        max_scanned_bytes: 4,
        ..Default::default()
    };
    let mut names = vec![];
    let mut lines = vec![];
    let mut complete = false;
    for _ in 0..100 {
        let page = search_files(&state, &folder, "findme", &opts)?;
        assert!(page.coverage.scanned_bytes <= 4);
        assert!(page.names.len() + page.files.len() <= 1);
        names.extend(page.names.into_iter().map(|n| n.name));
        lines.extend(page.files.into_iter().map(|f| (f.path, f.line)));
        if let Some(next) = page.next_cursor {
            opts.cursor = Some(next);
        } else {
            complete = page.coverage.complete;
            break;
        }
    }
    assert!(complete);
    assert_eq!(names, ["FindMe.txt"]);
    assert_eq!(lines, [("FindMe.txt".into(), 2), ("FindMe.txt".into(), 3)]);
    Ok(())
}
#[test]
fn continuation_is_scoped_and_drops_changed_files() -> io::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("folder");
    fs::create_dir(&root)?;
    let state = tmp.path().join("state");
    let f = Registry::connect(&state, &root)?;
    let file = root.join("a.txt");
    fs::write(&file, "abcdefghi")?;
    let mut opts = SearchOptions {
        path: Some(PathBuf::from("a.txt")),
        max_scanned_bytes: 3,
        ..Default::default()
    };
    let p = search_files(&state, &f, "efg", &opts)?;
    opts.cursor = p.next_cursor;
    assert!(opts.cursor.is_some());
    assert!(search_files(&state, &f, "new", &opts).is_err());
    fs::write(&file, "changed file")?;
    let p = search_files(&state, &f, "efg", &opts)?;
    assert_eq!(p.coverage.changed, 1);
    assert!(!p.coverage.complete);
    assert!(p.files.is_empty());
    assert!(p.next_cursor.is_none());
    Ok(())
}

#[test]
fn plain_folder_search_skips_registered_children_state_and_generated_folders() -> io::Result<()> {
    use amplefile_core::search_standard_folder;
    let temp = tempdir()?;
    let root = temp.path();
    let child = root.join("child");
    let state = root.join("profile");
    fs::create_dir(&child)?;
    Registry::connect(&state, &child)?;
    fs::write(root.join("needle.txt"), "needle")?;
    fs::write(root.join(".hidden"), "needle")?;
    fs::write(child.join("private"), "needle")?;
    fs::write(state.join("private"), "needle")?;
    fs::create_dir(root.join("node_modules"))?;
    fs::write(root.join("node_modules/private"), "needle")?;
    let page = search_standard_folder(&state, root, "needle", &SearchOptions::default())?;
    assert!(page.coverage.complete);
    assert_eq!(page.names.len(), 1);
    assert_eq!(page.files.len(), 1);
    assert_eq!(page.files[0].path, "needle.txt");
    let page = search_standard_folder(
        &state,
        root,
        "needle",
        &SearchOptions {
            show_hidden: true,
            ..Default::default()
        },
    )?;
    assert_eq!(page.files.len(), 2);
    assert!(search_standard_folder(&state, &child, "needle", &SearchOptions::default()).is_err());
    Ok(())
}

#[test]
fn utf16_and_chat_results_continue_across_byte_pages_and_preserve_chat_scope() -> io::Result<()> {
    use amplefile_core::{ChatMessage, append_chat_message_pinned, search_connected_folder};
    let t = tempdir()?;
    let state = t.path().join("state");
    let root = t.path().join("root");
    fs::create_dir(&root)?;
    let f = Registry::connect(&state, &root)?;
    for (name, big, bom) in [
        ("little", false, true),
        ("big", true, true),
        ("inferred", false, false),
    ] {
        let mut bytes = Vec::new();
        if bom {
            bytes.extend_from_slice(if big { &[254, 255] } else { &[255, 254] });
        }
        for u in "intro line\nmatch 🦀 here\n".encode_utf16() {
            bytes.extend_from_slice(&if big {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            });
        }
        fs::write(root.join(name), bytes)?;
    }
    let mut title = ChatMessage::turn("title".into(), "system", "Report notes".into(), 0);
    title.kind = Some("conversation_title".into());
    append_chat_message_pinned(&root, &f.id, "chat", &title)?;
    append_chat_message_pinned(
        &root,
        &f.id,
        "chat",
        &ChatMessage::turn(
            "reply".into(),
            "assistant",
            "look for match 🦀 here".into(),
            10,
        ),
    )?;
    let mut opts = SearchOptions {
        max_scanned_bytes: 17,
        max_matches: 1,
        ..Default::default()
    };
    let mut files = vec![];
    let mut chats = vec![];
    let mut complete = false;
    for _ in 0..150 {
        let p = search_connected_folder(&state, &f, "match 🦀", &opts, true, true)?;
        assert!(p.coverage.scanned_bytes <= 17);
        files.extend(p.files);
        chats.extend(p.chats);
        opts.cursor = p.next_cursor;
        if opts.cursor.is_none() {
            complete = p.coverage.complete;
            break;
        }
    }
    assert!(complete);
    assert_eq!(files.len(), 3);
    assert!(files.iter().all(|f| f.line == 2));
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].title, "Report notes");
    assert_eq!(chats[0].conversation_id, "chat");
    Ok(())
}
