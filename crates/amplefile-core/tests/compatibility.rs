use amplefile_core::{
    ChatMessage, EntryKind, Registry, append_chat_message_pinned, list_chats, list_checkpoints,
    list_folder, read_chat, read_identity, read_role_purpose,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    thread,
};
use tempfile::tempdir;

// Portable records from the Linux 0.4.1 release smoke fixture. Omit the
// machine-specific shell command in the assistant's work trail.
const MANIFEST: &str = include_str!("fixtures/connected-folder.json");
const CHAT: &str = include_str!("fixtures/chat.jsonl");
const CHECKPOINT: &str = include_str!("fixtures/checkpoint.json");
const REGISTRY: &str = "connected-folder-registry.json";

fn mkdir(base: &Path, name: &str) -> PathBuf {
    let dir = base.join(name);
    fs::create_dir_all(&dir).unwrap();
    dir
}
fn state_for(state: &Path, path: &Path) -> PathBuf {
    let basename = path
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .replace(' ', "-");
    let hash = format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()));
    state
        .join("state/connected-folders")
        .join(format!("{basename}-{}", &hash[..16]))
}

#[test]
fn browsing_and_context_do_not_initialize_content_or_state() -> io::Result<()> {
    let tmp = tempdir()?;
    let root = mkdir(tmp.path(), "ordinary");
    let state = tmp.path().join("missing");
    fs::write(root.join("file10"), b"ten")?;
    fs::write(root.join("file2"), b"two")?;
    mkdir(&root, "Items");
    fs::write(root.join(".notes"), "x")?;
    symlink("missing", root.join("link"))?;
    let items = list_folder(&root, false)?;
    assert_eq!(
        items.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["Items", "file2", "file10", "link"]
    );
    assert_eq!(items[0].kind, EntryKind::Folder);
    assert_eq!(items[1].size_bytes, Some(3));
    assert_eq!(items[3].kind, EntryKind::Symlink);
    assert_eq!(list_folder(&root, true)?.len(), 5);
    assert!(Registry::load(&state)?.folders().is_empty());
    assert!(read_identity(&root)?.is_none());
    assert!(list_chats(&root)?.is_empty());
    assert!(list_checkpoints(&state, &root)?.is_empty());
    assert!(!root.join(".amplefile").exists());
    assert!(!state.exists());
    Ok(())
}

#[test]
fn hidden_metadata_aliases_and_links_are_never_exposed() -> io::Result<()> {
    let tmp = tempdir()?;
    let root = mkdir(tmp.path(), "test");
    for name in [
        ".PI",
        "．ｐｉ",
        ".amp\u{200b}lefile",
        ".work-fold",
        ".DS_Store",
        "~$Word.docx",
        ".~lock.table#",
    ] {
        mkdir(&root, name);
    }
    for hidden in [true, false] {
        assert!(list_folder(&root, hidden)?.is_empty());
    }
    symlink(root.join(".PI"), root.join("link"))?;
    assert!(list_folder(&root.join("link"), true).is_err());
    let state = tmp.path().join("state");
    let external = mkdir(tmp.path(), "external");
    symlink(&external, root.join(".amplefile"))?;
    assert!(Registry::connect(&state, &root).is_err());
    assert_eq!(fs::read_dir(&external)?.count(), 0);
    assert!(list_chats(&root).is_err());
    assert!(read_identity(&root).is_err());
    Ok(())
}

