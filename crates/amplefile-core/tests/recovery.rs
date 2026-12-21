use amplefile_core::{
    Registry, delete_entry, list_checkpoints, list_recently_deleted,
    restore_deleted_file_checkpoint, restore_recently_deleted,
};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::Path,
};
use tempfile::tempdir;
#[path = "support/recovery_metadata.rs"]
mod recovery_metadata;
use recovery_metadata::needs_original;

#[test]
fn verified_file_delete_restores_original_bytes_with_forward_restore_point() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let path = Path::new("notes.txt");
    fs::write(root.join(path), b"recover me")?;
    fs::set_permissions(root.join(path), fs::Permissions::from_mode(0o644))?;
    let preserve = needs_original(&root.join(path))?;
    let inode = fs::metadata(root.join(path))?.ino();
    let deleted = delete_entry(&state, &folder, path, "unit")?;
    assert!(deleted.deleted);
    assert!(!root.join(path).exists());
    if preserve {
        assert_eq!(deleted.recovery["kind"], "recently-deleted");
        restore_recently_deleted(&state, deleted.recovery["entryId"].as_str().unwrap())?;
        assert_eq!(fs::metadata(root.join(path))?.ino(), inode);
        assert_eq!(fs::read(root.join(path))?, b"recover me");
        assert!(list_recently_deleted(&state)?.entries.is_empty());
        return Ok(());
    }
    assert_eq!(deleted.recovery["kind"], "history");
    fs::write(root.join(path), "arrived later")?;
    fs::set_permissions(root.join(path), fs::Permissions::from_mode(0o644))?;
    let restored = restore_deleted_file_checkpoint(&state, &folder, &deleted.safety_checkpoint_id)?;
    assert!(restored.previous_hash_sha256.is_some());
    assert_eq!(fs::read(root.join(path))?, b"recover me");
    assert_eq!(fs::metadata(root.join(path))?.mode() & 0o777, 0o600);
    assert!(
        list_checkpoints(&state, &root)?
            .iter()
            .any(|cp| cp.checkpoint_id == restored.safety_checkpoint_id)
    );
    assert!(list_recently_deleted(&state)?.entries.is_empty());
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn mac_deletion_restores_flagged_files_and_access_policies_whole() -> io::Result<()> {
    use std::process::Command;

    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("work");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    for (name, tool, args) in [
        ("hidden", "/usr/bin/chflags", &["hidden"][..]),
        ("policy", "/bin/chmod", &["+a", "everyone allow read"][..]),
    ] {
        let file = root.join(name);
        fs::write(&file, name)?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
        assert!(Command::new(tool).args(args).arg(&file).status()?.success());
        let inspect = || Command::new("/bin/ls").arg("-leO").arg(&file).output();
        let before = inspect()?;
        assert!(before.status.success());
        let inode = fs::metadata(&file)?.ino();
        let result = delete_entry(&state, &folder, Path::new(name), "mac-metadata")?;
        assert!(!file.exists());
        assert_eq!(result.recovery["kind"], "recently-deleted");
        restore_recently_deleted(&state, result.recovery["entryId"].as_str().unwrap())?;
        assert_eq!(fs::metadata(&file)?.ino(), inode);
        assert_eq!(fs::read_to_string(&file)?, name);
        assert_eq!(inspect()?.stdout, before.stdout);
    }
    Ok(())
}

