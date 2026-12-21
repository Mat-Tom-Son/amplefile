use amplefile_core::{
    Registry, list_checkpoints, list_file_versions, read_file_version, restore_file_version,
    save_checkpoint,
};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::symlink,
    path::Path,
};
use tempfile::tempdir;

#[test]
fn turn_checkpoints_keep_ordinary_versions_when_names_cannot_be_restored() -> io::Result<()> {
    use amplefile_core::{finish_turn_checkpoint, restore_checkpoint, start_turn_checkpoint};
    use std::ffi::OsStr;
    #[cfg(not(target_os = "macos"))]
    use std::os::unix::ffi::OsStrExt;

    let tmp = tempdir()?;
    let root = tmp.path().join("Contents");
    let state = tmp.path().join("state");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let invalid = [
        #[cfg(not(target_os = "macos"))]
        OsStr::from_bytes(b"broken-\xff.txt"),
        OsStr::new("with\\backslash.txt"),
    ];
    for name in invalid {
        fs::write(root.join(name), b"keep these bytes")?;
    }
    fs::write(root.join("notes.txt"), b"before")?;
    let before = start_turn_checkpoint(&state, &folder)?;
    fs::write(root.join("notes.txt"), b"after")?;
    let changes = finish_turn_checkpoint(&state, &folder, &before)?;
    assert_eq!(changes.files.len(), 1);
    assert_eq!(changes.files[0].path, "notes.txt");
    let dir = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .unwrap()?
        .path();
    for (id, reason) in [
        (&before, "pre_turn"),
        (&changes.after_checkpoint_id, "post_turn"),
    ] {
        let manifest: serde_json::Value = serde_json::from_reader(fs::File::open(
            dir.join("history/checkpoints").join(format!("{id}.json")),
        )?)?;
        assert_eq!(manifest["reason"], reason);
        let skipped = manifest["skippedFiles"].as_array().unwrap();
        for name in invalid {
            assert!(
                skipped
                    .iter()
                    .any(|entry| entry["path"] == name.to_string_lossy().as_ref()
                        && entry["reason"] == "unreadable")
            );
        }
    }
    restore_checkpoint(&state, &folder, &before)?;
    assert_eq!(fs::read(root.join("notes.txt"))?, b"before");
    for name in invalid {
        assert_eq!(fs::read(root.join(name))?, b"keep these bytes");
    }
    Ok(())
}

#[test]
fn filtered_handoff_refuses_an_unreadable_subtree_that_might_match() -> io::Result<()> {
    use amplefile_core::{
        checkpoint_handoff, copy_from_connected_folder, finish_turn_checkpoint,
        start_turn_checkpoint,
    };
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let tmp = tempdir()?;
    let state = tmp.path().join("state");
    let root = tmp.path().join("Contents");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let matches = |path: &str| path.ends_with(".txt");
    let before = start_turn_checkpoint(&state, &folder)?;
    // APFS cannot create a non-UTF-8 name. A backslash is also a name
    // History cannot encode as a portable path.
    let invalid_name = |bytes: &'static [u8], mac: &'static str| {
        if cfg!(target_os = "macos") {
            OsStr::new(mac)
        } else {
            OsStr::from_bytes(bytes)
        }
    };
    fs::write(
        root.join(invalid_name(b"file-\xff.md", "file\\name.md")),
        b"not selected",
    )?;
    fs::write(root.join("notes.txt"), b"selected notes")?;
    let first = finish_turn_checkpoint(&state, &folder, &before)?;
    let handoff = checkpoint_handoff(
        &state,
        &folder,
        &before,
        &first.after_checkpoint_id,
        matches,
    )?;
    assert_eq!(
        handoff.files().map(|(path, _)| path).collect::<Vec<_>>(),
        ["notes.txt"]
    );
    drop(handoff);

    let skipped = root.join(invalid_name(b"folder-\xff", "folder\\name"));
    fs::create_dir(&skipped)?;
    fs::write(skipped.join("inside.txt"), b"also matches the handoff")?;
    let after = finish_turn_checkpoint(&state, &folder, &before)?;
    let error = checkpoint_handoff(
        &state,
        &folder,
        &before,
        &after.after_checkpoint_id,
        matches,
    )
    .err()
    .expect("the handoff must refuse an incomplete capture");
    assert!(
        error
            .to_string()
            .contains("post-turn checkpoint skipped 1 file(s) matching this handoff")
    );
    assert!(
        error
            .to_string()
            .contains(&skipped.file_name().unwrap().to_string_lossy().into_owned())
    );
    assert_eq!(
        fs::read(skipped.join("inside.txt"))?,
        b"also matches the handoff"
    );

    // A path selector outside the omitted subtree does not need History's
    // folder-wide diff to prove that its own source is complete.
    let dest = tmp.path().join("Destination");
    fs::create_dir(&dest)?;
    let destination = Registry::connect(&state, &dest)?;
    copy_from_connected_folder(
        &state,
        &folder,
        &[Path::new("notes.txt").to_owned()],
        &destination,
        Path::new(""),
    )?;
    assert_eq!(fs::read(dest.join("notes.txt"))?, b"selected notes");
    Ok(())
}

