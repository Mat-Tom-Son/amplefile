use amplefile_core::{
    EntryKind, Registry, add_files, create_entry, rename_entry, restore_checkpoint, save_checkpoint,
};
use std::{fs, io, os::unix::fs::symlink, path::Path};
use tempfile::tempdir;

#[test]
fn whole_folder_restore_and_forward_undo_preserve_exclusions_and_recover_extra_files()
-> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    fs::create_dir_all(root.join("docs"))?;
    let f = Registry::connect(&state, &root)?;
    fs::write(root.join("docs/one"), "v1")?;
    fs::write(root.join("constant"), "same")?;
    fs::create_dir(root.join("node_modules"))?;
    fs::write(root.join("node_modules/cache"), "old")?;
    let initial = save_checkpoint(&state, &f, Some("initial"))?.checkpoint;
    fs::write(root.join("docs/one"), "v2")?;
    fs::write(root.join("extra"), "came later")?;
    fs::write(root.join("node_modules/cache"), "keep newer cache")?;
    let restored = restore_checkpoint(&state, &f, &initial.checkpoint_id)?;
    assert!(restored.restored);
    assert_eq!(restored.restored_files, ["docs/one"]);
    assert_eq!(restored.deleted_files, ["extra"]);
    assert_eq!(restored.unchanged_files, 1);
    assert_eq!(fs::read(root.join("docs/one"))?, b"v1");
    assert!(!root.join("extra").exists());
    assert_eq!(
        fs::read(root.join("node_modules/cache"))?,
        b"keep newer cache"
    );
    restore_checkpoint(&state, &f, &restored.safety_checkpoint_id)?;
    assert_eq!(fs::read(root.join("docs/one"))?, b"v2");
    assert_eq!(fs::read(root.join("extra"))?, b"came later");
    Ok(())
}
#[test]
fn target_create_add_and_rename_each_undo_and_redo_through_history() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    fs::create_dir(&root)?;
    let f = Registry::connect(&state, &root)?;
    let created = create_entry(&state, &f, Path::new("work"), EntryKind::Folder)?;
    fs::write(root.join("work/user-note"), "edited")?;
    let back = restore_checkpoint(&state, &f, &created.safety_checkpoint_id)?;
    assert!(!root.join("work").exists());
    restore_checkpoint(&state, &f, &back.safety_checkpoint_id)?;
    assert_eq!(fs::read(root.join("work/user-note"))?, b"edited");
    let source = temp.path().join("added");
    fs::write(&source, "inserted")?;
    let add = add_files(&state, &f, &[source], Path::new("work"))?;
    let rename = rename_entry(&state, &f, Path::new("work/added"), "after")?;
    let undo = restore_checkpoint(&state, &f, &rename.safety_checkpoint_id)?;
    assert_eq!(fs::read(root.join("work/added"))?, b"inserted");
    restore_checkpoint(&state, &f, &undo.safety_checkpoint_id)?;
    assert!(root.join("work/after").is_file());
    restore_checkpoint(&state, &f, &rename.safety_checkpoint_id)?;
    restore_checkpoint(&state, &f, &add.checkpoint_id)?;
    assert!(!root.join("work/added").exists());
    assert!(root.join("work/user-note").is_file());
    Ok(())
}
#[test]
fn corrupt_blob_busy_destination_and_uncaptured_current_bytes_change_nothing() -> io::Result<()> {
    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    fs::create_dir(&root)?;
    let f = Registry::connect(&state, &root)?;
    let entry = create_entry(&state, &f, Path::new("a"), EntryKind::Folder)?;
    let outside = temp.path().join("outside");
    fs::write(&outside, "mine")?;
    symlink(&outside, root.join("a/link"))?;
    let error = restore_checkpoint(&state, &f, &entry.safety_checkpoint_id).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Restore refused: current content cannot be recovered: a/link (symbolic_link). No files were changed."
    );
    assert_eq!(fs::read_link(root.join("a/link"))?, outside);
    fs::write(root.join("one"), "saved")?;
    let cp = save_checkpoint(&state, &f, None)?.checkpoint;
    fs::write(root.join("one"), "live")?;
    let key = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .unwrap()?
        .path();
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(
        key.join("history/checkpoints")
            .join(format!("{}.json", cp.checkpoint_id)),
    )?)?;
    let hash = manifest["files"][0]["hashSha256"].as_str().unwrap();
    fs::write(
        key.join("history/objects")
            .join(&hash[..2])
            .join(&hash[2..]),
        "torn!",
    )?;
    assert!(restore_checkpoint(&state, &f, &cp.checkpoint_id).is_err());
    assert_eq!(fs::read(root.join("one"))?, b"live");
    let renamed = rename_entry(&state, &f, Path::new("one"), "two")?;
    fs::write(root.join("one"), "occupied")?;
    assert!(restore_checkpoint(&state, &f, &renamed.safety_checkpoint_id).is_err());
    assert_eq!(fs::read(root.join("one"))?, b"occupied");
    assert_eq!(fs::read(root.join("two"))?, b"live");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn full_restore_stages_in_history_when_content_shares_its_mount() -> io::Result<()> {
    use notify::{
        Config, EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::CreateKind,
    };
    use std::sync::mpsc;

    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("root");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(root.join("note"), "before")?;
    let cp = save_checkpoint(&state, &folder, None)?.checkpoint;
    fs::write(root.join("note"), "after")?;
    let history_path = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .expect("Connected Folder state")?
        .path()
        .join("history");
    let (tx, rx) = mpsc::channel();
    let mut watcher = RecommendedWatcher::new(tx, Config::default()).map_err(io::Error::other)?;
    watcher
        .watch(&root, RecursiveMode::NonRecursive)
        .map_err(io::Error::other)?;
    watcher
        .watch(&history_path, RecursiveMode::NonRecursive)
        .map_err(io::Error::other)?;
    restore_checkpoint(&state, &folder, &cp.checkpoint_id)?;
    // An event emitted on the same watcher after the restore fences earlier
    // native events without assuming a particular wake or polling delay.
    let barrier = root.join("restore-done");
    fs::create_dir(&barrier)?;
    let mut saw_history_stage = false;
    loop {
        let event = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
        if let EventKind::Create(CreateKind::Folder) = event.kind {
            for path in event.paths {
                if path == barrier {
                    assert!(saw_history_stage);
                    assert_eq!(fs::read(root.join("note"))?, b"before");
                    assert!(
                        fs::read_dir(history_path.join("restore-staging"))?
                            .next()
                            .is_none()
                    );
                    return Ok(());
                }
                assert!(!path.starts_with(&root), "unexpected staging path {path:?}");
                saw_history_stage |= path == history_path.join("restore-staging");
            }
        }
    }
}

