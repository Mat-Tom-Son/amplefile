use amplefile_core::{EntryKind, Registry, add_files, create_entry, list_checkpoints};
use std::{fs, io, os::unix::fs::symlink, path::Path};
use tempfile::tempdir;

#[test]
fn creates_and_copies_through_one_safe_checkpoint_each() -> io::Result<()> {
    let temp = tempdir()?;
    let root = temp.path().join("folder");
    fs::create_dir(&root)?;
    let state = temp.path().join("state");
    let folder = Registry::connect(&state, &root)?;
    let made = create_entry(&state, &folder, Path::new("here"), EntryKind::Folder)?;
    assert_eq!(made.kind, "folder");
    let made = create_entry(&state, &folder, Path::new("here/note.txt"), EntryKind::File)?;
    assert!(made.created);
    assert_eq!(made.kind, "file");
    fs::write(root.join(&made.path), "existing")?;
    assert!(create_entry(&state, &folder, Path::new("here/note.txt"), EntryKind::File).is_err());
    let external = temp.path().join("incoming");
    fs::create_dir(&external)?;
    let note = external.join("note.txt");
    fs::write(&note, "new")?;
    let dir = external.join("kit");
    fs::create_dir(&dir)?;
    fs::create_dir(dir.join(".amplefile"))?;
    fs::write(dir.join(".amplefile/private"), "metadata")?;
    fs::create_dir(dir.join(".pi"))?;
    fs::write(dir.join(".pi/note"), "local")?;
    fs::write(dir.join("one"), "one")?;
    symlink("one", dir.join("link"))?;
    let result = add_files(
        &state,
        &folder,
        &[note.clone(), note.clone(), dir.clone()],
        Path::new("here"),
    )?;
    assert_eq!(
        result.copied,
        ["here/note copy.txt", "here/note copy 2.txt", "here/kit"]
    );
    assert_eq!(fs::read(root.join("here/note.txt"))?, b"existing");
    assert_eq!(fs::read(&note)?, b"new");
    assert_eq!(fs::read_link(root.join("here/kit/link"))?, Path::new("one"));
    assert!(!root.join("here/kit/.amplefile").exists());
    assert_eq!(fs::read(root.join("here/kit/.pi/note"))?, b"local");
    let checkpoints = list_checkpoints(&state, &root)?;
    assert_eq!(checkpoints.len(), 3);
    assert!(
        checkpoints
            .iter()
            .any(|c| c.reason == "pre_add" && c.checkpoint_id == result.checkpoint_id)
    );
    assert!(fs::read_dir(root.join("here"))?.all(|e| {
        !e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".amplefile-copy-")
    }));
    Ok(())
}

