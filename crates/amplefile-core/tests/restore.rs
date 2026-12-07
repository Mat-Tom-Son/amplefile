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
    assert!(restore_checkpoint(&state, &f, &entry.safety_checkpoint_id).is_err());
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
