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
        ".amplefile-copy-2bf3866c-79c6-4f38-bfe4-aa56840fa891",
    ] {
        mkdir(&root, name);
    }
    for hidden in [true, false] {
        assert!(list_folder(&root, hidden)?.is_empty());
    }
    let ordinary = ".amplefile-copy-not-a-uuid";
    fs::write(root.join(ordinary), b"ordinary hidden file")?;
    assert_eq!(list_folder(&root, true)?[0].name, ordinary);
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
fn unreadable_connected_folder_manifest_keeps_its_bytes_and_identity() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempdir()?;
    let state = tmp.path().join("profile");
    let root = mkdir(tmp.path(), "folder");
    let manifest = mkdir(&root, ".amplefile").join("connected-folder.json");
    fs::write(&manifest, MANIFEST)?;
    let chmod = |mode| fs::set_permissions(&manifest, fs::Permissions::from_mode(mode));
    chmod(0)?;
    if fs::File::open(&manifest).is_ok() {
        // A privileged test runner can bypass mode bits. Exercise a no-follow
        // open failure in the same path without needing to change privileges.
        let original = tmp.path().join("portable.json");
        fs::rename(&manifest, &original)?;
        symlink(&original, &manifest)?;
        assert!(Registry::connect(&state, &root).is_err());
        assert_eq!(fs::read_link(&manifest)?, original);
        fs::remove_file(&manifest)?;
        fs::rename(&original, &manifest)?;
    } else {
        let error = Registry::connect(&state, &root).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
    assert!(Registry::load(&state)?.folders().is_empty());
    chmod(0o600)?;
    assert_eq!(fs::read_to_string(&manifest)?, MANIFEST);
    let folder = Registry::connect(&state, &root)?;
    let registered_manifest = fs::read(&manifest)?;
    chmod(0)?;
    if fs::File::open(&manifest).is_err() {
        assert_eq!(
            Registry::repair_identity(&state, &folder)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
    }
    chmod(0o600)?;
    assert_eq!(fs::read(&manifest)?, registered_manifest);
    assert_eq!(Registry::connect(&state, &root)?.id, folder.id);
    Ok(())
}

#[test]
fn connect_replaces_invalid_metadata_without_touching_content() -> io::Result<()> {
    let tmp = tempdir()?;
    let root = mkdir(tmp.path(), "ordinary");
    let state = tmp.path().join("state");
    let meta = mkdir(&root, ".amplefile");
    fs::write(meta.join("connected-folder.json"), b"{")?;
    fs::write(root.join("notes.txt"), b"keep these bytes")?;
    let (folder, minted) = Registry::connect_with_identity(&state, &root)?;
    assert!(minted);
    assert_eq!(read_identity(&root)?.unwrap().id, folder.id);
    assert_eq!(fs::read(root.join("notes.txt"))?, b"keep these bytes");
    assert_eq!(Registry::connect(&state, &root)?.id, folder.id);
    Ok(())
}

#[test]
fn renaming_a_registered_folder_preserves_foreign_manifest_fields() -> io::Result<()> {
    let temp = tempdir()?;
    let root = mkdir(temp.path(), "Folder");
    let state = temp.path().join("profile");
    let folder = Registry::connect(&state, &root)?;
    let manifest = root.join(".amplefile/connected-folder.json");
    let mut original: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    original["x"] = json!({"labels":["keep", "these"]});
    fs::write(&manifest, serde_json::to_vec(&original)?)?;

    let renamed = amplefile_core::rename_connected_folder(&state, &folder, "New Name")?;
    let saved: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    assert_eq!(saved["x"], original["x"]);
    assert_eq!(saved["id"], folder.id);
    assert_eq!(saved["createdAt"], original["createdAt"]);
    assert_eq!(saved["name"], "New Name");
    assert_eq!(saved["updatedAt"], renamed.updated_at);
    assert_eq!(Registry::load(&state)?.select(&folder.id)?.name, "New Name");
    Ok(())
}

#[test]
fn connecting_adopts_a_release_identity_with_a_version_or_date_variant() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("profile");
    for (serial, version, created_at) in [
        (1, Some(json!(2)), "2024-05-01T12:03:04.000Z"),
        (2, Some(json!(1)), "2024-05-01"),
        (3, None, "2024-05-01 12:03:04"),
    ] {
        let root = mkdir(temp.path(), &format!("Folder {serial}"));
        let metadata = mkdir(&root, ".amplefile");
        let manifest = metadata.join("connected-folder.json");
        let id = format!("space-{serial:016x}");
        let mut original = json!({
            "id":id,"name":"Imported","createdAt":created_at,
            "updatedAt":"2024-05-02","futureField":{"value":serial}
        });
        let expected_version = version.clone().unwrap_or(json!(1));
        if let Some(version) = version {
            original["version"] = version;
        }
        fs::write(&manifest, serde_json::to_vec(&original)?)?;
        let (registered, minted) = Registry::connect_with_identity(&state, &root)?;
        assert!(!minted);
        assert_eq!(registered.id, id);
        assert_eq!(registered.created_at, created_at);
        let canonical: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
        assert_eq!(canonical["version"], expected_version);
        assert_eq!(canonical["futureField"], original["futureField"]);
        assert_eq!(
            read_identity(&root)?.unwrap().version,
            expected_version.as_u64().unwrap() as u32
        );
        let renamed = amplefile_core::rename_connected_folder(&state, &registered, "Renamed")?;
        assert_eq!(renamed.id, id);
        let saved: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
        assert_eq!(saved["version"], expected_version);
        assert_eq!(saved["futureField"], original["futureField"]);
    }
    Ok(())
}