#[test]
fn history_retention_loses_only_unreferenced_objects() -> io::Result<()> {
    if let Ok(bound) = std::env::var("AMPLEFILE_RETENTION_TEST_EXPECTED") {
        let bound: usize = bound.parse().unwrap();
        let tmp = tempdir()?;
        let root = tmp.path().join("Contents");
        let state = tmp.path().join("state");
        fs::create_dir(&root)?;
        let folder = Registry::connect(&state, &root)?;
        fs::write(root.join("shared.txt"), b"shared by every checkpoint")?;
        fs::write(root.join("notes.txt"), b"first version")?;
        let first = save_checkpoint(&state, &folder, None)?
            .checkpoint
            .checkpoint_id;
        let first_hash = list_file_versions(&state, &folder, Path::new("notes.txt"))?
            .remove(0)
            .hash_sha256;
        let shared_hash = list_file_versions(&state, &folder, Path::new("shared.txt"))?
            .remove(0)
            .hash_sha256;
        let dir = fs::read_dir(state.join("state/connected-folders"))?
            .next()
            .unwrap()?
            .path();
        let history = dir.join("history");
        let object = |hash: &str| history.join("objects").join(&hash[..2]).join(&hash[2..]);
        assert!(object(&first_hash).is_file());
        std::thread::sleep(std::time::Duration::from_millis(2));
        for n in 1..=bound {
            fs::write(root.join("notes.txt"), format!("notes {n}"))?;
            assert!(save_checkpoint(&state, &folder, None)?.created);
        }
        assert_eq!(fs::read_dir(history.join("checkpoints"))?.count(), bound);
        assert!(
            !history
                .join("checkpoints")
                .join(format!("{first}.json"))
                .exists()
        );
        assert!(!object(&first_hash).exists());
        assert_eq!(
            fs::read(object(&shared_hash))?,
            b"shared by every checkpoint"
        );

        // The readable damaged record sits within the retained window even
        // after the last ordinary checkpoint referencing this object expires.
        let checkpoints = history.join("checkpoints");
        fs::write(root.join("notes.txt"), b"referenced by a damaged manifest")?;
        let old = save_checkpoint(&state, &folder, None)?
            .checkpoint
            .checkpoint_id;
        let protected = list_file_versions(&state, &folder, Path::new("notes.txt"))?
            .remove(0)
            .hash_sha256;
        let damaged = checkpoints.join("cp-20990101000000-bad00001.json");
        fs::write(
            &damaged,
            format!(r#"{{"files":[{{"hashSha256":"{protected}""#),
        )?;
        std::thread::sleep(std::time::Duration::from_millis(2));
        for n in 0..bound {
            fs::write(root.join("notes.txt"), format!("later {n}"))?;
            assert!(save_checkpoint(&state, &folder, None)?.created);
        }
        assert!(!checkpoints.join(format!("{old}.json")).exists());
        assert_eq!(
            fs::read(object(&protected))?,
            b"referenced by a damaged manifest"
        );
        fs::remove_file(&damaged)?;

        // An unreadable record within the window suspends the object sweep,
        // while History still retires old manifests, including unreadable ones.
        use std::os::unix::fs::PermissionsExt;
        let unreadable = checkpoints.join("cp-20990101000000-bad00002.json");
        let expired_unreadable = checkpoints.join("cp-20000101000000-bad00003.json");
        let published = list_checkpoints(&state, &root)?.remove(0).checkpoint_id;
        let template = checkpoints.join(format!("{published}.json"));
        for manifest in [&unreadable, &expired_unreadable] {
            fs::copy(&template, manifest)?;
            fs::set_permissions(manifest, fs::Permissions::from_mode(0o000))?;
            if fs::File::open(manifest).is_ok() {
                fs::remove_file(manifest)?;
                symlink(&template, manifest)?;
            }
        }
        let objects_before: Vec<_> = fs::read_dir(history.join("objects"))?
            .map(|prefix| fs::read_dir(prefix?.path()))
            .collect::<io::Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .map(|file| file.map(|entry| entry.path()))
            .collect::<io::Result<_>>()?;
        for content in [
            b"after an unreadable manifest".as_slice(),
            b"one more sweep",
        ] {
            fs::write(root.join("notes.txt"), content)?;
            assert!(save_checkpoint(&state, &folder, None)?.created);
            assert_eq!(fs::read_dir(&checkpoints)?.count(), bound);
            assert!(unreadable.symlink_metadata().is_ok());
            assert!(expired_unreadable.symlink_metadata().is_err());
            assert!(objects_before.iter().all(|file| file.is_file()));
        }
        assert_eq!(
            fs::read(object(&protected))?,
            b"referenced by a damaged manifest"
        );
        fs::rename(&unreadable, &expired_unreadable)?;
        fs::write(
            root.join("notes.txt"),
            b"after the unreadable manifest aged out",
        )?;
        assert!(save_checkpoint(&state, &folder, None)?.created);
        assert_eq!(fs::read_dir(&checkpoints)?.count(), bound);
        assert!(expired_unreadable.symlink_metadata().is_err());
        assert!(!object(&protected).exists());
        assert_eq!(
            fs::read(object(&shared_hash))?,
            b"shared by every checkpoint"
        );
    } else {
        for (bound, value) in [(100, None), (2, Some("2.9"))] {
            let mut cmd = std::process::Command::new(std::env::current_exe()?);
            cmd.args([
                "--exact",
                "history_retention_loses_only_unreferenced_objects",
                "--nocapture",
            ])
            .env("AMPLEFILE_RETENTION_TEST_EXPECTED", bound.to_string())
            .env_remove("AMPLEFILE_HISTORY_MAX_CHECKPOINTS");
            if let Some(value) = value {
                cmd.env("AMPLEFILE_HISTORY_MAX_CHECKPOINTS", value);
            }
            let result = cmd.output()?;
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }
    Ok(())
}

#[test]
fn save_and_restore_writes_release_objects_and_keeps_the_displaced_version() -> io::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("Contents");
    fs::create_dir(&root)?;
    let state = tmp.path().join("state");
    let folder = Registry::connect(&state, &root)?;
    let path = Path::new("notes.md");
    fs::write(root.join(path), "first")?;
    let first = save_checkpoint(&state, &folder, Some("Before notes"))?;
    assert!(first.created);
    assert_eq!(first.checkpoint.file_count, 1);
    assert!(!save_checkpoint(&state, &folder, Some("duplicate"))?.created);
    let existing = list_file_versions(&state, &folder, path)?;
    let first = &existing[0];
    assert_eq!(first.checkpoint_label.as_deref(), Some("Before notes"));
    let mut bytes = vec![];
    read_file_version(&state, &folder, path, &first.hash_sha256)?.read_to_end(&mut bytes)?;
    assert_eq!(bytes, b"first");
    fs::write(root.join(path), "second")?;
    let restored = restore_file_version(&state, &folder, path, &first.hash_sha256)?;
    assert_eq!(fs::read(root.join(path))?, b"first");
    let previous = restored.previous_hash_sha256.unwrap();
    let versions = list_file_versions(&state, &folder, path)?;
    assert!(
        versions
            .iter()
            .any(|v| v.hash_sha256 == previous && v.checkpoint_id == restored.safety_checkpoint_id)
    );
    restore_file_version(&state, &folder, path, &previous)?;
    assert_eq!(fs::read(root.join(path))?, b"second");
    fs::remove_file(root.join(path))?;
    let restored = restore_file_version(&state, &folder, path, &first.hash_sha256)?;
    assert!(restored.previous_hash_sha256.is_none());
    assert_eq!(fs::read(root.join(path))?, b"first");
    assert!(
        list_checkpoints(&state, &root)?
            .iter()
            .any(|c| c.checkpoint_id == restored.safety_checkpoint_id)
    );
    Ok(())
}

#[test]
fn full_capture_respects_nested_generated_and_directory_ignore_but_keeps_ignored_files()
-> io::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("root");
    fs::create_dir(&root)?;
    let state = tmp.path().join("state");
    let folder = Registry::connect(&state, &root)?;
    for dir in ["child", "build", "node_modules", "myenv", ".pi", "visible"] {
        fs::create_dir(root.join(dir))?;
        fs::write(root.join(dir).join("notes"), "x")?;
    }
    fs::write(root.join("myenv/pyvenv.cfg"), "x")?;
    fs::write(root.join(".gitignore"), "build/\n.env\n")?;
    fs::write(root.join(".env"), "sample")?;
    Registry::connect(&state, &root.join("child"))?;
    let result = save_checkpoint(&state, &folder, None)?;
    assert_eq!(result.checkpoint.file_count, 3);
    for relative in [".gitignore", ".env", "visible/notes"] {
        assert_eq!(
            list_file_versions(&state, &folder, Path::new(relative))?.len(),
            1
        );
    }
    assert!(list_file_versions(&state, &folder, Path::new("build/notes"))?.is_empty());
    assert!(list_file_versions(&state, &folder, Path::new("child/notes")).is_err());
    Ok(())
}