#[test]
fn deletion_preserves_modes_links_and_attributes_through_recovery() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    for (name, mode) in [
        ("private.txt", 0o600),
        ("shared.txt", 0o664),
        ("executable", 0o755),
        ("linked.txt", 0o644),
    ] {
        let path = root.join(name);
        fs::write(&path, name)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
        if name == "linked.txt" {
            fs::hard_link(&path, temp.path().join("outside.txt"))?;
            xattr::set(&path, "user.amplefile-test", b"fixture")?;
        }
        let before = fs::metadata(&path)?;
        let deleted = delete_entry(&state, &folder, Path::new(name), "test-delete")?;
        assert!(deleted.deleted);
        assert_eq!(deleted.recovery["kind"], "recently-deleted");
        assert!(amplefile_core::list_file_versions(&state, &folder, Path::new(name))?.is_empty());
        assert!(!path.exists());
        restore_recently_deleted(&state, deleted.recovery["entryId"].as_str().unwrap())?;
        let after = fs::metadata(&path)?;
        assert_eq!(after.mode() & 0o7777, mode);
        assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
        assert_eq!((after.ino(), after.nlink()), (before.ino(), before.nlink()));
        if name == "linked.txt" {
            assert_eq!(
                xattr::get(&path, "user.amplefile-test")?.as_deref(),
                Some(b"fixture".as_slice())
            );
        }
        assert_eq!(fs::read_to_string(&path)?, name);
    }
    assert_eq!(
        fs::read_to_string(temp.path().join("outside.txt"))?,
        "linked.txt"
    );
    assert!(list_recently_deleted(&state)?.entries.is_empty());

    let tree = root.join("ordinary");
    let restricted = tree.join("private");
    fs::create_dir_all(&restricted)?;
    fs::set_permissions(&restricted, fs::Permissions::from_mode(0o700))?;
    fs::write(restricted.join("notes.txt"), "private by ancestry")?;
    let excluded = if needs_original(&tree)? {
        "ordinary"
    } else {
        "ordinary/private"
    };
    let deleted = delete_entry(&state, &folder, Path::new("ordinary"), "test-delete")?;
    assert_eq!(
        deleted.recovery["uncovered"],
        serde_json::json!([
            {"path":excluded,"reason":"excluded"}
        ])
    );
    assert!(
        amplefile_core::list_file_versions(
            &state,
            &folder,
            Path::new("ordinary/private/notes.txt")
        )?
        .is_empty()
    );
    restore_recently_deleted(&state, deleted.recovery["entryId"].as_str().unwrap())?;
    assert_eq!(fs::metadata(restricted)?.mode() & 0o7777, 0o700);
    Ok(())
}

#[test]
fn deleting_an_ordinary_tree_restores_its_files_and_empty_folders_from_history() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    let tree = root.join("collection");
    fs::create_dir_all(tree.join("notes/empty"))?;
    fs::write(tree.join("notes/index.txt"), b"Index")?;
    fs::write(tree.join("readme.txt"), b"Read this first")?;
    let folder = Registry::connect(&state, &root)?;

    let preserve = needs_original(&tree)?;
    let deleted = delete_entry(&state, &folder, Path::new("collection"), "test-delete")?;
    assert!(deleted.deleted);
    assert!(!tree.exists());
    if preserve {
        assert_eq!(deleted.recovery["kind"], "recently-deleted");
        restore_recently_deleted(&state, deleted.recovery["entryId"].as_str().unwrap())?;
    } else {
        assert_eq!(deleted.recovery["kind"], "history");
        amplefile_core::restore_checkpoint(&state, &folder, &deleted.safety_checkpoint_id)?;
        assert_eq!(fs::metadata(tree.join("readme.txt"))?.mode() & 0o077, 0);
    }
    assert!(list_recently_deleted(&state)?.entries.is_empty());
    assert_eq!(fs::read(tree.join("notes/index.txt"))?, b"Index");
    assert_eq!(fs::read(tree.join("readme.txt"))?, b"Read this first");
    assert!(tree.join("notes/empty").is_dir());
    Ok(())
}