#[test]
fn a_registered_path_cannot_reconnect_over_another_registered_identity() -> io::Result<()> {
    let fixture = tempdir()?;
    let state = fixture.path().join("profile");
    let first = mkdir(fixture.path(), "First");
    let second = mkdir(fixture.path(), "Second");
    let first_id = Registry::connect(&state, &first)?.id;
    let second_id = Registry::connect(&state, &second)?.id;
    let first_manifest = first.join(".amplefile/connected-folder.json");
    let second_manifest = second.join(".amplefile/connected-folder.json");
    let original = fs::read(&second_manifest)?;
    fs::write(&first_manifest, &original)?;
    let refusal = Registry::connect_with_identity(&state, &first).unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "This Connected Folder identity is already linked to another folder."
    );
    assert_eq!(fs::read(&first_manifest)?, original);
    assert_eq!(fs::read(&second_manifest)?, original);
    let registry = Registry::load(&state)?;
    assert_eq!(registry.select(&first_id)?.root, first);
    assert_eq!(registry.select(&second_id)?.root, second);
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
    let row = json!({
        "id": legacy_id,
        "name": "Linux test folder",
        "connectedFolderRoot": root,
        "location": {
            "kind": "local",
            "storage": "linked"
        },
        "createdAt": "2026-12-07T06:30:00.076Z",
        "updatedAt": "2026-12-07T06:30:04.062Z",
        "carriedFromRelease": true
    });
    fs::write(
        state.join(REGISTRY),
        json!({"version":1,"connectedFolders":[row],"pendingRemovals":[],"futureOption":true})
            .to_string(),
    )?;
    let legacy_bytes = fs::read(state.join(REGISTRY))?;
    let registry = Registry::load(&state)?;
    assert_eq!(registry.select("LINUX TEST FOLDER")?.id, legacy_id);
    assert_eq!(fs::read(state.join(REGISTRY))?, legacy_bytes);
    assert_eq!(Registry::connect(&state, &root)?.id, legacy_id);
    let upgraded_bytes = fs::read(state.join(REGISTRY))?;
    let mut upgraded: Value = serde_json::from_slice(&upgraded_bytes)?;
    let binding = upgraded["connectedFolders"][0]
        .as_object_mut()
        .unwrap()
        .remove("rootBinding")
        .expect("the upgrade binds this directory");
    assert_eq!(binding["physical"], json!(&root));
    assert_eq!(upgraded, serde_json::from_slice::<Value>(&legacy_bytes)?);
    assert_eq!(Registry::connect(&state, &root)?.id, legacy_id);
    assert_eq!(fs::read(state.join(REGISTRY))?, upgraded_bytes);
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
fn pending_removals_refuse_without_overwriting() -> io::Result<()> {
    let tmp = tempdir()?;
    let state = tmp.path().join("profile");
    let root = mkdir(tmp.path(), "ordinary");
    let meta = mkdir(&root, ".amplefile");
    fs::write(meta.join("connected-folder.json"), MANIFEST)?;
    let f = Registry::connect(&state, &root)?;
    let mut reg: Value = serde_json::from_slice(&fs::read(state.join(REGISTRY))?)?;
    reg["connectedFolders"][0]["location"]["storage"] = json!("managed");
    reg["pendingRemovals"] =
        json!([{"connectedFolderId":f.id,"connectedFolderRoot":root,"storage":"managed"}]);
    fs::write(state.join(REGISTRY), reg.to_string())?;
    let child = mkdir(&root, "child");
    let refused = Registry::connect(&state, &child).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(
        refused.to_string(),
        "This folder belongs to a Connected Folder that is still being removed. Wait for its cleanup before registering it."
    );
    assert!(!child.join(".amplefile").exists());
    assert!(Registry::load(&state)?.folders().is_empty());
    assert_eq!(
        Registry::connect(&state, &root).unwrap_err().to_string(),
        "This Connected Folder is still being removed. Restart AmpleFile to retry its cleanup."
    );
    Ok(())
}