#[test]
fn full_history_keeps_capturing_beside_an_oversized_gitignore() -> io::Result<()> {
    let scratch = tempdir()?;
    let root = scratch.path().join("root");
    let state = scratch.path().join("state");
    fs::create_dir_all(root.join("reports"))?;
    fs::write(root.join("reports/notes.txt"), "Current work")?;
    fs::write(
        root.join(".gitignore"),
        "# Reports are important.\n".repeat(90_000),
    )?;
    let folder = Registry::connect(&state, &root)?;
    let saved = save_checkpoint(&state, &folder, None)?;
    assert_eq!(saved.checkpoint.file_count, 2);
    assert_eq!(
        list_file_versions(&state, &folder, Path::new("reports/notes.txt"))?.len(),
        1
    );
    Ok(())
}

#[test]
fn corruption_unrecorded_versions_and_new_path_owners_prevent_restore() -> io::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("root");
    let state = tmp.path().join("state");
    let child = root.join("child");
    fs::create_dir_all(&child)?;
    let folder = Registry::connect(&state, &root)?;
    let path = Path::new("child/notes");
    fs::write(root.join(path), "kept")?;
    save_checkpoint(&state, &folder, None)?;
    let first = list_file_versions(&state, &folder, path)?.remove(0);
    let outside = tmp.path().join("mine");
    fs::write(&outside, "untouched")?;
    fs::rename(&child, root.join("old-child"))?;
    symlink(tmp.path(), &child)?;
    assert!(restore_file_version(&state, &folder, path, &first.hash_sha256).is_err());
    assert!(!tmp.path().join("notes").exists());
    fs::remove_file(&child)?;
    fs::rename(root.join("old-child"), &child)?;
    assert!(restore_file_version(&state, &folder, Path::new("other"), &first.hash_sha256).is_err());
    let dir = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .unwrap()?
        .path();
    let object = dir
        .join("history/objects")
        .join(&first.hash_sha256[..2])
        .join(&first.hash_sha256[2..]);
    fs::write(&object, "bad!")?;
    fs::write(root.join(path), "new")?;
    assert!(restore_file_version(&state, &folder, path, &first.hash_sha256).is_err());
    assert_eq!(fs::read(root.join(path))?, b"new");
    fs::write(&object, "kept")?;
    Registry::connect(&state, &child)?;
    assert!(restore_file_version(&state, &folder, path, &first.hash_sha256).is_err());
    assert_eq!(fs::read(root.join(path))?, b"new");
    assert_eq!(fs::read(outside)?, b"untouched");
    Ok(())
}

