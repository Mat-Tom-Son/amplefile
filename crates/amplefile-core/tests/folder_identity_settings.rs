use amplefile_core::{
    Registry, RoleFields, change_role, read_role, set_worker_instructions, worker_instructions,
};
use serde_json::json;
use std::{fs, io, os::unix::fs::symlink};

#[test]
fn portable_role_merges_fields_and_preserves_unreadable_metadata() -> io::Result<()> {
    let t = tempfile::tempdir()?;
    let folder = t.path().join("folder");
    fs::create_dir(&folder)?;
    let f = Registry::connect(&t.path().join("state"), &folder)?;
    let first = change_role(
        &f,
        Some(RoleFields {
            purpose: Some("  Weekly\n summaries".into()),
            ..Default::default()
        }),
    )?;
    assert_eq!(first["role"]["purpose"], "Weekly summaries");
    let patch = RoleFields {
        ask_for: Some(vec!["Drafts".into(), "Drafts ".into()]),
        ..Default::default()
    };
    let second = change_role(&f, Some(patch.clone()))?;
    assert_eq!(second["role"]["purpose"], "Weekly summaries");
    assert_eq!(second["role"]["askFor"], json!(["Drafts"]));
    assert_eq!(change_role(&f, Some(patch))?["changed"], false);
    assert_eq!(change_role(&f, None)?["previousRole"], second["role"]);
    let path = folder.join(".amplefile/role.json");
    fs::write(&path, br#"{"version":2,"purpose":"Future value"}"#)?;
    assert!(read_role(&folder).is_none());
    assert!(change_role(&f, None).is_err());
    assert!(fs::read_to_string(&path)?.contains("Future value"));
    fs::remove_file(&path)?;
    let external = t.path().join("outside");
    fs::write(&external, "untouched")?;
    symlink(&external, &path)?;
    assert!(change_role(&f, None).is_err());
    assert_eq!(fs::read_to_string(external)?, "untouched");
    Ok(())
}
#[test]
fn instructions_follow_identity_and_append_a_line_at_most_once() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    set_worker_instructions(dir.path(), "id", "First\r\nSecond", false)?;
    assert_eq!(
        set_worker_instructions(dir.path(), "id", "Second", true)?["appended"],
        false
    );
    assert_eq!(
        set_worker_instructions(dir.path(), "id", "Third", true)?["instructions"],
        "First\nSecond\nThird"
    );
    assert!(set_worker_instructions(dir.path(), "id", "\u{202e}", false).is_err());
    assert_eq!(worker_instructions(dir.path(), "another")?, "");
    assert_eq!(
        set_worker_instructions(dir.path(), "id", "", false)?["instructions"],
        ""
    );
    Ok(())
}

#[test]
fn managed_removal_and_restore_keep_identity_chat_history_and_new_occupants() -> io::Result<()> {
    use amplefile_core::{
        create_managed_folder, delete_managed_folder, list_checkpoints, list_recently_deleted,
        rename_connected_folder, restore_managed_folder, save_checkpoint, unregister_folder,
    };
    let dir = tempfile::tempdir()?;
    let state = dir.path();
    let original = create_managed_folder(state, "Daily Notes")?;
    assert_eq!(original.root.file_name().unwrap(), "daily-notes");
    let f = rename_connected_folder(state, &original, "Daybook")?;
    assert_eq!(f.root, original.root);
    fs::write(f.root.join("note"), "keep")?;
    let child_path = f.root.join("nested");
    fs::create_dir(&child_path)?;
    let child = Registry::connect(state, &child_path)?;
    assert!(delete_managed_folder(state, &f, "test").is_err());
    unregister_folder(state, &child)?;
    assert!(child_path.is_dir());
    let cp = save_checkpoint(state, &f, Some("Before removal"))?;
    let receipt = delete_managed_folder(state, &f, "test")?;
    let entry = receipt["recentlyDeleted"]["entryId"].as_str().unwrap();
    assert!(!f.root.exists());
    assert!(Registry::load(state)?.select(&f.id).is_err());
    assert_eq!(
        list_recently_deleted(state)?.entries[0]["restorable"],
        "in-place"
    );
    fs::create_dir(&f.root)?;
    fs::write(f.root.join("other"), "new")?;
    let restored = restore_managed_folder(state, entry)?;
    assert_eq!(restored["renamed"], true);
    let reg = Registry::load(state)?;
    let actual = reg.select(&f.id)?;
    assert_eq!(actual.name, "Daybook");
    assert_eq!(fs::read(actual.root.join("note"))?, b"keep");
    assert_eq!(fs::read(f.root.join("other"))?, b"new");
    assert!(
        list_checkpoints(state, &actual.root)?
            .iter()
            .any(|c| c.checkpoint_id == cp.checkpoint.checkpoint_id)
    );
    assert!(list_recently_deleted(state)?.entries.is_empty());
    Ok(())
}