#[test]
fn connect_refusals_name_the_released_filesystem_boundaries() -> io::Result<()> {
    let tmp = tempdir()?;
    let parent = mkdir(tmp.path(), "holder");
    let state = mkdir(&parent, "profile");
    let ordinary = mkdir(tmp.path(), "ordinary");
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&ordinary, &link)?;
    use std::os::unix::ffi::OsStrExt;
    let reserved = mkdir(&ordinary, ".pi");
    let unencodable = ordinary.join(std::ffi::OsStr::from_bytes(b"non-utf8-\xff"));
    match fs::create_dir(&unencodable) {
        Ok(()) => assert_eq!(
            Registry::connect(&state, &unencodable)
                .unwrap_err()
                .to_string(),
            "Choose a content folder outside AmpleFile application data."
        ),
        #[cfg(target_os = "macos")]
        Err(e) if e.raw_os_error() == Some(rustix::io::Errno::ILSEQ.raw_os_error()) => {}
        Err(e) => return Err(e),
    }
    for (path, expected) in [
        (
            Path::new("/").to_path_buf(),
            "A filesystem root cannot be used as a Connected Folder.",
        ),
        (
            link.join("."),
            "A Connected Folder cannot be a symbolic link or junction.",
        ),
        (
            tmp.path().join("missing"),
            "The folder selected for this Connected Folder does not exist.",
        ),
        (
            parent,
            "Linked folders cannot contain, or be contained by, AmpleFile application data. Choose a different folder.",
        ),
        (
            mkdir(&state, "inside"),
            "Linked folders cannot contain, or be contained by, AmpleFile application data. Choose a different folder.",
        ),
        (
            reserved,
            "Choose a content folder outside AmpleFile application data.",
        ),
    ] {
        assert_eq!(
            Registry::connect(&state, &path).unwrap_err().to_string(),
            expected
        );
    }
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

#[test]
fn individual_file_notifications_match_a_fresh_listing() -> io::Result<()> {
    use amplefile_core::{entry_visible, read_folder_entry};
    use std::ffi::OsStr;
    let t = tempfile::tempdir()?;
    let root = t.path();
    fs::write(root.join("one"), "1")?;
    fs::write(root.join(".hidden"), "hide")?;
    fs::create_dir(root.join(".pi"))?;
    std::os::unix::fs::symlink("missing", root.join("broken"))?;
    for hidden in [true, false] {
        let rows = list_folder(root, hidden)?;
        for item in rows {
            let found = read_folder_entry(&item.path, hidden)?.unwrap();
            assert_eq!(
                (found.kind, found.path, found.size_bytes, found.modified),
                (item.kind, item.path, item.size_bytes, item.modified)
            );
        }
        assert!(read_folder_entry(&root.join(".pi"), hidden)?.is_none());
        assert_eq!(
            read_folder_entry(&root.join(".hidden"), hidden)?.is_some(),
            hidden
        );
    }
    assert!(!entry_visible(root, OsStr::new(".DS_Store"), true));
    fs::remove_file(root.join("one"))?;
    assert!(read_folder_entry(&root.join("one"), true)?.is_none());
    Ok(())
}