#[test]
fn uncovered_move_keeps_inode_attributes_children_and_symlink_collision_recovers() -> io::Result<()>
{
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let data = root.join("collection");
    fs::create_dir(&data)?;
    fs::create_dir(data.join(".pi"))?;
    fs::write(data.join(".pi/document"), "kept")?;
    let original = fs::metadata(&data)?;
    let deleted = delete_entry(&state, &folder, Path::new("collection"), "test-receipt")?;
    assert_eq!(deleted.recovery["kind"], "recently-deleted");
    assert!(!data.exists());
    let records = list_recently_deleted(&state)?;
    assert_eq!(records.entries.len(), 1);
    assert_eq!(records.entries[0]["receiptId"], "test-receipt");
    assert_eq!(records.entries[0]["restorable"], "in-place");
    fs::create_dir(&data)?;
    let result = restore_recently_deleted(&state, records.entries[0]["id"].as_str().unwrap())?;
    assert_eq!(result.restored["path"], "collection-2");
    assert_eq!(result.restored["renamed"], true);
    assert_eq!(
        fs::metadata(root.join("collection-2"))?.ino(),
        original.ino()
    );
    assert_eq!(fs::read(root.join("collection-2/.pi/document"))?, b"kept");
    assert!(list_recently_deleted(&state)?.entries.is_empty());
    let outside = temp.path().join("outside");
    fs::write(&outside, "leave alone")?;
    symlink(&outside, root.join("link"))?;
    let d = delete_entry(&state, &folder, Path::new("link"), "test-link")?;
    assert_eq!(d.recovery["uncovered"][0]["reason"], "symbolic_link");
    restore_recently_deleted(&state, d.recovery["entryId"].as_str().unwrap())?;
    assert_eq!(fs::read_link(root.join("link"))?, outside);
    assert_eq!(fs::read(outside)?, b"leave alone");
    Ok(())
}

#[test]
fn a_partial_checkpoint_names_the_actual_uncovered_paths() -> io::Result<()> {
    let scratch = tempdir()?;
    let state = scratch.path().join("state");
    let root = scratch.path().join("folder");
    let selected = root.join("collection");
    fs::create_dir_all(&selected)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(selected.join("notes.txt"), b"captured notes")?;
    fs::File::create(selected.join("raw.dat"))?.set_len(128 * 1024 * 1024)?;
    symlink("notes.txt", selected.join("latest"))?;
    let preserve = needs_original(&selected)?;
    let row = delete_entry(&state, &folder, Path::new("collection"), "uncovered-files")?;
    assert!(!selected.exists());
    assert_eq!(row.recovery["kind"], "recently-deleted");
    let uncovered = if preserve {
        serde_json::json!([{"path":"collection","reason":"excluded"}])
    } else {
        serde_json::json!([
            {"path":"collection/latest","reason":"symbolic_link"},
            {"path":"collection/raw.dat","reason":"too_large"}
        ])
    };
    assert_eq!(row.recovery["uncovered"], uncovered);
    let id = row.recovery["entryId"].as_str().unwrap();
    let deleted = list_recently_deleted(&state)?;
    assert_eq!(deleted.entries[0]["uncovered"], uncovered);
    restore_recently_deleted(&state, id)?;
    assert_eq!(fs::read(selected.join("notes.txt"))?, b"captured notes");
    assert_eq!(
        fs::metadata(selected.join("raw.dat"))?.len(),
        128 * 1024 * 1024
    );
    assert_eq!(
        fs::read_link(selected.join("latest"))?,
        Path::new("notes.txt")
    );
    Ok(())
}

