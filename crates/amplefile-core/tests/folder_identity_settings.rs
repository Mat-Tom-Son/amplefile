use amplefile_core::{
    Registry, RoleFields, change_role, read_role, read_role_checked, set_worker_instructions,
    worker_instructions,
};
use serde_json::json;
use std::path::Path;
use std::{fs, io, os::unix::fs::symlink};

#[test]
fn newly_created_and_connected_folders_fill_the_starting_palette() -> io::Result<()> {
    use amplefile_core::{
        accent, create_managed_folder, folder_accent, read_appearance, update_appearance,
    };
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    fs::create_dir(&state)?;
    let mut colors = std::collections::BTreeSet::new();
    let mut overrides = 0;
    for n in 0..12 {
        let folder = if n % 2 == 0 {
            create_managed_folder(&state, &format!("Managed {n}"))?
        } else {
            let root = scratch.path().join(format!("Linked {n}"));
            fs::create_dir(&root)?;
            Registry::connect(&state, &root)?
        };
        let appearance = read_appearance(&state, &folder.id)?;
        assert!(
            colors.insert(folder_accent(&folder.id, &appearance)),
            "{appearance}"
        );
        if !appearance.is_null() {
            overrides += 1;
            assert_ne!(
                folder_accent(&folder.id, &appearance),
                folder_accent(&folder.id, &serde_json::Value::Null)
            );
        }
        if n == 11 {
            let saved = json!({"schema": 2, "primary": accent("#417ca3")?});
            update_appearance(&state, &folder.id, |_| Ok((saved.clone(), ())))?;
            let moved = scratch.path().join("Moved");
            fs::rename(&folder.root, &moved)?;
            assert_eq!(Registry::connect(&state, &moved)?.id, folder.id);
            assert_eq!(read_appearance(&state, &folder.id)?, saved);
        }
    }
    assert_eq!(colors.len(), 12);
    // A saturated palette still distributes new folders, even when their id pick is used.
    for n in 0..12 {
        let f = create_managed_folder(&state, &format!("More {n}"))?;
        if !read_appearance(&state, &f.id)?.is_null() {
            overrides += 1;
        }
    }
    assert!(overrides > 0);
    fs::write(state.join("appearance.json"), br#"{"version":99}"#)?;
    let created = create_managed_folder(&state, "With a newer appearance store")?;
    assert_eq!(
        Registry::load(&state)?.select(&created.id)?.root,
        created.root
    );
    assert_eq!(
        fs::read(state.join("appearance.json"))?,
        br#"{"version":99}"#
    );
    Ok(())
}

#[test]
fn preview_keeps_new_managed_folders_and_portable_metadata_owner_only() -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("profile");
    fs::create_dir(&state)?;
    let folder = amplefile_core::create_managed_folder(&state, "Private Workshop")?;
    change_role(
        &folder,
        Some(RoleFields {
            purpose: Some("Prepare weekly reports".into()),
            ..Default::default()
        }),
    )?;
    for path in [
        folder.root.clone(),
        folder.root.join(".amplefile"),
        folder.root.join(".amplefile/connected-folder.json"),
        folder.root.join(".amplefile/role.json"),
    ] {
        assert_eq!(fs::symlink_metadata(path)?.permissions().mode() & 0o077, 0);
    }
    Ok(())
}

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
    assert_eq!(
        read_role_checked(&folder)
            .err()
            .expect("a future Role is unreadable")
            .to_string(),
        "This folder's Role was written by a newer version of AmpleFile, so this version will not change it. Update AmpleFile to edit it."
    );
    assert!(change_role(&f, None).is_err());
    assert!(fs::read_to_string(&path)?.contains("Future value"));
    fs::remove_file(&path)?;
    assert!(read_role_checked(&folder)?.is_none());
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
fn released_managed_root_through_symlinked_config_can_be_deleted_and_restored() -> io::Result<()> {
    use amplefile_core::{
        create_managed_folder, delete_managed_folder, list_checkpoints, restore_managed_folder,
        save_checkpoint,
    };
    let scratch = tempfile::tempdir()?;
    let physical = scratch.path().join("physical-config");
    let alias = scratch.path().join(".config");
    let profile = physical.join("AmpleFile");
    fs::create_dir_all(&profile)?;
    symlink(&physical, &alias)?;
    let created = create_managed_folder(&profile, "Project")?;
    let actual = created.root.clone();
    fs::write(actual.join("notes.txt"), "portable content")?;
    let original = alias.join("AmpleFile/spaces/project");
    let registry_file = profile.join("connected-folder-registry.json");
    let mut registry: serde_json::Value = serde_json::from_slice(&fs::read(&registry_file)?)?;
    registry["connectedFolders"][0]["connectedFolderRoot"] = json!(original);
    fs::write(&registry_file, serde_json::to_vec(&registry)?)?;
    let registry = Registry::load(&profile)?;
    let f = registry.select(&created.id)?;
    let checkpoint = save_checkpoint(&profile, f, Some("Keep this History"))?;
    let removal = delete_managed_folder(&profile, f, "remove-released-folder")?;
    let entry = removal["recentlyDeleted"]["entryId"].as_str().unwrap();
    assert!(!actual.exists());
    let restored = restore_managed_folder(&profile, entry)?;
    assert_eq!(restored["renamed"], false);
    let registry = Registry::load(&profile)?;
    let f = registry.select(&created.id)?;
    assert_eq!(f.root, original);
    assert_eq!(fs::read(actual.join("notes.txt"))?, b"portable content");
    assert!(
        list_checkpoints(&profile, &original)?
            .iter()
            .any(|row| { row.checkpoint_id == checkpoint.checkpoint.checkpoint_id })
    );

    let outside = scratch.path().join("outside");
    let outside_base = outside.join("AmpleFile/spaces");
    fs::create_dir_all(&outside_base)?;
    fs::rename(&actual, outside_base.join("project"))?;
    fs::remove_file(&alias)?;
    symlink(&outside, &alias)?;
    assert!(delete_managed_folder(&profile, f, "refuse-escape").is_err());
    assert_eq!(
        fs::read(outside_base.join("project/notes.txt"))?,
        b"portable content"
    );
    Ok(())
}