#[test]
fn recents_retains_released_lexical_order_for_equal_times_and_skips_linked_standard_roots()
-> std::io::Result<()> {
    use std::{
        fs,
        os::unix::fs::symlink,
        time::{Duration, SystemTime},
    };
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("working");
    fs::create_dir(&root)?;
    let state = tmp.path().join("state");
    amplefile_core::Registry::connect(&state, &root)?;
    let now = SystemTime::now();
    for i in (1..=205).rev() {
        let f = fs::File::create(root.join(format!("Item-{i:03}.txt")))?;
        f.set_times(fs::FileTimes::new().set_modified(now))?;
    }
    let old = fs::File::create(root.join("000-old"))?;
    old.set_times(fs::FileTimes::new().set_modified(now - Duration::from_secs(31 * 86400)))?;
    let outside = tmp.path().join("ordinary");
    fs::create_dir(&outside)?;
    fs::write(outside.join("alias-only"), b"")?;
    let alias = tmp.path().join("Downloads");
    symlink(&outside, &alias)?;
    let listed = amplefile_core::list_recents(&state, &[alias])?;
    let names = listed.iter().map(|r| r.name.as_str()).collect::<Vec<_>>();
    let want = (1..=200)
        .map(|i| format!("Item-{i:03}.txt"))
        .collect::<Vec<_>>();
    assert_eq!(names, want);
    Ok(())
}

#[test]
fn legacy_app_state_removed_intent_finishes_without_erasing_the_linked_folder() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("profile");
    let folder = mkdir(temp.path(), "Project");
    let f = Registry::connect(&state, &folder)?;
    fs::write(folder.join("notes.txt"), "portable bytes")?;
    let cache = state_for(&state, &folder);
    fs::create_dir_all(&cache)?;
    fs::write(cache.join("cache"), "old local state")?;
    let registry_file = state.join(REGISTRY);
    let mut raw: Value = serde_json::from_slice(&fs::read(&registry_file)?)?;
    raw["pendingRemovals"] = json!([{
        "connectedFolderId": f.id,
        "connectedFolderRoot": folder,
        "storage": "linked",
        "phase": "app-state-removed",
        "managedBase": null,
        "managedRootIdentity": null,
        "managedRootClaimed": false,
        "transactionId": "space-removal_4d12af4f-3b1d-4332-862b-47ea62c04a39"
    }]);
    fs::write(&registry_file, serde_json::to_vec(&raw)?)?;
    amplefile_core::recover_folder_edits(&state)?;
    let recovered: Value = serde_json::from_slice(&fs::read(&registry_file)?)?;
    assert_eq!(recovered["connectedFolders"], json!([]));
    assert_eq!(recovered["pendingRemovals"], json!([]));
    assert!(!cache.exists());
    assert_eq!(fs::read(folder.join("notes.txt"))?, b"portable bytes");
    assert_eq!(Registry::connect(&state, &folder)?.id, f.id);
    Ok(())
}

#[test]
fn reconnecting_a_released_written_registration_keeps_its_history_key() -> io::Result<()> {
    let fixture = tempdir()?;
    let state = fixture.path().join("profile");
    let storage = mkdir(fixture.path(), "Storage");
    let physical = mkdir(&storage, "Project");
    let alias = fixture.path().join("alias");
    symlink(&storage, &alias)?;
    let written = alias.join("Project");
    // Captured from the installed Linux 0.4.1 window journey. Substitute
    // only the disposable path so release-only field shapes reach the reader.
    let mut data: Value = serde_json::from_str(include_str!("fixtures/registry-linux-0.4.1.json"))?;
    let row = &mut data["connectedFolders"][0];
    row["connectedFolderRoot"] = json!(written);
    let id = row["id"].as_str().expect("released id").to_owned();
    let manifest = json!({"version":1,"id":id,"name":row["name"],
        "createdAt":row["createdAt"],"updatedAt":row["updatedAt"]});
    fs::create_dir(physical.join(".amplefile"))?;
    fs::write(
        physical.join(".amplefile/connected-folder.json"),
        serde_json::to_vec(&manifest)?,
    )?;
    fs::create_dir(&state)?;
    let file = state.join(REGISTRY);
    fs::write(&file, serde_json::to_vec(&data)?)?;
    fs::write(physical.join("notes.txt"), "original content")?;
    let registration = Registry::load(&state)?;
    let prior = registration.select(&id)?;
    let captured = amplefile_core::save_checkpoint(&state, prior, Some("Before reconnect"))?;
    let (reconnected, new_identity) = Registry::connect_with_identity(&state, &written)?;
    assert!(!new_identity);
    assert_eq!(reconnected.root, written);
    assert_eq!(reconnected.id, id);
    assert_eq!(
        list_checkpoints(&state, &written)?[0].checkpoint_id,
        captured.checkpoint.checkpoint_id
    );

    let other_storage = mkdir(fixture.path(), "Other storage");
    let other = mkdir(&other_storage, "Project");
    fs::remove_file(&alias)?;
    symlink(&other_storage, &alias)?;
    let before = fs::read(&file)?;
    let old_manifest = fs::read(physical.join(".amplefile/connected-folder.json"))?;
    let error = Registry::connect(&state, &written).unwrap_err();
    assert_eq!(
        error.to_string(),
        "The Connected Folder registration changed."
    );
    assert!(!other.join(".amplefile").exists());
    assert_eq!(fs::read(&file)?, before);
    assert_eq!(
        fs::read(physical.join(".amplefile/connected-folder.json"))?,
        old_manifest
    );
    Ok(())
}