#[test]
fn restoring_during_a_turn_excludes_the_recovered_path_from_undo_and_handoffs() -> io::Result<()> {
    use amplefile_core::{
        checkpoint_handoff, finish_turn_checkpoint, start_turn_checkpoint, undo_worker_changes,
    };
    let fixture = tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("folder");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let private = root.join("notes.txt");
    fs::write(&private, "restored by the person")?;
    fs::set_permissions(&private, fs::Permissions::from_mode(0o600))?;
    let deleted = delete_entry(&state, &folder, Path::new("notes.txt"), "delete")?;
    let entry = deleted.recovery["entryId"].as_str().unwrap();
    fs::write(&private, "an existing replacement")?;

    let before = start_turn_checkpoint(&state, &folder)?;
    let restored = restore_recently_deleted(&state, entry)?;
    assert_eq!(restored.restored["path"], "notes (2).txt");
    fs::write(root.join("worker.txt"), "Worker output")?;
    let turn = finish_turn_checkpoint(&state, &folder, &before)?;
    assert_eq!(
        turn.files
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        ["worker.txt"]
    );
    let handoff = checkpoint_handoff(&state, &folder, &before, &turn.after_checkpoint_id, |_| {
        true
    })?;
    assert_eq!(
        handoff.files().map(|(path, _)| path).collect::<Vec<_>>(),
        ["worker.txt"]
    );
    drop(handoff);

    let undone = undo_worker_changes(&state, &folder, &before, &turn.after_checkpoint_id)?;
    assert_eq!(undone["undone"], serde_json::json!(["worker.txt"]));
    assert!(!root.join("worker.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("notes (2).txt"))?,
        "restored by the person"
    );
    assert_eq!(fs::read_to_string(private)?, "an existing replacement");
    Ok(())
}

#[test]
fn registration_and_store_errors_leave_original_intact() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    let child = root.join("folder/nested");
    fs::create_dir_all(&child)?;
    let folder = Registry::connect(&state, &root)?;
    Registry::connect(&state, &child)?;
    let error = delete_entry(&state, &folder, Path::new("folder"), "test").unwrap_err();
    let manager = if cfg!(target_os = "macos") {
        "Finder"
    } else {
        "your file manager"
    };
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(
        error.to_string(),
        format!(
            "folder holds the folder/nested Connected Folder, which has its own Worker. Remove that Connected Folder from AmpleFile first, or change it in {manager}."
        )
    );
    assert!(child.exists());
    fs::create_dir_all(root.join("ordinary/.pi"))?;
    fs::write(root.join("ordinary/user.data"), "all there")?;
    fs::write(state.join("recently-deleted"), "blocked")?;
    assert!(delete_entry(&state, &folder, Path::new("ordinary"), "test").is_err());
    assert_eq!(fs::read(root.join("ordinary/user.data"))?, b"all there");
    assert!(list_checkpoints(&state, &root)?.is_empty());
    Ok(())
}