#[test]
fn restore_names_folder_collisions_nested_owners_and_unavailable_versions() -> io::Result<()> {
    let fixture = tempdir()?;
    let state = fixture.path().join("profile");
    let root = fixture.path().join("work");
    fs::create_dir_all(root.join("child"))?;
    let folder = Registry::connect(&state, &root)?;
    fs::write(root.join("note"), b"saved")?;
    fs::write(root.join("child/shared"), b"saved child")?;
    let checkpoint = save_checkpoint(&state, &folder, None)?
        .checkpoint
        .checkpoint_id;
    fs::remove_file(root.join("note"))?;
    fs::create_dir(root.join("note"))?;
    assert_eq!(
        restore_checkpoint(&state, &folder, &checkpoint)
            .unwrap_err()
            .to_string(),
        "Cannot restore file over folder: note"
    );
    let Err(unavailable) =
        amplefile_core::restore_file_version(&state, &folder, Path::new("note"), &"0".repeat(64))
    else {
        panic!("an unavailable version was accepted");
    };
    assert_eq!(
        unavailable.to_string(),
        "This version is unavailable for the selected file. Refresh Version History and choose a listed version."
    );
    Registry::connect(&state, &root.join("child"))?;
    fs::write(root.join("child/shared"), b"later child")?;
    let error = restore_checkpoint(&state, &folder, &checkpoint).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Restore refused: child/shared belongs to or contains another registered Connected Folder. No files were changed."
    );
    assert_eq!(fs::read(root.join("child/shared"))?, b"later child");
    assert!(root.join("note").is_dir());
    Ok(())
}