#[test]
fn linked_registration_uses_the_chosen_path_and_migrates_preview_history() -> io::Result<()> {
    use sha2::{Digest, Sha256};
    let fixture = tempdir()?;
    let storage = mkdir(fixture.path(), "Storage");
    let alias = fixture.path().join("via-link");
    symlink(&storage, &alias)?;

    let fresh_state = fixture.path().join("fresh-profile");
    let fresh = mkdir(&alias, "Fresh");
    let folder = Registry::connect(&fresh_state, &fresh)?;
    let digest = Sha256::new()
        .chain_update(b"AmpleFile:connected-folder-id:v1\0")
        .chain_update(fresh.as_os_str().as_encoded_bytes())
        .finalize();
    assert_eq!(folder.id, format!("space-{}", &format!("{digest:x}")[..16]));
    assert_eq!(folder.name, "Fresh");
    assert_eq!(folder.root, fresh);

    let state = fixture.path().join("preview-profile");
    let physical = mkdir(&storage, "Project");
    let written = alias.join("Project");
    fs::write(physical.join("notes.txt"), "in History")?;
    let old = Registry::connect(&state, &physical)?;
    let captured = amplefile_core::save_checkpoint(&state, &old, Some("Before migration"))?;
    let migrated = Registry::connect(&state, &written)?;
    assert_eq!(migrated.id, old.id);
    assert_eq!(migrated.root, written);
    assert!(list_checkpoints(&state, &physical)?.is_empty());
    assert_eq!(
        list_checkpoints(&state, &written)?[0].checkpoint_id,
        captured.checkpoint.checkpoint_id
    );
    let reg = Registry::load(&state)?;
    assert_eq!(reg.context(&physical).map(|f| &f.id), Some(&old.id));
    assert_eq!(Registry::connect(&state, &physical)?.root, written);
    assert!(amplefile_core::assert_plain_path(&state, &storage, true).is_err());
    let from = physical.join("notes.txt");
    let pin = fs::metadata(&from)?;
    use std::os::unix::fs::MetadataExt;
    amplefile_core::move_path(
        &state,
        &from,
        &written.join("renamed.txt"),
        pin.dev(),
        pin.ino(),
    )?;
    assert_eq!(fs::read(written.join("renamed.txt"))?, b"in History");
    Ok(())
}