#[test]
fn automation_delta_and_copy_refuse_to_cross_a_new_owner() -> io::Result<()> {
    use amplefile_core::{
        checkpoint_changed_files, checkpoint_created_files, copy_from_connected_folder,
        save_checkpoint,
    };
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let source = temp.path().join("source");
    let dest = temp.path().join("dest");
    fs::create_dir_all(source.join("later"))?;
    fs::create_dir(&dest)?;
    let a = Registry::connect(&state, &source)?;
    let b = Registry::connect(&state, &dest)?;
    fs::write(source.join("old"), "one")?;
    let before = save_checkpoint(&state, &a, None)?.checkpoint.checkpoint_id;
    fs::write(source.join("old"), "two")?;
    fs::write(source.join("later/new"), "new")?;
    let after = save_checkpoint(&state, &a, None)?.checkpoint.checkpoint_id;
    let changed = checkpoint_changed_files(&state, &a, &before, &after)?;
    assert_eq!(changed, [Path::new("later/new"), Path::new("old")]);
    assert_eq!(
        checkpoint_created_files(&state, &a, &before, &after)?,
        [Path::new("later/new")]
    );
    copy_from_connected_folder(&state, &a, &changed, &b, Path::new("inbox"))?;
    assert_eq!(fs::read(dest.join("inbox/new"))?, b"new");
    assert_eq!(fs::read(dest.join("inbox/old"))?, b"two");
    Registry::connect(&state, &source.join("later"))?;
    assert!(copy_from_connected_folder(&state, &a, &changed, &b, Path::new("refused")).is_err());
    assert!(!dest.join("refused").exists());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn recovery_repairs_interrupted_records_and_roundtrips_directory_across_volumes() -> io::Result<()>
{
    use amplefile_core::{
        Registry, delete_entry, list_recently_deleted, purge_expired_recently_deleted,
        restore_recently_deleted, set_recently_deleted_retention,
    };
    use std::os::unix::fs::MetadataExt;
    let tmp = tempfile::tempdir()?;
    let mount = tempfile::Builder::new()
        .prefix("amplefile-recovery-")
        .tempdir_in("/dev/shm")?;
    if fs::metadata(tmp.path())?.dev() == fs::metadata(mount.path())?.dev() {
        return Ok(());
    }
    let root = mount.path().join("folder");
    fs::create_dir(&root)?;
    let state = tmp.path().join("state");
    let folder = Registry::connect(&state, &root)?;
    fs::create_dir(root.join("tree"))?;
    fs::write(root.join("tree/item"), "recoverable")?;
    symlink("item", root.join("tree/link"))?;
    let deletion = delete_entry(&state, &folder, Path::new("tree"), "receipt-1")?;
    assert!(deletion.deleted);
    let id = deletion.recovery["entryId"].as_str().unwrap();
    let record = state
        .join("recently-deleted/entries")
        .join(id)
        .join("manifest.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&record)?)?;
    data["complete"] = false.into();
    data["sizeBytes"] = 0.into();
    fs::write(&record, serde_json::to_vec(&data)?)?;
    assert_eq!(list_recently_deleted(&state)?.entries.len(), 1);
    let repaired: serde_json::Value = serde_json::from_slice(&fs::read(&record)?)?;
    assert_eq!(repaired["complete"], true);
    assert!(repaired["sizeBytes"].as_u64().unwrap() >= 11);
    set_recently_deleted_retention(&state, 7)?;
    assert_eq!(list_recently_deleted(&state)?.retention_days, 7);
    assert!(
        purge_expired_recently_deleted(&state, std::time::SystemTime::now())?
            .purged
            .is_empty()
    );
    restore_recently_deleted(&state, id)?;
    assert_eq!(fs::read(root.join("tree/item"))?, b"recoverable");
    assert_eq!(fs::read_link(root.join("tree/link"))?, Path::new("item"));
    assert!(list_recently_deleted(&state)?.entries.is_empty());
    let del = delete_entry(&state, &folder, Path::new("tree"), "receipt-2")?;
    let result = purge_expired_recently_deleted(
        &state,
        std::time::SystemTime::now() + std::time::Duration::from_secs(8 * 86400),
    )?;
    assert_eq!(result.purged, [del.recovery["entryId"].as_str().unwrap()]);
    Ok(())
}

#[test]
fn restore_recreates_missing_ancestors_and_refuses_a_replaced_parent_link() -> io::Result<()> {
    let tmp = tempdir()?;
    let state = tmp.path().join("state");
    let root = tmp.path().join("root");
    let outside = tmp.path().join("outside");
    fs::create_dir_all(root.join("a/b"))?;
    fs::create_dir(&outside)?;
    let folder = Registry::connect(&state, &root)?;
    let path = Path::new("a/b/collection");
    fs::create_dir_all(root.join(path).join(".pi"))?;
    fs::write(root.join(path).join(".pi/file"), b"recovered")?;
    let deleted = delete_entry(&state, &folder, path, "restore-missing-ancestors")?;
    let id = deleted.recovery["entryId"].as_str().unwrap();
    fs::remove_dir(root.join("a/b"))?;
    fs::remove_dir(root.join("a"))?;
    symlink(&outside, root.join("a"))?;
    assert!(restore_recently_deleted(&state, id).is_err());
    assert_eq!(fs::read_dir(&outside)?.count(), 0);
    assert_eq!(list_recently_deleted(&state)?.entries.len(), 1);
    fs::remove_file(root.join("a"))?;
    restore_recently_deleted(&state, id)?;
    assert_eq!(fs::read(root.join(path).join(".pi/file"))?, b"recovered");
    assert!(list_recently_deleted(&state)?.entries.is_empty());
    Ok(())
}

#[test]
fn retention_holds_a_payload_past_the_release_walk_budget() -> io::Result<()> {
    let scratch = tempdir()?;
    let state = scratch.path().join("state");
    let root = scratch.path().join("folder");
    fs::create_dir_all(root.join("collection"))?;
    let folder = Registry::connect(&state, &root)?;
    symlink("absent", root.join("collection/link"))?;
    let row = delete_entry(&state, &folder, Path::new("collection"), "large-tree")?;
    let id = row.recovery["entryId"].as_str().unwrap();
    let entry = state.join("recently-deleted/entries").join(id);
    let payload = entry.join("payload/collection");
    for group in 0..64 {
        let bytes = scratch.path().join(format!("shared-bytes-{group}"));
        fs::write(&bytes, b"x")?;
        for number in group * 1024..((group + 1) * 1024).min(65_534) {
            fs::hard_link(&bytes, payload.join(number.to_string()))?;
        }
    }
    let manifest = entry.join("manifest.json");
    let incomplete = || -> io::Result<()> {
        let mut row: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
        row["complete"] = false.into();
        row["sizeBytes"] = 0.into();
        fs::write(&manifest, serde_json::to_vec(&row)?)
    };
    incomplete()?;
    let exact = list_recently_deleted(&state)?;
    assert!(exact.entries[0]["sizeApproximate"].is_null());
    assert_eq!(exact.entries[0]["sizeBytes"], 65_534 + "absent".len());
    fs::hard_link(
        scratch.path().join("shared-bytes-0"),
        payload.join("additional"),
    )?;
    incomplete()?;
    let approximate = list_recently_deleted(&state)?;
    assert_eq!(approximate.entries[0]["sizeApproximate"], true);
    assert!(approximate.entries[0]["sizeBytes"].as_u64().unwrap() >= 65_535);
    let next_month = std::time::SystemTime::now() + std::time::Duration::from_secs(31 * 86400);
    let report = amplefile_core::purge_expired_recently_deleted(&state, next_month)?;
    assert_eq!(report.held, [id]);
    assert!(report.purged.is_empty());
    assert_eq!(fs::read(payload.join("65533"))?, b"x");
    let listing = list_recently_deleted(&state)?;
    assert_eq!(listing.entries[0]["held"]["reason"], "unreadable");
    let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    record.as_object_mut().unwrap().remove("held");
    fs::write(&manifest, serde_json::to_vec(&record)?)?;
    assert_eq!(
        amplefile_core::delete_recently_deleted(&state, id)
            .unwrap_err()
            .kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(
        list_recently_deleted(&state)?.entries[0]["held"]["reason"],
        "unreadable"
    );
    Ok(())
}

#[test]
fn permanent_deletion_erases_only_the_selected_entry_and_refuses_a_held_record() -> io::Result<()> {
    use amplefile_core::delete_recently_deleted;
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("folder");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    for name in ["alpha", "beta"] {
        fs::create_dir(root.join(name))?;
        fs::write(root.join(name).join("page"), name)?;
        symlink("page", root.join(name).join("link"))?;
        delete_entry(&state, &folder, Path::new(name), "test-delete")?;
    }
    let rows = list_recently_deleted(&state)?.entries;
    let a = rows.iter().find(|e| e["name"] == "alpha").unwrap()["id"]
        .as_str()
        .unwrap();
    let b = rows.iter().find(|e| e["name"] == "beta").unwrap()["id"]
        .as_str()
        .unwrap();
    assert_eq!(delete_recently_deleted(&state, a)?["removed"], true);
    assert_eq!(delete_recently_deleted(&state, a)?["removed"], false);
    assert_eq!(list_recently_deleted(&state)?.entries.len(), 1);
    let manifest = state
        .join("recently-deleted/entries")
        .join(b)
        .join("manifest.json");
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    v["held"] = serde_json::json!({"reason":"unreadable"});
    fs::write(&manifest, serde_json::to_vec(&v)?)?;
    let held = delete_recently_deleted(&state, b).unwrap_err();
    assert_eq!(held.kind(), io::ErrorKind::WouldBlock);
    assert!(
        held.to_string()
            .contains("AmpleFile could not look through everything in this item")
    );
    assert_eq!(
        fs::read(manifest.parent().unwrap().join("payload/beta/page"))?,
        b"beta"
    );
    assert_eq!(
        list_recently_deleted(&state)?.entries[0]["restorable"],
        "blocked"
    );
    Ok(())
}

#[test]
fn generated_title_yields_to_manual_rename_and_cannot_resurrect_deleted_chat() -> io::Result<()> {
    use amplefile_core::{
        ChatMessage, append_automatic_title, append_chat_message_pinned, chat_summary, delete_chat,
        read_chat,
    };
    use serde_json::json;
    let tmp = tempdir()?;
    let state = tmp.path().join("state");
    let root = tmp.path().join("files");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let chat = "chat-metadata";
    let user = ChatMessage::turn("first-user".into(), "user", "Orchid care".into(), 1);
    append_chat_message_pinned(&root, &folder.id, chat, &user)?;
    let title = |source: &str, content: &str| {
        let mut m = ChatMessage::turn(source.to_owned(), "system", content.into(), 2);
        m.kind = Some("conversation_title".into());
        m.details.insert("titleSource".into(), json!(source));
        m
    };
    let attempt = title("attempted", "New Chat");
    let generated = title("generated", "Orchid Care");
    amplefile_core::append_agent_chat_message(&state, chat, &user)?;
    let agent_title = |message: &ChatMessage| {
        amplefile_core::append_automatic_agent_title(&state, chat, &user.id, message)
    };
    assert!(agent_title(&attempt)?);
    assert!(!agent_title(&attempt)?);
    amplefile_core::append_agent_chat_message(&state, chat, &title("manual", "My Notes"))?;
    assert!(!agent_title(&generated)?);
    assert_eq!(
        chat_summary(&state.join("management"), chat)?.title,
        "My Notes"
    );
    amplefile_core::delete_agent_chat(&state, chat, &uuid::Uuid::new_v4().to_string())?;
    assert!(agent_title(&generated).is_err());
    assert!(read_chat(&state.join("management"), chat).is_err());
    assert!(append_automatic_title(
        &root, &folder.id, chat, &user.id, &attempt
    )?);
    assert!(!append_automatic_title(
        &root, &folder.id, chat, &user.id, &attempt
    )?);
    append_chat_message_pinned(&root, &folder.id, chat, &title("manual", "New Chat"))?;
    assert!(!append_automatic_title(
        &root, &folder.id, chat, &user.id, &generated
    )?);
    assert_eq!(chat_summary(&root, chat)?.title, "New Chat");
    let before = read_chat(&root, chat)?;
    let result = delete_chat(&state, &folder, chat, &uuid::Uuid::new_v4().to_string())?;
    let id = result["recentlyDeleted"]["entryId"].as_str().unwrap();
    assert!(read_chat(&root, chat).is_err());
    assert!(append_automatic_title(&root, &folder.id, chat, &user.id, &generated).is_err());
    let listing = list_recently_deleted(&state)?;
    assert_eq!(listing.entries[0]["name"], "New Chat");
    assert_eq!(listing.entries[0]["restorable"], "in-place");
    assert_eq!(
        restore_recently_deleted(&state, id)?.restored["conversationId"],
        chat
    );
    assert_eq!(json!(read_chat(&root, chat)?), json!(before));
    Ok(())
}

#[test]
fn restore_preview_lists_changed_and_added_paths_without_publishing_history() -> io::Result<()> {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("profile");
    let root = temp.path().join("Project");
    fs::create_dir(&root)?;
    let folder = amplefile_core::Registry::connect(&state, &root)?;
    fs::write(root.join("unchanged"), b"same")?;
    fs::write(root.join("rewrite"), b"saved")?;
    let saved = amplefile_core::save_checkpoint(&state, &folder, None)?;
    let id = &saved.checkpoint.checkpoint_id;
    fs::write(root.join("rewrite"), b"later material")?;
    fs::write(root.join("added"), b"new material")?;
    let folder_state = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .unwrap()?
        .path();
    let objects = folder_state.join("history/objects");
    let digest = format!("{:x}", Sha256::digest(b"new material"));
    let new_object = objects.join(&digest[..2]).join(&digest[2..]);
    assert!(!new_object.exists());
    let preview = amplefile_core::preview_checkpoint_restore(&state, &folder, id)?;
    assert_eq!(preview.restore_files, ["rewrite"]);
    assert_eq!(preview.remove_paths, ["added"]);
    assert!(preview.conflicts.is_empty());
    assert_eq!(fs::read(root.join("added"))?, b"new material");
    assert_eq!(fs::read(root.join("rewrite"))?, b"later material");
    assert!(!new_object.exists());
    assert_eq!(amplefile_core::list_checkpoints(&state, &root)?.len(), 1);

    fs::remove_file(root.join("rewrite"))?;
    fs::create_dir(root.join("rewrite"))?;
    let collision = amplefile_core::preview_checkpoint_restore(&state, &folder, id)?;
    assert_eq!(
        collision.conflicts,
        ["Cannot restore file over folder: rewrite"]
    );
    assert!(collision.remove_paths.is_empty());
    assert!(root.join("rewrite").is_dir());
    Ok(())
}