/// Optional differential test against an independently built, released app.
/// Set AMPLEFILE_RELEASE_LOCAL_JS to its dist/desktop/src/local directory.
#[test]
#[ignore = "requires the compiled release oracle"]
fn released_app_reads_native_records_and_restores_a_native_snapshot() -> io::Result<()> {
    use amplefile_core::{ChatMessage, append_chat_message_pinned};
    let modules = std::env::var_os("AMPLEFILE_RELEASE_LOCAL_JS")
        .expect("provide the release's dist/desktop/src/local");
    let temp = tempdir()?;
    let root = temp.path().join("From Rust");
    fs::create_dir(&root)?;
    let state = temp.path().join("state");
    let folder = Registry::connect(&state, &root)?;
    let path = Path::new("notes.txt");
    fs::write(root.join(path), "Saved from Rust")?;
    let checkpoint = save_checkpoint(&state, &folder, None)?;
    append_chat_message_pinned(
        &root,
        &folder.id,
        "chat-rust",
        &ChatMessage::turn("user-1".into(), "user", "Hello".into(), 10),
    )?;
    append_chat_message_pinned(
        &root,
        &folder.id,
        "chat-rust",
        &ChatMessage::turn(
            "assistant-1".into(),
            "assistant",
            "Portable answer".into(),
            20,
        ),
    )?;
    fs::write(root.join(path), "Edited after Rust capture")?;
    let output=std::process::Command::new("node").arg("--input-type=module").arg("-e").arg(r#"
        import assert from 'node:assert/strict';
        import { pathToFileURL } from 'node:url';
        const [modules,root,id,checkpoint] = process.argv.slice(1);
        const load = file => import(pathToFileURL(modules+'/'+file));
        const {listConnectedFolders} = await load('connected-folder.js');
        const {readConversation} = await load('agent/chat-store.js');
        const {listFileVersions,restoreFileVersion,createConnectedFolderCheckpoint} = await load('history.js');
        assert.equal((await listConnectedFolders()).find(f => f.id===id)?.connectedFolderRoot,root);
        assert.deepEqual((await readConversation(root,'chat-rust')).map(m=>m.content),['Hello','Portable answer']);
        const [version]=await listFileVersions(root,'notes.txt');
        assert.equal(version.checkpointId,checkpoint);
        await restoreFileVersion(root,'notes.txt',version.hashSha256);
        await createConnectedFolderCheckpoint(root,{label:'Round trip'});
    "#).arg(modules).arg(&root).arg(&folder.id).arg(checkpoint.checkpoint.checkpoint_id).env("AMPLEFILE_STATE_DIR",&state).env("HOME",temp.path()).output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(root.join(path))?, b"Saved from Rust");
    let versions = list_file_versions(&state, &folder, path)?;
    assert_eq!(versions.len(), 2);
    assert!(
        list_checkpoints(&state, &root)?
            .iter()
            .any(|cp| cp.label.as_deref() == Some("Round trip"))
    );
    Ok(())
}

#[test]
fn review_is_bound_to_the_checkpoint_path_and_produces_paginated_utf8_and_a_bounded_diff()
-> io::Result<()> {
    use amplefile_core::{
        HistoryRange, compare_history_file, move_entry, read_history_file, restore_checkpoint,
    };
    let temp = tempdir()?;
    let root = temp.path().join("folder");
    fs::create_dir(&root)?;
    let state = temp.path().join("state");
    let f = Registry::connect(&state, &root)?;
    let p = Path::new("plans.txt");
    fs::write(root.join(p), "A💾 changes\nline two\n")?;
    let first = save_checkpoint(&state, &f, None)?.checkpoint.checkpoint_id;
    let result = read_history_file(
        &state,
        &f,
        p,
        &first,
        HistoryRange {
            offset: Some(0),
            length: Some(4),
            expected_sha256: None,
        },
    )?;
    assert_eq!(result["range"]["text"], "A");
    assert_eq!(result["range"]["nextOffsetBytes"], 1);
    assert!(
        read_history_file(
            &state,
            &f,
            p,
            &first,
            HistoryRange {
                offset: Some(2),
                length: None,
                expected_sha256: None
            }
        )
        .is_err()
    );
    fs::write(root.join(p), "A💾 changes\nline three\n")?;
    let diff = compare_history_file(&state, &f, p, &first, None)?;
    assert_eq!(diff["change"], "modified");
    assert!(
        diff["diff"]["text"]
            .as_str()
            .unwrap()
            .contains("@@ -1,2 +1,2 @@\n A💾 changes\n-line two\n+line three\n")
    );
    fs::create_dir(root.join("dest"))?;
    let m = move_entry(&state, &f, p, Path::new("dest"))?;
    assert!(root.join("dest/plans.txt").is_file());
    restore_checkpoint(&state, &f, &m.safety_checkpoint_id)?;
    assert_eq!(
        fs::read_to_string(root.join(p))?,
        "A💾 changes\nline three\n"
    );
    Ok(())
}

#[test]
fn worker_undo_pins_both_ends_of_moves_and_keeps_later_edits() -> io::Result<()> {
    use amplefile_core::{
        finish_turn_checkpoint, restore_checkpoint, start_turn_checkpoint, undo_worker_changes,
        worker_changes,
    };
    let tmp = tempdir()?;
    let root = tmp.path().join("Contents");
    let state = tmp.path().join("state");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    for name in ["move", "edit", "another", "remove"] {
        fs::write(root.join(name), name)?;
    }
    let before = start_turn_checkpoint(&state, &folder)?;
    fs::rename(root.join("move"), root.join("moved"))?;
    fs::write(root.join("edit"), "edited")?;
    fs::write(root.join("another"), "new")?;
    fs::remove_file(root.join("remove"))?;
    fs::create_dir(root.join("generated"))?;
    fs::write(root.join("generated/artifact"), "output")?;
    let after = finish_turn_checkpoint(&state, &folder, &before)?.after_checkpoint_id;
    let changes = worker_changes(&state, &folder, &before, &after)?;
    assert_eq!(changes["moved"][0]["toPath"], "moved");
    fs::write(root.join("edit"), "keep me")?;
    fs::write(root.join("move"), "a later occupant")?;
    let undo = undo_worker_changes(&state, &folder, &before, &after)?;
    let undo_id = undo["safetyCheckpointId"]
        .as_str()
        .expect("undo safety checkpoint");
    let checkpoints = list_checkpoints(&state, &root)?;
    let safety = checkpoints
        .iter()
        .find(|cp| cp.checkpoint_id == undo_id)
        .expect("safety History row");
    assert_eq!(
        safety.label.as_deref(),
        Some("Before undoing the Worker’s changes")
    );
    assert_eq!(undo["kept"], serde_json::json!(["edit", "move", "moved"]));
    assert_eq!(fs::read(root.join("another"))?, b"another");
    assert_eq!(fs::read(root.join("remove"))?, b"remove");
    assert_eq!(fs::read(root.join("move"))?, b"a later occupant");
    assert_eq!(fs::read(root.join("edit"))?, b"keep me");
    assert!(!root.join("generated").exists());
    restore_checkpoint(
        &state,
        &folder,
        undo["safetyCheckpointId"].as_str().unwrap(),
    )?;
    assert_eq!(fs::read(root.join("generated/artifact"))?, b"output");
    assert_eq!(fs::read(root.join("another"))?, b"new");
    assert!(!root.join("remove").exists());
    Ok(())
}

#[test]
fn failed_delete_does_not_displace_an_older_checkpoint() -> io::Result<()> {
    use amplefile_core::delete_entry;
    use std::os::unix::fs::PermissionsExt;

    if std::env::var_os("AMPLEFILE_TEST_DELETE_RETENTION").is_none() {
        let result = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "failed_delete_does_not_displace_an_older_checkpoint",
                "--nocapture",
            ])
            .env("AMPLEFILE_HISTORY_MAX_CHECKPOINTS", "2")
            .env("AMPLEFILE_TEST_DELETE_RETENTION", "1")
            .output()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return Ok(());
    }

    let tmp = tempdir()?;
    let state = tmp.path().join("state");
    let root = tmp.path().join("Contents");
    let parent = root.join("Protected");
    fs::create_dir_all(&parent)?;
    let folder = Registry::connect(&state, &root)?;
    let file = parent.join("notes.txt");
    fs::write(&file, b"first version")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
    let first = save_checkpoint(&state, &folder, None)?
        .checkpoint
        .checkpoint_id;
    std::thread::sleep(std::time::Duration::from_millis(2));
    fs::write(&file, b"second version")?;
    let second = save_checkpoint(&state, &folder, None)?
        .checkpoint
        .checkpoint_id;
    let relative = Path::new("Protected/notes.txt");
    let set_mode = |mode| fs::set_permissions(&parent, fs::Permissions::from_mode(mode));
    set_mode(0o500)?;
    let probe = parent.join("write-probe");
    if fs::write(&probe, []).is_ok() {
        // A privileged user can write to this directory despite the mode.
        set_mode(0o700)?;
        fs::remove_file(&probe)?;
        return Ok(());
    }
    let result = delete_entry(&state, &folder, relative, "blocked");
    set_mode(0o700)?;
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(fs::read(&file)?, b"second version");
    let versions: Vec<_> = list_checkpoints(&state, &root)?
        .into_iter()
        .map(|entry| entry.checkpoint_id)
        .collect();
    assert_eq!(versions, [second, first.clone()]);
    assert!(delete_entry(&state, &folder, relative, "successful")?.deleted);
    assert!(!file.exists());
    assert!(
        list_checkpoints(&state, &root)?
            .iter()
            .all(|entry| entry.checkpoint_id != first)
    );
    Ok(())
}