#[test]
fn reads_existing_profile_chat_role_and_machine_history() -> io::Result<()> {
    let tmp = tempdir()?;
    let root = mkdir(tmp.path(), "Linux test folder");
    let state = mkdir(tmp.path(), "state");
    let meta = mkdir(&root, ".amplefile");
    let logs = mkdir(&meta, "conversations");
    fs::write(meta.join("connected-folder.json"), MANIFEST)?;
    fs::write(
        logs.join("chat-test.jsonl"),
        format!("{CHAT}corrupted line\n"),
    )?;
    fs::write(
        meta.join("role.json"),
        json!({"version":1,"purpose":format!("  Review\n   {}","x".repeat(300)),"askFor": ["a"]})
            .to_string(),
    )?;
    let legacy_id = read_identity(&root)?.unwrap().id;
    let row = json!({"id":legacy_id,"name":"Linux test folder","connectedFolderRoot":root,"location":{"kind":"local","storage":"linked"},"createdAt":"2026-12-07T06:30:00.076Z","updatedAt":"2026-12-07T06:30:04.062Z","carriedFromRelease":true});
    fs::write(
        state.join(REGISTRY),
        json!({"version":1,"connectedFolders":[row],"pendingRemovals":[],"futureOption":true})
            .to_string(),
    )?;
    let legacy_bytes = fs::read(state.join(REGISTRY))?;
    let registry = Registry::load(&state)?;
    assert_eq!(registry.select("LINUX TEST FOLDER")?.id, legacy_id);
    assert_eq!(Registry::connect(&state, &root)?.id, legacy_id);
    assert_eq!(fs::read(state.join(REGISTRY))?, legacy_bytes);
    assert_eq!(
        fs::read_to_string(meta.join("connected-folder.json"))?,
        MANIFEST
    );
    assert_eq!(read_role_purpose(&root)?.unwrap().len(), 280);
    let chat = &list_chats(&root)?[0];
    assert_eq!(chat.title, "Linux persistence fixture");
    assert_eq!(chat.id, "chat-test");
    assert!(
        read_chat(&root, &chat.id)?
            .iter()
            .any(|msg| msg.role == "assistant" && msg.details.contains_key("turnId"))
    );
    let history = mkdir(&state_for(&state, &root), "history/checkpoints");
    fs::write(history.join("checkpoint.json"), CHECKPOINT)?;
    fs::write(history.join("broken.json"), "not JSON")?;
    let cp = &list_checkpoints(&state, &root)?[0];
    assert_eq!(cp.reason, "pre_add");
    assert_eq!(cp.file_count, 0);
    let child = mkdir(&root, "child");
    Registry::connect(&state, &child)?;
    let registry = Registry::load(&state)?;
    let child = registry.context(&child.join("deep/file")).unwrap();
    assert_eq!(registry.parent(child).unwrap().id, legacy_id);
    let value: Value = serde_json::from_slice(&fs::read(state.join(REGISTRY))?)?;
    assert_eq!(value["futureOption"], true);
    assert_eq!(value["connectedFolders"][0]["carriedFromRelease"], true);
    Ok(())
}

#[test]
fn connect_is_concurrent_replayable_preserves_identity_and_moves_legacy_history() -> io::Result<()>
{
    let tmp = tempdir()?;
    let root = mkdir(tmp.path(), "First Root");
    let state = tmp.path().join("profile");
    fs::write(root.join("My File"), [0, 128, 255])?;
    let connected = thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| Registry::connect(&state, &root)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect::<io::Result<Vec<_>>>()
    })?;
    assert!(connected.iter().all(|f| f.id == connected[0].id));
    assert_eq!(Registry::load(&state)?.folders().len(), 1);
    let hash = format!(
        "{:x}",
        Sha256::digest(
            [
                b"AmpleFile:connected-folder-id:v1\0".as_slice(),
                root.as_os_str().as_encoded_bytes()
            ]
            .concat()
        )
    );
    assert_eq!(connected[0].id, format!("space-{}", &hash[..16]));
    let old = mkdir(&state_for(&state, &root), "history/checkpoints");
    fs::write(old.join("checkpoint.json"), CHECKPOINT)?;
    let copy = mkdir(tmp.path(), "copy");
    let meta = mkdir(&copy, ".amplefile");
    fs::copy(
        root.join(".amplefile/connected-folder.json"),
        meta.join("connected-folder.json"),
    )?;
    assert!(Registry::connect(&state, &copy).is_err());
    let moved = tmp.path().join("Moved Root");
    fs::rename(&root, &moved)?;
    let registered = Registry::connect(&state, &moved)?;
    assert_eq!(registered.id, connected[0].id);
    assert_eq!(list_checkpoints(&state, &moved)?.len(), 1);
    assert!(!old.exists());
    assert_eq!(fs::read(moved.join("My File"))?, [0, 128, 255]);
    assert_eq!(
        Registry::load(&state)?.context(&moved).unwrap().id,
        registered.id
    );
    Ok(())
}