#[test]
fn retargeted_link_preserves_ownership_of_the_original_directory() -> io::Result<()> {
    let fixture = tempdir()?;
    let state = fixture.path().join("profile");
    let storage = mkdir(fixture.path(), "Storage");
    let original = mkdir(&storage, "Project");
    let elsewhere = mkdir(fixture.path(), "Elsewhere");
    let impostor = mkdir(&elsewhere, "Project");
    let alias = fixture.path().join("alias");
    symlink(&storage, &alias)?;
    let written = alias.join("Project");
    let registered = Registry::connect(&state, &written)?;
    let item = original.join("notes.txt");
    fs::write(&item, b"protected original")?;
    fs::remove_file(&alias)?;
    let unavailable = Registry::load(&state)?;
    assert_eq!(
        unavailable.context(&item).map(|folder| &folder.id),
        Some(&registered.id)
    );
    symlink(&elsewhere, &alias)?;

    let registry = Registry::load(&state)?;
    assert_eq!(
        registry.context(&item).map(|folder| &folder.id),
        Some(&registered.id)
    );
    let live = registry.select(&registered.id)?;
    assert!(live.is_root(&original));
    assert!(!live.is_root(&impostor));
    assert!(amplefile_core::assert_plain_path(&state, &item, false).is_err());
    assert!(amplefile_core::assert_plain_path(&state, &storage, true).is_err());
    assert!(Registry::repair_identity(&state, live).is_err());
    assert!(Registry::connect(&state, &written).is_err());
    assert!(!impostor.join(".amplefile").exists());
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let disk = tempfile::tempdir_in("/dev/shm")?;
        let copy = disk.path().join("would-be-copy.txt");
        let file = fs::metadata(&item)?;
        assert!(amplefile_core::move_path(&state, &item, &copy, file.dev(), file.ino()).is_err());
        assert!(!copy.exists());
        assert_eq!(fs::read(&item)?, b"protected original");
    }

    // A preview first upgraded after the retarget cannot discover the
    // old inode from the registry alone. Its portable identity still
    // fences destructive operations and repair must leave the new target alone.
    let path = state.join(REGISTRY);
    let pinned_registry = fs::read(&path)?;
    let mut legacy: Value = serde_json::from_slice(&pinned_registry)?;
    legacy["connectedFolders"][0]
        .as_object_mut()
        .unwrap()
        .remove("rootBinding");
    fs::write(&path, serde_json::to_vec(&legacy)?)?;
    let unbound = Registry::load(&state)?;
    assert!(amplefile_core::assert_plain_path(&state, &item, false).is_err());
    assert!(Registry::repair_identity(&state, unbound.select(&registered.id)?).is_err());
    assert!(!impostor.join(".amplefile").exists());
    fs::write(&path, pinned_registry)?;

    // Even if neither recorded spelling names the original anymore, its
    // inode still fences direct access to the directory and its contents.
    let moved = elsewhere.join("Moved Project");
    fs::rename(&original, &moved)?;
    assert_eq!(
        registry
            .context(&moved.join("notes.txt"))
            .map(|folder| &folder.id),
        Some(&registered.id)
    );
    assert!(amplefile_core::assert_plain_path(&state, &moved.join("notes.txt"), false).is_err());
    let reopened = Registry::connect(&state, &moved)?;
    assert_eq!(reopened.id, registered.id);
    assert_eq!(fs::read(moved.join("notes.txt"))?, b"protected original");
    Ok(())
}