#[test]
fn refuses_crossing_nested_ownership_and_rolls_back_a_batch_with_an_invalid_source()
-> io::Result<()> {
    let temp = tempdir()?;
    let root = temp.path().join("folder");
    let nearest = root.join("nested");
    fs::create_dir_all(&nearest)?;
    let state = temp.path().join("state");
    let parent = Registry::connect(&state, &root)?;
    Registry::connect(&state, &nearest)?;
    let note = temp.path().join("incoming.txt");
    fs::write(&note, "leave alone")?;
    let link = temp.path().join("link");
    symlink(&note, &link)?;
    assert!(add_files(&state, &parent, &[note.clone(), link], Path::new("")).is_err());
    assert!(!root.join("incoming.txt").exists());
    assert!(list_checkpoints(&state, &root)?.is_empty());
    assert!(
        add_files(
            &state,
            &parent,
            std::slice::from_ref(&note),
            Path::new("nested")
        )
        .is_err()
    );
    let error = create_entry(
        &state,
        &parent,
        Path::new("nested/escaped"),
        EntryKind::File,
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(
        error.to_string(),
        "nested/escaped belongs to the nested Connected Folder. Open that Connected Folder to change it."
    );
    for path in [
        "../escaped",
        ".pi/escaped",
        "CON.txt",
        "NUL",
        "unterminated.",
        "bad?name",
    ] {
        assert!(
            create_entry(&state, &parent, Path::new(path), EntryKind::File).is_err(),
            "{path}"
        );
    }
    assert_eq!(fs::read(note)?, b"leave alone");
    Ok(())
}

#[test]
fn checkpoint_failure_rolls_back_published_copies() -> io::Result<()> {
    let temp = tempdir()?;
    let root = temp.path().join("folder");
    fs::create_dir(&root)?;
    let state = temp.path().join("profile");
    let folder = Registry::connect(&state, &root)?;
    create_entry(&state, &folder, Path::new("already"), EntryKind::File)?;
    let key = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .unwrap()?
        .path();
    let check = key.join("history/checkpoints");
    fs::rename(&check, check.with_file_name("saved"))?;
    fs::write(&check, b"unavailable")?;
    let source = temp.path().join("copyme");
    fs::write(&source, "content")?;
    assert!(
        add_files(
            &state,
            &folder,
            std::slice::from_ref(&source),
            Path::new("")
        )
        .is_err()
    );
    assert!(!root.join("copyme").exists());
    assert_eq!(fs::read(source)?, b"content");
    assert_eq!(fs::read_dir(&root)?.count(), 2);
    Ok(())
}

#[test]
fn plain_copy_preserves_links_and_project_settings_and_rename_has_release_undo() -> io::Result<()> {
    use amplefile_core::{copy_to_plain, rename_entry};
    let temp = tempdir()?;
    let src = temp.path().join("source");
    fs::create_dir(&src)?;
    let dest = temp.path().join("destination");
    fs::create_dir(&dest)?;
    for dir in [".amplefile", ".pi", "nested"] {
        fs::create_dir(src.join(dir))?;
        fs::write(src.join(dir).join("file"), "kept")?
    }
    symlink("nested/file", src.join("link"))?;
    let copied = copy_to_plain(&dest, &[src.clone(), src.join("link")])?;
    assert_eq!(copied, vec![dest.join("source"), dest.join("link")]);
    assert_eq!(
        fs::read_link(dest.join("source/link"))?,
        Path::new("nested/file")
    );
    assert_eq!(fs::read_link(dest.join("link"))?, Path::new("nested/file"));
    assert!(!dest.join("source/.amplefile").exists());
    assert_eq!(fs::read(dest.join("source/.pi/file"))?, b"kept");
    assert!(copy_to_plain(&src, std::slice::from_ref(&src)).is_err());
    let scope = temp.path().join("newroot");
    fs::create_dir(&scope)?;
    let state = temp.path().join("state");
    let folder = Registry::connect(&state, &scope)?;
    let added = add_files(
        &state,
        &folder,
        std::slice::from_ref(&src),
        Path::new("new/sub"),
    )?;
    assert_eq!(added.copied, ["new/sub/source"]);
    let renamed = rename_entry(&state, &folder, Path::new("new/sub/source"), "kept")?;
    assert_eq!(renamed.path, "new/sub/kept");
    assert!(scope.join("new/sub/kept/nested/file").is_file());
    assert!(!scope.join("new/sub/source").exists());
    let key = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .unwrap()?
        .path();
    let cp: serde_json::Value = serde_json::from_slice(&fs::read(
        key.join("history/checkpoints")
            .join(format!("{}.json", renamed.safety_checkpoint_id)),
    )?)?;
    assert_eq!(
        cp["movesOnRestore"],
        serde_json::json!([{"fromPath":"new/sub/kept","toPath":"new/sub/source"}])
    );
    Ok(())
}

#[test]
fn plain_fence_covers_ancestors_link_spelling_targets_and_pending_roots() -> io::Result<()> {
    use amplefile_core::assert_plain_path;
    let tmp = tempdir()?;
    let state = tmp.path().join("profile");
    let plain = tmp.path().join("plain");
    fs::create_dir(&plain)?;
    let root = plain.join("child");
    fs::create_dir(&root)?;
    let f = Registry::connect(&state, &root)?;
    assert_plain_path(&state, &plain, false)?;
    assert!(assert_plain_path(&state, &plain, true).is_err());
    let escape = plain.join("out");
    symlink(&root, &escape)?;
    assert!(assert_plain_path(&state, &escape, false).is_err());
    let linked = root.join("link");
    symlink(&plain, &linked)?;
    assert!(assert_plain_path(&state, &linked, false).is_err());
    let missing = plain.join("missing link");
    symlink(root.join("future"), &missing)?;
    assert!(assert_plain_path(&state, &missing, false).is_err());
    assert_plain_path(&state, &plain.join("new"), false)?;
    let mut registry: serde_json::Value =
        serde_json::from_slice(&fs::read(state.join("connected-folder-registry.json"))?)?;
    registry["pendingRemovals"] = serde_json::json!([
        {
            "connectedFolderId": f.id,
            "connectedFolderRoot": root,
            "storage": "linked"
        }
    ]);
    fs::write(
        state.join("connected-folder-registry.json"),
        registry.to_string(),
    )?;
    assert!(assert_plain_path(&state, &root, false).is_err());
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn spelling_only_rename_roundtrips_through_history_without_replacing_a_neighbor() -> io::Result<()>
{
    use amplefile_core::{rename_entry, restore_checkpoint};
    use std::os::unix::fs::MetadataExt;

    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("Workbench");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let initial = Path::new("Draft.txt");
    let renamed = "draft.txt";
    fs::write(root.join(initial), b"saved")?;
    let inode = root.join(initial).metadata()?.ino();
    let check = |expected: &Path| -> io::Result<()> {
        let listing = fs::read_dir(&root)?.collect::<io::Result<Vec<_>>>()?;
        assert!(listing.iter().any(|row| row.path() == root.join(expected)));
        assert_eq!(root.join(expected).metadata()?.ino(), inode);
        assert_eq!(fs::read(root.join(expected))?, b"saved");
        Ok(())
    };
    let changed = rename_entry(&state, &folder, initial, renamed)?;
    check(Path::new(renamed))?;
    let undone = restore_checkpoint(&state, &folder, &changed.safety_checkpoint_id)?;
    check(initial)?;
    restore_checkpoint(&state, &folder, &undone.safety_checkpoint_id)?;
    check(Path::new(renamed))?;
    fs::write(root.join("taken.txt"), b"other")?;
    assert!(rename_entry(&state, &folder, Path::new(renamed), "taken.txt").is_err());
    assert_eq!(fs::read(root.join("taken.txt"))?, b"other");
    check(Path::new(renamed))?;
    fs::hard_link(root.join(renamed), root.join("alias.txt"))?;
    assert!(rename_entry(&state, &folder, Path::new(renamed), "alias.txt").is_err());
    check(Path::new(renamed))
}