#[test]
fn pending_removals_and_damaged_identity_refuse_without_overwriting() -> io::Result<()> {
    let tmp = tempdir()?;
    let state = tmp.path().join("profile");
    let root = mkdir(tmp.path(), "ordinary");
    let meta = mkdir(&root, ".amplefile");
    fs::write(meta.join("connected-folder.json"), "broken")?;
    assert!(Registry::connect(&state, &root).is_err());
    assert_eq!(
        fs::read_to_string(meta.join("connected-folder.json"))?,
        "broken"
    );
    fs::write(meta.join("connected-folder.json"), MANIFEST)?;
    let f = Registry::connect(&state, &root)?;
    let mut reg: Value = serde_json::from_slice(&fs::read(state.join(REGISTRY))?)?;
    reg["connectedFolders"][0]["location"]["storage"] = json!("managed");
    reg["pendingRemovals"] =
        json!([{"connectedFolderId":f.id,"connectedFolderRoot":root,"storage":"managed"}]);
    fs::write(state.join(REGISTRY), reg.to_string())?;
    let child = mkdir(&root, "child");
    assert!(Registry::connect(&state, &child).is_err());
    assert!(!child.join(".amplefile").exists());
    assert!(Registry::load(&state)?.folders().is_empty());
    assert!(Registry::connect(&state, &root).is_err());
    Ok(())
}

#[test]
fn portable_append_replays_and_pins_identity_preserving_unterminated_records() -> io::Result<()> {
    let tmp = tempdir()?;
    let state = tmp.path().join("profile");
    let root = mkdir(tmp.path(), "folder");
    let f = Registry::connect(&state, &root)?;
    let message = ChatMessage::turn("reply-1".into(), "assistant", "saved".into(), 1416268800000);
    let dir = mkdir(&root, ".amplefile/conversations");
    let log = dir.join("chat-a.jsonl");
    fs::write(&log, format!("{CHAT}incomplete"))?;
    thread::scope(|scope| {
        let threads: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| append_chat_message_pinned(&root, &f.id, "chat-a", &message)))
            .collect();
        for t in threads {
            t.join().unwrap().unwrap();
        }
    });
    assert_eq!(
        read_chat(&root, "chat-a")?
            .iter()
            .filter(|m| m.id == "reply-1")
            .count(),
        1
    );
    let bytes = fs::read(&log)?;
    assert!(bytes.starts_with(format!("{CHAT}incomplete\n").as_bytes()));
    assert!(
        append_chat_message_pinned(&root, "space-aa00000000000000", "chat-a", &message).is_err()
    );
    assert!(append_chat_message_pinned(&root, &f.id, "../other", &message).is_err());
    let mut reused = message.clone();
    reused.content = "collision".into();
    assert!(append_chat_message_pinned(&root, &f.id, "chat-a", &reused).is_err());
    assert_eq!(fs::read(&log)?, bytes);
    let personal = tmp.path().join("notes.txt");
    fs::write(&personal, "mine")?;
    fs::hard_link(&personal, dir.join("chat-b.jsonl"))?;
    symlink(&personal, dir.join("chat-c.jsonl"))?;
    for chat in ["chat-b", "chat-c"] {
        assert!(append_chat_message_pinned(&root, &f.id, chat, &message).is_err());
    }
    assert_eq!(fs::read_to_string(personal)?, "mine");
    Ok(())
}
