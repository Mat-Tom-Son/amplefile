use amplefile_core::{Registry, SearchOptions, search_files};
use std::{fs, io, os::unix::fs::symlink, path::PathBuf};
use tempfile::tempdir;

#[test]
fn standard_search_skips_large_and_known_binary_contents_but_finds_their_names() -> io::Result<()> {
    use amplefile_core::search_standard_folder;
    use std::io::Write;

    let scratch = tempdir()?;
    let state = scratch.path().join("state");
    let root = scratch.path().join("folder");
    fs::create_dir(&root)?;
    fs::write(root.join("quasar.PDF"), b"quasar in fake PDF bytes")?;
    let mut large = fs::File::create(root.join("quasar.log"))?;
    large.write_all(b"quasar in the large log")?;
    large.set_len(8 * 1024 * 1024 + 1)?;
    let result = search_standard_folder(&state, &root, "quasar", &SearchOptions::default())?;
    assert_eq!(result.names.len(), 2);
    assert!(result.files.is_empty());
    assert_eq!(result.scanned_files, 0);
    let coverage = serde_json::to_value(result.coverage)?;
    assert_eq!(coverage["binary"], 1);
    assert_eq!(coverage["oversized"], 1);
    assert_eq!(coverage["scannedBytes"], 0);
    Ok(())
}

#[test]
fn standard_search_returns_the_first_matching_line_with_file_metadata() -> io::Result<()> {
    use amplefile_core::search_standard_folder;

    let scratch = tempdir()?;
    let state = scratch.path().join("state");
    let root = scratch.path().join("folder");
    fs::create_dir(&root)?;
    let content = "heading\nquasar first\nquasar second\nquasar third\n";
    fs::write(root.join("journal.txt"), content)?;
    let result = search_standard_folder(&state, &root, "quasar", &SearchOptions::default())?;
    assert!(result.next_cursor.is_none());
    assert_eq!(result.files.len(), 1);
    let hit = &result.files[0];
    assert_eq!(hit.line, 2);
    assert_eq!(hit.preview, "quasar first");
    assert_eq!(hit.size_bytes, Some(content.len() as u64));
    assert!(chrono::DateTime::parse_from_rfc3339(hit.updated_at.as_deref().unwrap()).is_ok());
    Ok(())
}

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
    let connected = Registry::connect(&state, &child)?;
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
    assert_eq!(
        serde_json::to_value(&page)?["connectedFolders"],
        serde_json::json!([{"connectedFolderId":connected.id,"path":"child"}])
    );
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

