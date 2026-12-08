use amplefile_core::{
    ChatMessage, Registry, append_chat_message_pinned, folder_suggestion_context,
    set_worker_instructions,
};
use std::{fs, io, os::unix::fs::symlink, path::Path, sync::atomic::AtomicBool};
use tempfile::tempdir;

#[test]
fn recommendations_read_the_visible_folder_and_latest_authored_chat_with_policy() -> io::Result<()>
{
    let tmp = tempdir()?;
    let state = tmp.path().join("state");
    let root = tmp.path().join("Garden");
    let sub = root.join("Seeds");
    fs::create_dir_all(&sub)?;
    let folder = Registry::connect(&state, &root)?;
    let nested = sub.join("Other Worker");
    fs::create_dir(&nested)?;
    Registry::connect(&state, &nested)?;
    fs::write(sub.join("peas.md"), "Sow peas in March.")?;
    fs::write(sub.join(".gitignore"), "private.txt\n")?;
    fs::write(sub.join("private.txt"), "Ignored material")?;
    fs::write(root.join("other.txt"), "Outside the folder shown")?;
    symlink(root.join("other.txt"), sub.join("link.md"))?;
    fs::write(sub.join("fake.md"), b"binary\0contents")?;
    append_chat_message_pinned(
        &root,
        &folder.id,
        "chat-1",
        &ChatMessage::turn("1".into(), "user", "Earlier request".into(), 1700000000000),
    )?;
    append_chat_message_pinned(
        &root,
        &folder.id,
        "chat-1",
        &ChatMessage::turn(
            "2".into(),
            "user",
            "Which seeds should I start next?".into(),
            1700000000001,
        ),
    )?;
    set_worker_instructions(&state, &folder.id, "Use the frost dates.", false)?;
    let cancel = AtomicBool::new(false);
    let ctx = folder_suggestion_context(&state, &folder, Path::new("Seeds"), &cancel)?;
    assert_eq!(ctx["folder"], "Garden/Seeds");
    assert_eq!(
        ctx["recentChats"][0]["request"],
        "Which seeds should I start next?"
    );
    assert_eq!(ctx["workerInstructions"], "Use the frost dates.");
    let rows = ctx["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["name"], "fake.md");
    assert!(rows[0].get("excerpt").is_none());
    assert_eq!(rows[1]["excerpt"], "Sow peas in March.");
    assert!(
        folder_suggestion_context(&state, &folder, Path::new("Seeds/Other Worker"), &cancel)
            .is_err()
    );
    assert!(folder_suggestion_context(&state, &folder, Path::new("../"), &cancel).is_err());
    assert!(
        folder_suggestion_context(&state, &folder, Path::new("Seeds"), &AtomicBool::new(true))
            .is_err()
    );
    Ok(())
}

#[test]
fn the_folder_context_caps_files_excerpts_and_recent_requests() -> io::Result<()> {
    use std::time::{Duration, SystemTime};
    let tmp = tempdir()?;
    let state = tmp.path().join("state");
    let root = tmp.path().join("Workshop");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    for n in 0..60 {
        fs::write(root.join(format!("note-{n}.txt")), "x".repeat(3_000))?;
    }
    for n in 0..6 {
        let id = format!("chat-{n}");
        append_chat_message_pinned(
            &root,
            &folder.id,
            &id,
            &ChatMessage::turn(
                "1".into(),
                "user",
                format!("Request {n} {}", "y".repeat(500)),
                1_700_000_000_000,
            ),
        )?;
        let log = fs::File::options()
            .write(true)
            .open(root.join(format!(".amplefile/conversations/{id}.jsonl")))?;
        log.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + n))?;
    }
    let json = folder_suggestion_context(&state, &folder, Path::new(""), &AtomicBool::new(false))?;
    let entries = json["items"].as_array().unwrap();
    assert_eq!(entries.len(), 32);
    let excerpts: Vec<_> = entries
        .iter()
        .filter_map(|item| item["excerpt"].as_str())
        .collect();
    assert_eq!(excerpts.len(), 3);
    assert!(excerpts.iter().all(|s| s.len() == 220));
    let chats = json["recentChats"].as_array().unwrap();
    assert_eq!(chats.len(), 4);
    for (chat, n) in chats.iter().zip((2..=5).rev()) {
        let request = chat["request"].as_str().unwrap();
        assert!(request.starts_with(&format!("Request {n} ")));
        assert_eq!(request.len(), 180);
    }
    Ok(())
}