#[test]
fn a_registration_cannot_delete_a_managed_root_nested_under_the_content_base() -> io::Result<()> {
    use amplefile_core::{create_managed_folder, delete_managed_folder, list_recently_deleted};

    let scratch = tempfile::tempdir()?;
    let parent = create_managed_folder(scratch.path(), "Outer")?;
    let root = parent.root.join("Inner");
    fs::create_dir(&root)?;
    fs::write(parent.root.join("parent.txt"), "outer content")?;
    fs::write(root.join("child.txt"), "inner content")?;
    let child = Registry::connect(scratch.path(), &root)?;
    let manifest = root.join(".amplefile/connected-folder.json");
    let identity = fs::read(&manifest)?;
    let registry = scratch.path().join("connected-folder-registry.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&registry)?)?;
    data["connectedFolders"][1]["location"]["storage"] = json!("managed");
    fs::write(&registry, serde_json::to_vec(&data)?)?;

    let registrations = Registry::load(scratch.path())?;
    let child = registrations.select(&child.id)?;
    let error =
        delete_managed_folder(scratch.path(), child, "refuse-nested-managed-root").unwrap_err();
    assert_eq!(
        error.to_string(),
        "The managed folder is outside its registered content directory."
    );
    assert_eq!(fs::read(parent.root.join("parent.txt"))?, b"outer content");
    assert_eq!(fs::read(root.join("child.txt"))?, b"inner content");
    assert_eq!(fs::read(manifest)?, identity);
    assert!(list_recently_deleted(scratch.path())?.entries.is_empty());
    assert_eq!(
        Registry::load(scratch.path())?.select(&child.id)?.root,
        root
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
    fn apply_appearance(state: &Path, id: &str) -> amplefile_core::CoreResult<()> {
        amplefile_core::update_appearance(state, id, |_| {
            Ok((serde_json::json!({"color":"#5f66e3"}), ()))
        })
    }
    fn assert_appearance_retired(state: &Path, id: &str) -> io::Result<()> {
        for file in ["appearance.json", "appearance.json.bak"] {
            let raw: serde_json::Value = serde_json::from_slice(&fs::read(state.join(file))?)?;
            assert!(raw["customizations"].get(id).is_none());
        }
        Ok(())
    }
    let original = create_managed_folder(state, "Daily Notes")?;
    assert_eq!(original.root.file_name().unwrap(), "daily-notes");
    let f = rename_connected_folder(state, &original, "Daybook")?;
    assert_eq!(f.root, original.root);
    fs::write(f.root.join("note"), "keep")?;
    let child_path = f.root.join("nested");
    fs::create_dir(&child_path)?;
    let child = Registry::connect(state, &child_path)?;
    apply_appearance(state, &f.id)?;
    apply_appearance(state, &child.id)?;
    let refusal = delete_managed_folder(state, &f, "test").unwrap_err();
    assert_eq!(refusal.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(
        refusal.to_string(),
        "Remove the nested Connected Folder registrations before deleting this Connected Folder."
    );
    unregister_folder(state, &child)?;
    assert_appearance_retired(state, &child.id)?;
    assert!(apply_appearance(state, &child.id).is_err());
    assert!(!amplefile_core::read_appearance(state, &f.id)?.is_null());
    assert!(child_path.is_dir());
    let cp = save_checkpoint(state, &f, Some("Before removal"))?;
    let receipt = delete_managed_folder(state, &f, "test")?;
    assert_appearance_retired(state, &f.id)?;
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

#[test]
fn disconnect_retires_only_the_selected_machine_cache() -> io::Result<()> {
    use amplefile_core::{Registry, list_checkpoints, save_checkpoint, unregister_folder};
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let first = scratch.path().join("First");
    let second = scratch.path().join("Second");
    fs::create_dir(&first)?;
    fs::create_dir(&second)?;
    let a = Registry::connect(&state, &first)?;
    let b = Registry::connect(&state, &second)?;
    fs::write(first.join("keep.txt"), "portable")?;
    fs::write(second.join("keep.txt"), "unrelated")?;
    save_checkpoint(&state, &a, Some("old cache"))?;
    let neighbor = save_checkpoint(&state, &b, Some("neighbor"))?;
    assert!(!unregister_folder(&state, &a)?);
    let again = Registry::connect(&state, &first)?;
    assert_eq!(again.id, a.id);
    assert_eq!(fs::read(first.join("keep.txt"))?, b"portable");
    assert!(list_checkpoints(&state, &again.root)?.is_empty());
    assert!(
        list_checkpoints(&state, &b.root)?
            .iter()
            .any(|c| c.checkpoint_id == neighbor.checkpoint.checkpoint_id)
    );
    Ok(())
}

#[test]
fn appearance_reads_release_banner_names_with_case_and_whitespace_normalized() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("Project");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let data = state.join("appearance.json");
    for (name, expected) in [
        (" Aurora ", json!("aurora")),
        ("UNAVAILABLE-BANNER", serde_json::Value::Null),
    ] {
        fs::write(
            &data,
            serde_json::to_vec(&json!({
                "version":2,"revision":1,"customizations":{&folder.id:{"bannerName":name}}
            }))?,
        )?;
        assert_eq!(
            amplefile_core::read_appearance(&state, &folder.id)?["bannerName"],
            expected
        );
    }
    Ok(())
}

#[test]
fn role_refuses_malformed_and_unsafe_files_without_replacing_them() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Workshop");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&temp.path().join("state"), &root)?;
    let path = root.join(".amplefile/role.json");
    for (content, reason) in [
        (b"{".to_vec(), "(.amplefile/role.json) is malformed."),
        (
            br#"{"version":1,"askFor":[null]}"#.to_vec(),
            "(.amplefile/role.json) is malformed.",
        ),
        (
            br#"{"version":0}"#.to_vec(),
            "(.amplefile/role.json) is malformed.",
        ),
        (
            br#"{"version":2}"#.to_vec(),
            "written by a newer version of AmpleFile",
        ),
        (vec![b' '; 32 * 1024 + 1], "cannot be replaced safely"),
    ] {
        fs::write(&path, &content)?;
        assert!(read_role(&root).is_none());
        for edit in [
            None,
            Some(RoleFields {
                purpose: Some("Summarize".into()),
                ..Default::default()
            }),
        ] {
            let error = change_role(&folder, edit).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            assert!(error.to_string().contains(reason), "{error}");
            assert_eq!(fs::read(&path)?, content);
        }
    }
    Ok(())
}

#[test]
fn role_validation_names_each_oversized_field_and_leaves_the_role_untouched() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("Workshop");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&temp.path().join("state"), &root)?;
    let path = root.join(".amplefile/role.json");
    let saved = br#"{"version":1,"purpose":"Summarize"}"#;
    fs::write(&path, saved)?;
    let entries = (0..9).map(|i| format!("entry {i}")).collect::<Vec<_>>();
    for (values, message) in [
        (
            json!({"purpose": "🍎".repeat(141)}),
            "The purpose must be 280 characters or fewer.",
        ),
        (
            json!({"askFor": ["a".repeat(141)]}),
            "Each ask for entry must be 140 characters or fewer.",
        ),
        (
            json!({"produces": entries}),
            "Produces can hold at most 8 entries.",
        ),
        (
            json!({"accepts": ["a".repeat(141)]}),
            "Each accepts entry must be 140 characters or fewer.",
        ),
    ] {
        let fields = serde_json::from_value(values)?;
        let error = change_role(&folder, Some(fields)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), message);
        assert_eq!(fs::read(&path)?, saved);
    }
    Ok(())
}