#[test]
fn linked_root_recreates_missing_metadata_under_the_original_binding() -> io::Result<()> {
    let fixture = tempdir()?;
    let state = fixture.path().join("profile");
    let storage = mkdir(fixture.path(), "Storage");
    let physical = mkdir(&storage, "Project");
    let alias = fixture.path().join("alias");
    symlink(&storage, &alias)?;
    let written = alias.join("Project");
    let registered = Registry::connect(&state, &written)?;

    fs::remove_dir_all(physical.join(".amplefile"))?;
    Registry::repair_identity(&state, &registered)?;
    assert_eq!(
        amplefile_core::read_identity(&physical)?
            .expect("repaired manifest")
            .id,
        registered.id
    );
    fs::remove_dir_all(physical.join(".amplefile"))?;
    let (reconnected, minted) = Registry::connect_with_identity(&state, &written)?;
    assert!(!minted);
    assert_eq!(reconnected.id, registered.id);
    assert_eq!(reconnected.root, written);
    assert_eq!(
        amplefile_core::read_identity(&physical)?
            .expect("reconnected manifest")
            .id,
        registered.id
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn root_binding_survives_shifted_device_number_and_upgrades_legacy_bindings() -> io::Result<()> {
    use std::sync::atomic::AtomicBool;

    let fixture = tempdir()?;
    let state = fixture.path().join("profile");
    let storage = mkdir(fixture.path(), "Storage");
    let original = mkdir(&storage, "Project");
    let elsewhere = mkdir(fixture.path(), "Elsewhere");
    let impostor = mkdir(&elsewhere, "Project");
    let alias = fixture.path().join("alias");
    symlink(&storage, &alias)?;
    let written = alias.join("Project");
    fs::write(original.join("notes.txt"), b"hello from btrfs")?;

    let registered = Registry::connect(&state, &written)?;
    let registry_path = state.join(REGISTRY);
    let mut doc: Value = serde_json::from_slice(&fs::read(&registry_path)?)?;
    let binding = doc["connectedFolders"][0]["rootBinding"]
        .as_object_mut()
        .expect("connected folder persists rootBinding");
    let saved_fsid = binding
        .get("filesystem")
        .and_then(Value::as_u64)
        .expect("Linux binding records persistent filesystem id");
    assert_ne!(saved_fsid, 0);
    let shifted_device = binding["device"].as_u64().unwrap().wrapping_add(17_000);

    // 1. Modern binding with persistent filesystem id survives an ephemeral st_dev shift.
    binding.insert("device".into(), json!(shifted_device));
    fs::write(&registry_path, serde_json::to_vec(&doc)?)?;
    let loaded = Registry::load(&state)?;
    let found = loaded
        .root_at(&original)
        .expect("root_at still resolves after st_dev shift");
    assert_eq!(found.id, registered.id);
    assert!(found.is_root(&original));
    assert!(found.is_root(&written));
    assert!(!found.is_root(&impostor));
    let ctx = amplefile_core::folder_suggestion_context(
        &state,
        found,
        Path::new(""),
        &AtomicBool::new(false),
    )?;
    assert_eq!(ctx["folder"], "Project");
    assert!(amplefile_core::assert_plain_path(&state, &original.join("notes.txt"), false).is_err());

    // 2. Legacy pre-fix binding (no filesystem id + shifted st_dev) heals in memory on load
    //    without mutating disk, then upgrades durably on startup recovery.
    let mut legacy_doc = doc.clone();
    legacy_doc["connectedFolders"][0]["rootBinding"]
        .as_object_mut()
        .unwrap()
        .remove("filesystem");
    let legacy_bytes = serde_json::to_vec(&legacy_doc)?;
    fs::write(&registry_path, &legacy_bytes)?;

    let loaded_legacy = Registry::load(&state)?;
    assert_eq!(
        fs::read(&registry_path)?,
        legacy_bytes,
        "read-only Registry::load must not mutate disk"
    );
    let healed = loaded_legacy
        .root_at(&original)
        .expect("legacy binding heals in memory when physical path, inode, and manifest match");
    assert_eq!(healed.id, registered.id);
    assert!(
        amplefile_core::folder_suggestion_context(
            &state,
            healed,
            Path::new(""),
            &AtomicBool::new(false),
        )
        .is_ok()
    );

    // Retargeting the symlink to an impostor still fails against the healed binding.
    fs::remove_file(&alias)?;
    symlink(&elsewhere, &alias)?;
    let retargeted = Registry::load(&state)?;
    assert!(retargeted.root_at(&impostor).is_none());
    assert!(!retargeted.select(&registered.id)?.is_root(&impostor));
    assert!(Registry::connect(&state, &written).is_err());
    assert!(!impostor.join(".amplefile").exists());

    // Restore alias and verify startup recovery persists the upgraded binding.
    fs::remove_file(&alias)?;
    symlink(&storage, &alias)?;
    amplefile_core::recover_folder_edits(&state)?;
    let persisted: Value = serde_json::from_slice(&fs::read(&registry_path)?)?;
    assert_eq!(
        persisted["connectedFolders"][0]["rootBinding"]["filesystem"].as_u64(),
        Some(saved_fsid)
    );
    assert_ne!(
        persisted["connectedFolders"][0]["rootBinding"]["device"].as_u64(),
        Some(shifted_device)
    );

    // 3. A legacy binding with shifted st_dev and mismatched/missing manifest at physical
    //    must NOT be upgraded.
    let mut wrong_manifest_doc = legacy_doc;
    wrong_manifest_doc["connectedFolders"][0]["rootBinding"]["inode"] = json!(u64::MAX - 7);
    fs::write(&registry_path, serde_json::to_vec(&wrong_manifest_doc)?)?;
    let mismatch = Registry::load(&state)?;
    assert!(mismatch.root_at(&original).is_none());
    Ok(())
}