#[test]
fn names_and_text_complete_on_independent_pages_and_use_the_release_json_shape() -> io::Result<()> {
    use amplefile_core::search_connected_folder;
    let t = tempdir()?;
    let state = t.path().join("state");
    let root = t.path().join("work");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(root.join("a"), "needle needle\n")?;
    fs::write(root.join("needle.md"), "body")?;
    symlink("a", root.join("needle link"))?;
    let opt = SearchOptions {
        max_scanned_bytes: 1,
        ..Default::default()
    };
    let first = search_connected_folder(&state, &folder, "needle", &opt, true, false)?;
    let c = serde_json::to_value(&first.coverage)?;
    assert_eq!(
        c["names"],
        serde_json::json!({"visitedEntries":3,"complete":true})
    );
    assert_eq!(c["consistency"], "live");
    assert_eq!(c["textComplete"], false);
    assert_eq!(c["complete"], false);
    assert!(c.get("visitedEntries").is_none());
    assert!(first.names.iter().any(|r| r.name == "needle link"
        && r.kind == "file"
        && r.link.as_ref().is_some_and(|l| l["target"] == "file")));
    let next = search_connected_folder(
        &state,
        &folder,
        "needle",
        &SearchOptions {
            cursor: first.next_cursor,
            ..Default::default()
        },
        true,
        false,
    )?;
    assert_eq!(
        serde_json::to_value(&next.coverage)?["names"],
        serde_json::json!({"visitedEntries":0,"complete":true})
    );
    assert!(next.coverage.text_complete && next.coverage.complete);
    assert!(next.names.is_empty());
    let chats = search_connected_folder(
        &state,
        &folder,
        "needle",
        &SearchOptions::default(),
        false,
        true,
    )?;
    assert!(serde_json::to_value(&chats.coverage)?["names"].is_null());
    Ok(())
}
#[test]
#[ignore = "requires the independently compiled release search module"]
fn release_search_coverage_on_disk() -> io::Result<()> {
    use amplefile_core::search_connected_folder;
    let t = tempdir()?;
    let state = t.path().join("state");
    let root = t.path().join("work");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(root.join("needle.txt"), "needle\n")?;
    fs::write(root.join("other.md"), "notes\n")?;
    symlink("other.md", root.join("needle link"))?;
    let js = std::env::var("AMPLEFILE_RELEASE_LOCAL_JS").expect("released compilation directory");
    let result=std::process::Command::new("node").args(["--input-type=module","-e",r#"
 import{pathToFileURL}from'node:url';const {searchConnectedFolder}=await import(pathToFileURL(process.argv[1]+'/search.js'));
 const all=[];for(const options of [{includeFiles:true,includeChats:false},{includeFiles:false,includeChats:true},{includeFiles:true,includeChats:false,maxScannedBytes:1},{includeFiles:true,includeChats:false,path:'needle.txt'}]){const r=await searchConnectedFolder(process.argv[2],'needle',options);all.push({coverage:r.coverage,names:r.names});}console.log(JSON.stringify(all));
 "#,&js]).arg(&root).env("AMPLEFILE_STATE_DIR",&state).output()?;
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let expected: serde_json::Value = serde_json::from_slice(&result.stdout)?;
    for (n, (files, chats, options)) in [
        (true, false, SearchOptions::default()),
        (false, true, SearchOptions::default()),
        (
            true,
            false,
            SearchOptions {
                max_scanned_bytes: 1,
                ..Default::default()
            },
        ),
        (
            true,
            false,
            SearchOptions {
                path: Some("needle.txt".into()),
                ..Default::default()
            },
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let page = search_connected_folder(&state, &folder, "needle", &options, files, chats)?;
        assert_eq!(
            serde_json::json!({"coverage":page.coverage,"names":page.names}),
            expected[n],
            "case {n}"
        );
    }
    Ok(())
}

#[test]
fn connected_search_uses_released_page_budgets_and_validation_messages() -> io::Result<()> {
    let temp = tempdir()?;
    let root = temp.path().join("Project");
    let state = temp.path().join("profile");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(root.join("report.txt"), "cobalt\n".repeat(1001))?;
    let mut options = SearchOptions::default();
    assert_eq!(options.max_scanned_files, 5_000);
    assert_eq!(options.max_scanned_bytes, 8 * 1024 * 1024);
    let first = search_files(&state, &folder, "cobalt", &options)?;
    assert_eq!(first.files.len(), 200);
    options.max_matches = 1_000;
    options.max_scanned_files = 50_000;
    options.max_scanned_bytes = 64 * 1024 * 1024;
    assert_eq!(
        search_files(&state, &folder, "cobalt", &options)?
            .files
            .len(),
        1000
    );
    assert_eq!(
        search_files(&state, &folder, "  ", &options)
            .unwrap_err()
            .to_string(),
        "Enter something to search for."
    );
    assert_eq!(
        search_files(&state, &folder, &"x".repeat(65_537), &options)
            .unwrap_err()
            .to_string(),
        "Search text is too long."
    );
    let empty = SearchOptions {
        max_matches: 0,
        ..options.clone()
    };
    assert_eq!(
        search_files(&state, &folder, "cobalt", &empty)
            .unwrap_err()
            .to_string(),
        "Search page budget must be between 1 and 1000."
    );
    let high = SearchOptions {
        max_scanned_files: 50_001,
        ..options.clone()
    };
    assert_eq!(
        search_files(&state, &folder, "cobalt", &high)
            .unwrap_err()
            .to_string(),
        "Search page budget must be between 1 and 50000."
    );
    let high = SearchOptions {
        max_scanned_bytes: 64 * 1024 * 1024 + 1,
        ..options.clone()
    };
    assert_eq!(
        search_files(&state, &folder, "cobalt", &high)
            .unwrap_err()
            .to_string(),
        "Search page budget must be between 1 and 67108864."
    );
    options.cursor = first.next_cursor;
    let changed = search_files(&state, &folder, "different", &options).unwrap_err();
    assert_eq!(changed.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(
        changed.to_string(),
        "Search selection or ignore rules changed. Start the search again."
    );
    Ok(())
}

#[test]
fn search_visibly_counts_a_filename_that_cannot_be_encoded() -> io::Result<()> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let fixture = tempdir()?;
    let root = fixture.path().join("Projects");
    let state = fixture.path().join("state");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    // APFS itself refuses the name. On filesystems that store it, search
    // must report one unreadable item alongside the valid match.
    let stored = match fs::write(root.join(OsStr::from_bytes(b"bad-\xff.txt")), "saffron") {
        Ok(()) => true,
        #[cfg(target_os = "macos")]
        Err(e) if e.raw_os_error() == Some(rustix::io::Errno::ILSEQ.raw_os_error()) => false,
        Err(e) => return Err(e),
    };
    fs::write(root.join("note.txt"), "saffron")?;
    let page = search_files(&state, &folder, "saffron", &SearchOptions::default())?;
    assert_eq!(page.files.len(), 1);
    assert_eq!(page.coverage.unreadable, u64::from(stored));
    assert_eq!(page.coverage.complete, !stored);
    assert_eq!(page.coverage.names.unwrap().complete, !stored);
    Ok(())
}

#[test]
fn chat_search_reads_a_large_record_and_formats_a_bounded_excerpt() -> io::Result<()> {
    use amplefile_core::{ChatMessage, append_chat_message_pinned, search_connected_folder};
    let fixture = tempdir()?;
    let root = fixture.path().join("Projects");
    let state = fixture.path().join("state");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let query = "quartz".repeat(20);
    let text = format!(
        "{} {query} {}",
        "x".repeat(9 * 1024 * 1024),
        "y".repeat(300)
    );
    let message = ChatMessage::turn("first".into(), "user", text, 1_782_000_000_000);
    append_chat_message_pinned(&root, &folder.id, "large", &message)?;
    let options = SearchOptions {
        max_scanned_bytes: 64 * 1024 * 1024,
        ..Default::default()
    };
    let page = search_connected_folder(&state, &folder, &query, &options, false, true)?;
    let preview = &page.chats[0].preview;
    assert!(preview.contains(&query));
    assert!(preview.starts_with('…') && preview.ends_with('…'));
    assert_eq!(preview.chars().count(), 241);
    Ok(())
}

#[test]
fn sparse_nulls_in_text_logs_are_searchable_but_binary_logs_never_emit_early_hits() -> io::Result<()>
{
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let text = "The workshop opened at nine.\nKingfisher\0receipt was filed.\n";
    let valid = format!("{text}{}", "normal daily entries\n".repeat(4_000));
    fs::write(root.join("plain.LOG"), &valid)?;
    fs::write(root.join("same.txt"), &valid)?;
    let mut binary = valid.into_bytes();
    binary.extend_from_slice(&[0; 512]);
    fs::write(root.join("late-binary.log"), binary)?;

    let mut opts = SearchOptions {
        max_scanned_bytes: 8_192,
        ..SearchOptions::default()
    };
    let mut hits = Vec::new();
    let mut binary = 0;
    for _ in 0..150 {
        let page = search_files(&state, &folder, "kingfisher receipt", &opts)?;
        hits.extend(page.files);
        binary += page.coverage.binary;
        opts.cursor = page.next_cursor;
        if opts.cursor.is_none() {
            break;
        }
    }
    assert!(opts.cursor.is_none(), "search never finished");
    assert_eq!(binary, 2);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "plain.LOG");
    assert_eq!(hits[0].line, 2);
    assert!(hits[0].preview.contains("Kingfisher receipt"));

    amplefile_core::set_smart_search_enabled(&state, &folder, true)?;
    amplefile_core::refresh_smart_search(&state, &folder)?;
    let hits = amplefile_core::smart_search(&state, &folder, "kingfisher receipt", 8)?.hits;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path.as_deref(), Some("plain.LOG"));
    Ok(())
}

#[test]
fn standard_search_pages_visit_files_before_subfolders_and_report_the_budget() -> io::Result<()> {
    use amplefile_core::search_standard_folder;
    let temp = tempdir()?;
    let state = temp.path().join("profile");
    let root = temp.path().join("ordinary");
    fs::create_dir_all(root.join("a-folder"))?;
    fs::write(root.join("z-first"), "needle root")?;
    fs::write(root.join("a-folder/second"), "needle child")?;
    let mut options = SearchOptions {
        max_scanned_files: 1,
        ..SearchOptions::standard()
    };
    let first = search_standard_folder(&state, &root, "needle", &options)?;
    assert_eq!(first.files[0].path, "z-first");
    assert_eq!(serde_json::to_value(&first.coverage)?["stoppedBy"], "files");
    options.cursor = first.next_cursor;
    let second = search_standard_folder(&state, &root, "needle", &options)?;
    assert_eq!(second.files[0].path, "a-folder/second");
    assert!(second.next_cursor.is_none());

    options.cursor = None;
    options.max_scanned_files = 10;
    options.max_scanned_bytes = 1;
    let bytes = search_standard_folder(&state, &root, "needle", &options)?;
    assert_eq!(serde_json::to_value(&bytes.coverage)?["stoppedBy"], "bytes");
    assert_eq!(bytes.coverage.scanned_bytes, "needle root".len());

    let error =
        search_standard_folder(&state, &root, &"📁".repeat(513), &SearchOptions::standard())
            .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(error.to_string(), "Search text is too long.");
    Ok(())
}

#[test]
fn standard_search_continuation_retains_a_row_stopped_by_result_bytes() -> io::Result<()> {
    use amplefile_core::search_standard_folder;
    let temp = tempdir()?;
    let state = temp.path().join("profile");
    let root = temp.path().join("ordinary");
    // Leave room for the temporary directory and filename under Darwin's PATH_MAX.
    let deep = root.join(format!("{0}/{0}/{0}/{0}/{0}/{0}/{0}/{0}", "a".repeat(78)));
    fs::create_dir_all(&deep)?;
    let prefix = "needle".repeat(35);
    for n in 0..600 {
        fs::File::create(deep.join(format!("{prefix}-{n:03}")))?;
    }
    let mut options = SearchOptions {
        max_matches: 1000,
        ..SearchOptions::standard()
    };
    let first = search_standard_folder(&state, &root, "needle", &options)?;
    assert_eq!(
        serde_json::to_value(&first.coverage)?["stoppedBy"],
        "results"
    );
    options.cursor = first.next_cursor;
    let next = search_standard_folder(&state, &root, "needle", &options)?;
    assert!(next.next_cursor.is_none());
    let names = first
        .names
        .into_iter()
        .chain(next.names)
        .map(|row| row.name)
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        (0..600)
            .map(|n| format!("{prefix}-{n:03}"))
            .collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn a_wide_directory_resumes_in_order_across_pages_and_subfolders() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("folder");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let mut expected = Vec::new();
    for i in (0..513).rev() {
        let prefix = if i % 2 == 0 { "nested/" } else { "" };
        let name = format!("{prefix}comet-{i:04}.txt");
        let file = root.join(&name);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, "comet")?;
        expected.push(name);
    }
    expected.sort();
    let mut options = SearchOptions {
        max_scanned_files: 101,
        ..Default::default()
    };
    let mut names = Vec::new();
    let mut files = Vec::new();
    for _ in 0..10 {
        let page = search_files(&state, &folder, "comet", &options)?;
        names.extend(page.names.into_iter().map(|row| row.path));
        files.extend(page.files.into_iter().map(|row| row.path));
        options.cursor = page.next_cursor;
        if options.cursor.is_none() {
            break;
        }
    }
    assert!(options.cursor.is_none());
    assert_eq!(names, expected);
    assert_eq!(files, expected);
    Ok(())
}