#[test]
fn worker_undo_distinguishes_no_change_later_edits_and_online_only_originals() -> io::Result<()> {
    use amplefile_core::{finish_turn_checkpoint, start_turn_checkpoint, undo_worker_changes};

    let temp = tempdir()?;
    let state = temp.path().join("state");
    let root = temp.path().join("Workshop");
    fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    let before = start_turn_checkpoint(&state, &folder)?;
    let refusal = |after: &str| {
        undo_worker_changes(&state, &folder, &before, after)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        refusal(&before),
        "The Worker's turn changed nothing to undo."
    );
    let note = root.join("note.txt");
    fs::write(&note, b"Worker output")?;
    let after = finish_turn_checkpoint(&state, &folder, &before)?.after_checkpoint_id;
    fs::write(&note, b"Later edit")?;
    assert_eq!(
        refusal(&after),
        "Everything the Worker changed has changed again since, so nothing was undone: note.txt."
    );
    assert_eq!(fs::read(&note)?, b"Later edit");

    // Simulate a portable 0.4.1 checkpoint from a volume reporting offline files.
    let profile = fs::read_dir(state.join("state/connected-folders"))?
        .next()
        .expect("Connected Folder state")?
        .path();
    let manifest = profile
        .join("history/checkpoints")
        .join(format!("{before}.json"));
    let mut checkpoint: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    checkpoint["skippedFiles"] = serde_json::json!([
        {"path": "note.txt", "sizeBytes": 4000, "reason": "not_downloaded"},
    ]);
    fs::write(manifest, serde_json::to_vec(&checkpoint)?)?;
    assert_eq!(
        refusal(&after),
        "History holds no earlier version of what the Worker changed, because it was online-only when the turn began, so nothing was undone: note.txt."
    );
    assert_eq!(fs::read(note)?, b"Later edit");
    Ok(())
}