#[test]
fn canonical_equivalents_match_in_each_scope_without_rewriting_paths() -> io::Result<()> {
    use amplefile_core::{
        ChatMessage, append_chat_message_pinned, search_connected_folder, search_standard_folder,
    };
    let fixture = tempdir()?;
    let state = fixture.path().join("state");
    for (source, query) in [
        ("Café", "CAFE\u{301}"),
        ("Cafe\u{301}", "CAFÉ"),
        ("한글", "한글"),
    ] {
        let root = fixture.path().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&root)?;
        let name = format!("{source}.txt");
        fs::write(root.join(&name), format!("first\nFind {source} here"))?;
        let spelling = fs::read_dir(&root)?
            .next()
            .unwrap()?
            .file_name()
            .into_string()
            .unwrap();
        let result = search_standard_folder(&state, &root, query, &SearchOptions::standard())?;
        assert_eq!(result.names.len(), 1);
        assert_eq!(result.names[0].name, spelling);
        assert_eq!(result.files.len(), 1);
        assert_eq!(result.files[0].line, 2);
        assert_eq!(result.files[0].path, spelling);
        let folder = Registry::connect(&state, &root)?;
        let message = ChatMessage::turn(
            "first".into(),
            "user",
            format!("Find {source} here"),
            1_782_000_000_000,
        );
        append_chat_message_pinned(&root, &folder.id, "example", &message)?;
        let page = search_connected_folder(
            &state,
            &folder,
            query,
            &SearchOptions::default(),
            true,
            true,
        )?;
        assert_eq!(page.names.len(), 1);
        assert_eq!(page.names[0].path, spelling);
        assert_eq!(page.files.len(), 1);
        assert_eq!(page.files[0].path, spelling);
        assert_eq!(page.chats.len(), 1);
        assert_eq!(page.chats[0].preview, page.files[0].preview);
        let selected = SearchOptions {
            path: Some(spelling.clone().into()),
            ..SearchOptions::default()
        };
        let result = search_files(&state, &folder, query, &selected)?;
        assert_eq!(result.names[0].path, spelling);
        assert_eq!(result.files[0].path, spelling);
    }
    Ok(())
}

#[test]
fn decomposed_text_can_span_more_code_points_than_the_paged_query() -> io::Result<()> {
    let fixture = tempdir()?;
    let root = fixture.path().join("Files");
    let state = fixture.path().join("state");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let decomposed = "e\u{301}".repeat(140);
    let needle = format!("{}z", "é".repeat(140));
    let content = format!("first\n{decomposed}z\n");
    fs::write(root.join("report.txt"), &content)?;
    let mut opts = SearchOptions {
        max_scanned_bytes: 23,
        ..SearchOptions::default()
    };
    let mut hits = vec![];
    for _ in 0..100 {
        let page = search_files(&state, &folder, &needle, &opts)?;
        hits.extend(page.files);
        opts.cursor = page.next_cursor;
        if opts.cursor.is_none() {
            break;
        }
    }
    assert!(opts.cursor.is_none());
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].line, 2);
    assert_eq!(hits[0].preview, needle);
    assert_eq!(fs::read_to_string(root.join("report.txt"))?, content);
    Ok(())
}

#[test]
fn a_case_expansion_in_the_prefix_does_not_hide_the_match() -> io::Result<()> {
    let fixture = tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("documents");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(
        root.join("prefix.txt"),
        format!("{}Café {}", "İ".repeat(130), "x".repeat(230)),
    )?;
    let result = search_files(&state, &folder, "Cafe\u{301}", &SearchOptions::default())?;
    assert!(result.files[0].preview.contains("Café"));
    Ok(())
}
