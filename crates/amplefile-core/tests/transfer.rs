use amplefile_core::{Registry, move_path};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::Path,
};

#[cfg(target_os = "linux")]
#[path = "support/noreplace_mount.rs"]
mod noreplace_mount;
#[path = "support/recovery_metadata.rs"]
mod recovery_metadata;
#[path = "support/volumes.rs"]
mod volumes;
use volumes::directory as transfer_directory;

#[test]
fn window_transfer_reports_the_staged_bytes_and_can_stop_before_publication() -> io::Result<()> {
    use amplefile_core::{FileOperation, execute_transfer_with_progress, review_transfer};

    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let work = fixture.path().join("Work");
    let dest = fixture.path().join("Destination");
    fs::create_dir_all(&state)?;
    fs::create_dir(&dest)?;
    fs::create_dir(&work)?;
    let connected = Registry::connect(&state, &work)?;
    let source = connected.root.join("Large File.bin");
    let bytes = 9 * 1024 * 1024 + 17;
    fs::File::create(&source)?.set_len(bytes)?;
    let reviewed = review_transfer(&state, std::slice::from_ref(&source), &dest, false)?;
    let stopped = FileOperation::default();
    assert!(stopped.stop());
    let result = execute_transfer_with_progress(
        &state,
        &reviewed,
        &Default::default(),
        "stopped",
        &stopped,
        |_, _, _| unreachable!("no replacement"),
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(fs::read_dir(&dest)?.count(), 0);
    assert_eq!(fs::metadata(&source)?.len(), bytes);

    let progress = FileOperation::default();
    let result = execute_transfer_with_progress(
        &state,
        &reviewed,
        &Default::default(),
        "copied",
        &progress,
        |_, _, _| unreachable!("no replacement"),
    )?;
    let copy = dest.join("Large File.bin");
    assert_eq!(result.written, std::slice::from_ref(&copy));
    assert_eq!(fs::metadata(&copy)?.len(), bytes);
    let status = progress.status();
    assert_eq!(status.current.as_deref(), Some("Large File.bin"));
    assert_eq!((status.items_done, status.total_items), (1, Some(1)));
    assert_eq!(
        (status.bytes_done, status.total_bytes),
        (bytes, Some(bytes))
    );
    assert!(!progress.stop());
    Ok(())
}

#[test]
fn moves_are_pinned_to_ownership_and_original_inode() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let work = temp.path().join("root");
    fs::create_dir(&work)?;
    Registry::connect(&state, &work)?;
    let p = work.join("note");
    fs::write(&p, b"text")?;
    let to = temp.path().join("external");
    let meta = fs::symlink_metadata(&p)?;
    assert!(move_path(&state, &p, &to, meta.dev(), meta.ino() + 1).is_err());
    let moved = move_path(&state, &p, &to, meta.dev(), meta.ino())?;
    assert!(moved.original_removed);
    assert_eq!(fs::metadata(&to)?.ino(), meta.ino());
    assert!(!p.exists());
    let protected = fs::metadata(&work)?;
    assert!(
        move_path(
            &state,
            &work,
            &temp.path().join("other"),
            protected.dev(),
            protected.ino()
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn window_copy_keeps_bytes_mode_and_mtime_without_copying_extended_attributes() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("profile");
    fs::create_dir(&state)?;
    let from = temp.path().join("source");
    let to = temp.path().join("target");
    fs::create_dir(&from)?;
    fs::create_dir(&to)?;
    let source = from.join("notes");
    fs::write(&source, b"notes")?;
    fs::set_permissions(&source, fs::Permissions::from_mode(0o640))?;
    xattr::set(&source, "user.amplefile-test", b"attribute")?;
    let review =
        amplefile_core::review_transfer(&state, std::slice::from_ref(&source), &to, false)?;
    let answer = amplefile_core::execute_transfer(
        &state,
        &review,
        &Default::default(),
        "copy",
        |_, _, _| unreachable!(),
    )?;
    assert!(!answer.partial);
    let copy = to.join("notes");
    assert_eq!(fs::read(&copy)?, b"notes");
    assert_eq!(fs::metadata(&copy)?.mode() & 0o777, 0o640);
    assert_eq!(
        fs::metadata(&copy)?.modified()?,
        fs::metadata(&source)?.modified()?
    );
    assert_eq!(xattr::get(copy, "user.amplefile-test")?, None);
    assert!(xattr::get(source, "user.amplefile-test")?.is_some());
    Ok(())
}

fn second_volume() -> io::Result<Option<tempfile::TempDir>> {
    let root = std::env::var_os("AMPLEFILE_TEST_SECOND_VOLUME");
    #[cfg(target_os = "linux")]
    let root = root.or_else(|| Some("/dev/shm".into()));
    root.map(transfer_directory).transpose()
}

#[cfg(target_os = "macos")]
#[test]
fn a_different_inherited_group_prevents_removing_the_source() -> io::Result<()> {
    let Some(other) = second_volume()? else {
        return Ok(());
    };
    // A normal Mac scratch directory inherits wheel from /private/tmp.
    // Preserve that difference here to exercise the actual move refusal.
    let home = tempfile::tempdir()?;
    let state = home.path().join("state");
    fs::create_dir(&state)?;
    let file = home.path().join("Owned");
    fs::write(&file, b"original")?;
    let original = fs::metadata(&file)?;
    if original.gid() == fs::metadata(other.path())?.gid() {
        return Ok(());
    }
    let dest = other.path().join("Owned");
    let error = move_path(&state, &file, &dest, original.dev(), original.ino()).unwrap_err();
    assert!(error.to_string().contains("ownership"), "{error}");
    assert!(!dest.exists());
    assert_eq!(fs::metadata(&file)?.ino(), original.ino());
    assert_eq!(fs::metadata(&file)?.gid(), original.gid());
    assert_eq!(fs::read(&file)?, b"original");
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn cross_volume_move_preserves_a_mac_access_control_list() -> io::Result<()> {
    let Some(other) = second_volume()? else {
        return Ok(());
    };
    let home = transfer_directory(std::env::temp_dir())?;
    let state = home.path().join("state");
    fs::create_dir(&state)?;
    let file = home.path().join("Policy");
    fs::write(&file, b"private")?;
    let permissions = std::process::Command::new("/bin/chmod")
        .args(["+a", "everyone allow read"])
        .arg(&file)
        .status()?;
    assert!(permissions.success());
    let metadata = fs::metadata(&file)?;
    assert_ne!(metadata.dev(), fs::metadata(other.path())?.dev());
    let dest = other.path().join("Policy");
    let result = move_path(&state, &file, &dest, metadata.dev(), metadata.ino())?;
    assert!(!result.original_removed, "{result:?}");
    assert!(
        result
            .note
            .as_deref()
            .is_some_and(|n| n.contains("access control list")),
        "{result:?}"
    );
    assert_eq!(fs::metadata(&file)?.ino(), metadata.ino());
    assert_eq!(fs::read(&file)?, b"private");
    assert_eq!(fs::read(&dest)?, b"private");
    Ok(())
}

#[test]
fn cross_device_move_keeps_the_original_when_its_copy_lacks_an_attribute() -> io::Result<()> {
    let temp = transfer_directory(std::env::temp_dir())?;
    let Some(other) = second_volume()? else {
        return Ok(());
    };
    if fs::metadata(temp.path())?.dev() == fs::metadata(other.path())?.dev() {
        return Ok(());
    }
    let state = temp.path().join("state");
    let root = temp.path().join("registered");
    fs::create_dir(&root)?;
    Registry::connect(&state, &root)?;
    let item = root.join("bundle");
    fs::create_dir(&item)?;
    fs::write(item.join("note"), b"all bytes")?;
    fs::set_permissions(item.join("note"), fs::Permissions::from_mode(0o640))?;
    xattr::set(item.join("note"), "user.amplefile-test", b"kept")?;
    symlink("note", item.join("link"))?;
    fs::create_dir(item.join(".amplefile"))?;
    fs::write(
        item.join(".amplefile/portable"),
        "ordinary hidden content inside the moved item",
    )?;
    let dest = other.path().join("move");
    let m = fs::metadata(&item)?;
    let r = move_path(&state, &item, &dest, m.dev(), m.ino())?;
    assert!(!r.original_removed, "{r:?}");
    assert_eq!(fs::read(item.join("note"))?, b"all bytes");
    assert_eq!(fs::read(dest.join("note"))?, b"all bytes");
    assert_eq!(fs::read_link(dest.join("link"))?, Path::new("note"));
    assert_eq!(xattr::get(dest.join("note"), "user.amplefile-test")?, None);
    assert_eq!(
        xattr::get(item.join("note"), "user.amplefile-test")?.as_deref(),
        Some(b"kept".as_slice())
    );
    assert_eq!(fs::metadata(dest.join("note"))?.mode() & 0o777, 0o640);
    let protected = root.join("hardlink");
    fs::write(&protected, b"still linked")?;
    fs::hard_link(&protected, root.join("second"))?;
    let p = fs::metadata(&protected)?;
    let bad = other.path().join("hardlink");
    assert!(move_path(&state, &protected, &bad, p.dev(), p.ino()).is_err());
    assert!(!bad.exists());
    assert_eq!(fs::metadata(&protected)?.nlink(), 2);
    Ok(())
}

#[test]
fn conflict_review_choices_and_nested_merge_match_the_file_manager() -> io::Result<()> {
    use amplefile_core::{
        ConflictChoice, ConflictPolicy, InsideChoice, execute_transfer, review_transfer,
    };
    let tmp = tempfile::tempdir()?;
    let state = tmp.path().join("state");
    let a = tmp.path().join("from");
    let b = tmp.path().join("to");
    for p in [&state, &a, &b] {
        fs::create_dir(p)?;
    }
    let source = a.join("sample.txt");
    fs::write(&source, "incoming")?;
    fs::write(b.join("sample.txt"), "older")?;
    let item = || review_transfer(&state, std::slice::from_ref(&source), &b, false);
    let review = item()?;
    assert_eq!(review.conflicts.len(), 1);
    assert_eq!(review.conflicts[0].source.size_bytes, Some(8));
    let mut no_trash =
        |_: &Path, _: u64, _: u64| -> io::Result<String> { panic!("unexpected Trash") };
    let keep = execute_transfer(
        &state,
        &review,
        &ConflictPolicy::default(),
        "one",
        &mut no_trash,
    )?;
    assert!(!keep.partial);
    assert_eq!(fs::read(b.join("sample copy.txt"))?, b"incoming");
    assert_eq!(fs::read(b.join("sample.txt"))?, b"older");
    let skip = ConflictPolicy {
        apply: Some(ConflictChoice::Skip),
        ..Default::default()
    };
    let skipped = execute_transfer(&state, &item()?, &skip, "two", &mut no_trash)?;
    assert!(skipped.written.is_empty());
    assert_eq!(skipped.skipped.len(), 1);
    let dir = a.join("work");
    fs::create_dir_all(dir.join("deep"))?;
    fs::create_dir_all(b.join("work/deep"))?;
    fs::write(dir.join("deep/name"), "incoming")?;
    fs::write(b.join("work/deep/name"), "old")?;
    fs::write(dir.join("no-clash"), "added")?;
    fs::write(dir.join("mismatch"), "file")?;
    fs::create_dir(b.join("work/mismatch"))?;
    let review = review_transfer(&state, std::slice::from_ref(&dir), &b, true)?;
    assert_eq!(review.conflicts[0].inside_clashes, Some(2));
    let policy = ConflictPolicy {
        apply: Some(ConflictChoice::Merge),
        inside: Some(InsideChoice::Replace),
        ..Default::default()
    };
    let disposed = tmp.path().join("trash");
    let result = execute_transfer(&state, &review, &policy, "three", |path, dev, ino| {
        assert_eq!(path, b.join("work/deep/name"));
        let old = fs::symlink_metadata(path)?;
        assert_eq!((old.dev(), old.ino()), (dev, ino));
        fs::rename(path, &disposed)?;
        Ok("trash".into())
    })?;
    assert!(!result.partial, "{:?}", result.failed);
    assert_eq!(result.replaced.len(), 1);
    assert_eq!(fs::read(&disposed)?, b"old");
    assert_eq!(fs::read(b.join("work/deep/name"))?, b"incoming");
    assert_eq!(fs::read(b.join("work/no-clash"))?, b"added");
    assert!(b.join("work/mismatch").is_dir());
    assert_eq!(fs::read(b.join("work/mismatch copy"))?, b"file");
    assert!(!dir.exists());
    Ok(())
}
#[test]
fn window_copy_keeps_project_configuration_without_copying_portable_identity() -> io::Result<()> {
    use amplefile_core::{ConflictPolicy, execute_transfer, review_transfer};
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let project = temp.path().join("Project");
    let destination = temp.path().join("Destination");
    fs::create_dir(&state)?;
    fs::create_dir(&destination)?;
    for (path, bytes) in [
        (".pi/settings.json", "harness settings"),
        ("sub/.work-fold/config", "project settings"),
        ("sub/.AmpleFile/connected-folder.json", "portable identity"),
    ] {
        let file = project.join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, bytes)?;
    }
    let review = review_transfer(&state, std::slice::from_ref(&project), &destination, false)?;
    let result = execute_transfer(
        &state,
        &review,
        &ConflictPolicy::default(),
        "copy",
        |_, _, _| panic!("an ordinary copy does not use Trash"),
    )?;
    assert!(!result.partial, "{:?}", result.failed);
    let copied = destination.join("Project");
    assert_eq!(
        fs::read(copied.join(".pi/settings.json"))?,
        b"harness settings"
    );
    assert_eq!(
        fs::read(copied.join("sub/.work-fold/config"))?,
        b"project settings"
    );
    assert!(!copied.join("sub/.AmpleFile").exists());
    assert!(
        project
            .join("sub/.AmpleFile/connected-folder.json")
            .is_file()
    );
    Ok(())
}

#[test]
fn changed_collision_refuses_and_failed_plain_disposal_puts_back_the_moved_source() -> io::Result<()>
{
    use amplefile_core::{ConflictChoice, ConflictPolicy, execute_transfer, review_transfer};
    let tmp = tempfile::tempdir()?;
    let state = tmp.path().join("state");
    let a = tmp.path().join("from");
    let b = tmp.path().join("to");
    for p in [&state, &a, &b] {
        fs::create_dir(p)?;
    }
    let src = a.join("a");
    let old = b.join("a");
    fs::write(&src, "source")?;
    fs::write(&old, "older")?;
    let source = std::slice::from_ref(&src);
    let policy = ConflictPolicy {
        apply: Some(ConflictChoice::Replace),
        ..Default::default()
    };
    let r = review_transfer(&state, source, &b, true)?;
    fs::rename(&old, b.join("moved-old"))?;
    fs::write(&old, "new occupant")?;
    assert!(execute_transfer(&state, &r, &policy, "1", |_, _, _| panic!()).is_err());
    let r = review_transfer(&state, source, &b, true)?;
    let first = fs::metadata(&src)?.ino();
    let result = execute_transfer(&state, &r, &policy, "2", |p, _, _| {
        assert_eq!(fs::read(p)?, b"new occupant");
        assert!(!src.exists());
        Err(io::Error::other("Trash unavailable"))
    })?;
    assert!(result.partial);
    assert!(result.left_in_target.is_empty());
    assert_eq!(fs::metadata(&src)?.ino(), first);
    assert_eq!(fs::read(&src)?, b"source");
    assert_eq!(fs::read(&old)?, b"new occupant");
    let r = review_transfer(&state, source, &b, false)?;
    let result = execute_transfer(&state, &r, &policy, "3", |p, _, _| {
        fs::rename(p, b.join("trash"))?;
        fs::write(p, "racing arrival")?;
        Ok("trash".into())
    })?;
    assert!(!result.partial);
    assert_eq!(fs::read(&old)?, b"racing arrival");
    assert_eq!(fs::read(b.join("a copy"))?, b"source");
    assert_eq!(fs::read(b.join("trash"))?, b"new occupant");
    Ok(())
}

#[test]
fn explicit_mixed_kind_replace_uses_connected_recovery_preserving_old_bytes() -> io::Result<()> {
    use amplefile_core::{
        ConflictChoice, ConflictPolicy, execute_transfer, list_recently_deleted,
        restore_recently_deleted, review_transfer,
    };
    let tmp = tempfile::tempdir()?;
    let state = tmp.path().join("state");
    let a = tmp.path().join("from");
    let b = tmp.path().join("to");
    for p in [&a, &b] {
        fs::create_dir(p)?;
    }
    let folder = Registry::connect(&state, &b)?;
    let src = a.join("sample");
    fs::write(&src, "new")?;
    fs::create_dir(b.join("sample"))?;
    fs::write(b.join("sample/old"), "preserve")?;
    std::os::unix::fs::symlink("old", b.join("sample/link"))?;
    let sources = std::slice::from_ref(&src);
    let review = review_transfer(&state, sources, &b, false)?;
    assert_eq!(review.affected_folders, std::slice::from_ref(&folder.id));
    let blanket = ConflictPolicy {
        apply: Some(ConflictChoice::Replace),
        ..Default::default()
    };
    let r = execute_transfer(&state, &review, &blanket, "1", |_, _, _| panic!())?;
    assert_eq!(fs::read(&r.written[0])?, b"new");
    assert_eq!(fs::read(b.join("sample/old"))?, b"preserve");
    let review = review_transfer(&state, sources, &b, false)?;
    let mut policy = blanket;
    policy
        .items
        .insert(review.conflicts[0].key.clone(), ConflictChoice::Replace);
    let r = execute_transfer(&state, &review, &policy, "2", |_, _, _| panic!())?;
    assert!(!r.partial, "{:?}", r.failed);
    assert_eq!(fs::read(b.join("sample"))?, b"new");
    assert_eq!(r.replaced[0]["recovery"], "recently-deleted");
    let entry = r.replaced[0]["entryId"].as_str().unwrap();
    assert_eq!(list_recently_deleted(&state)?.entries.len(), 1);
    fs::rename(b.join("sample"), b.join("keep-new"))?;
    restore_recently_deleted(&state, entry)?;
    assert_eq!(fs::read(b.join("sample/old"))?, b"preserve");
    assert_eq!(fs::read_link(b.join("sample/link"))?, Path::new("old"));
    Ok(())
}

#[test]
fn transfer_history_keeps_later_unrelated_edits_and_restores_merged_paths() -> io::Result<()> {
    use amplefile_core::{
        ConflictChoice, ConflictPolicy, execute_transfer, restore_checkpoint, review_transfer,
        transfer_settled_folders,
    };
    let tmp = tempfile::tempdir()?;
    let state = tmp.path().join("state");
    let root = tmp.path().join("root");
    let dest = root.join("desserts");
    let source = root.join("ideas/cakes");
    fs::create_dir_all(dest.join("cakes"))?;
    fs::create_dir_all(&source)?;
    fs::write(source.join("recipe"), "chocolate")?;
    fs::write(root.join("unrelated"), "first version")?;
    let folder = Registry::connect(&state, &root)?;
    let review = review_transfer(&state, std::slice::from_ref(&source), &dest, true)?;
    let merges = ConflictPolicy {
        apply: Some(ConflictChoice::Merge),
        ..Default::default()
    };
    assert!(transfer_settled_folders(&state, &review, &merges)?.is_empty());
    let r = execute_transfer(&state, &review, &merges, "transfer", |_, _, _| panic!())?;
    assert!(!r.partial, "{:?}", r.failed);
    assert_eq!(r.restore_points.len(), 1);
    assert!(!source.exists());
    fs::write(root.join("unrelated"), "later independent work")?;
    restore_checkpoint(
        &state,
        &folder,
        r.restore_points[0]["checkpointId"].as_str().unwrap(),
    )?;
    assert_eq!(fs::read(source.join("recipe"))?, b"chocolate");
    assert!(!dest.join("cakes/recipe").exists());
    assert_eq!(fs::read(root.join("unrelated"))?, b"later independent work");
    let departure = review_transfer(&state, &[source.join("recipe")], tmp.path(), true)?;
    assert_eq!(
        transfer_settled_folders(&state, &departure, &ConflictPolicy::default())?,
        std::slice::from_ref(&folder.id)
    );
    let external = tmp.path().join("outside.txt");
    fs::write(&external, "from outside")?;
    let review = review_transfer(
        &state,
        &[external.clone(), source.join("recipe")],
        &dest,
        true,
    )?;
    let p = ConflictPolicy::default();
    assert!(transfer_settled_folders(&state, &review, &p)?.is_empty());
    let r = execute_transfer(&state, &review, &p, "mixed", |_, _, _| panic!())?;
    assert!(r.copied_instead);
    assert_eq!(r.mode, "copy");
    assert!(external.exists() && source.join("recipe").exists());
    assert_eq!(r.written.len(), 2);
    Ok(())
}

#[test]
fn restart_returns_interrupted_staged_originals_on_both_volumes_without_displacing_arrivals()
-> io::Result<()> {
    use amplefile_core::{
        ConflictChoice, ConflictPolicy, execute_transfer, recover_pending_transfers,
        review_transfer,
    };
    use std::{path::PathBuf, process::Command};
    if let (Some(state), Some(src), Some(to)) = (
        std::env::var_os("AMPLEFILE_TEST_INTERRUPTED_STATE"),
        std::env::var_os("AMPLEFILE_TEST_INTERRUPTED_SOURCE"),
        std::env::var_os("AMPLEFILE_TEST_INTERRUPTED_TARGET"),
    ) {
        let state = PathBuf::from(state);
        let src = PathBuf::from(src);
        let target = PathBuf::from(to);
        let r = review_transfer(&state, std::slice::from_ref(&src), &target, true)?;
        let policy = ConflictPolicy {
            apply: Some(ConflictChoice::Replace),
            ..Default::default()
        };
        execute_transfer(&state, &r, &policy, "forced-exit", |_, _, _| {
            assert!(!src.exists());
            std::process::exit(71)
        })?;
        panic!("expected interrupted staging");
    }
    let home = transfer_directory(std::env::temp_dir())?;
    let second = second_volume()?;
    let roots =
        std::iter::once(home.path().to_owned()).chain(second.as_ref().map(|t| t.path().to_owned()));
    for (i, to) in roots.enumerate() {
        let state = home.path().join(format!("state{i}"));
        let source_dir = home.path().join(format!("source{i}"));
        let target = to.join(format!("dest{i}"));
        for p in [&state, &source_dir, &target] {
            fs::create_dir(p)?;
        }
        let src = source_dir.join("test");
        let prior = target.join("test");
        fs::write(&prior, "destination-original")?;
        fs::write(&src, "move-original")?;
        // This fixture interrupts a move that can release its original.
        // Give disposable files the same SELinux label across both mounts.
        #[cfg(target_os = "linux")]
        if let Some(label) = xattr::get(&prior, "security.selinux")?
            && xattr::get(&src, "security.selinux")?.as_ref() != Some(&label)
        {
            xattr::set(&src, "security.selinux", &label)?;
        }
        let identity = fs::metadata(&src)?.ino();
        let exit=Command::new(std::env::current_exe()?).arg("--exact").arg("restart_returns_interrupted_staged_originals_on_both_volumes_without_displacing_arrivals").env("AMPLEFILE_TEST_INTERRUPTED_STATE",&state).env("AMPLEFILE_TEST_INTERRUPTED_SOURCE",&src).env("AMPLEFILE_TEST_INTERRUPTED_TARGET",&target).status()?;
        assert_eq!(exit.code(), Some(71));
        assert!(!src.exists());
        assert_eq!(fs::read(&prior)?, b"destination-original");
        if i == 1 {
            fs::write(&src, "new arrival")?;
        }
        let recovered = recover_pending_transfers(&state)?;
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].status, "restored", "{:?}", recovered[0].error);
        assert_eq!(recovered[0].receipt, "forced-exit");
        let result = recovered[0].path.as_ref().unwrap();
        assert_eq!(fs::read(result)?, b"move-original");
        if i == 0 {
            assert_eq!(result, &src);
            assert_eq!(fs::metadata(&src)?.ino(), identity);
        } else {
            assert_eq!(fs::read(&src)?, b"new arrival");
            assert_ne!(result, &src);
        }
        assert_eq!(fs::read(&prior)?, b"destination-original");
        assert_eq!(fs::read_dir(&target)?.count(), 1);
        assert!(recover_pending_transfers(&state)?.is_empty());
    }
    Ok(())
}

#[test]
fn transfer_review_accepts_five_thousand_items_and_refuses_larger_selections() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let source = fixture.path().join("source");
    let destination = fixture.path().join("destination");
    for dir in [&state, &source, &destination] {
        fs::create_dir(dir)?;
    }
    let mut paths = Vec::new();
    for n in 0..5_000 {
        let file = source.join(format!("item-{n}"));
        fs::File::create(&file)?;
        paths.push(file);
    }
    for cut in [false, true] {
        assert!(amplefile_core::review_transfer(&state, &paths, &destination, cut).is_ok());
    }
    paths.push(source.join("extra"));
    assert_eq!(
        amplefile_core::review_transfer(&state, &paths, &destination, false)
            .unwrap_err()
            .to_string(),
        "Choose items to copy or move."
    );
    Ok(())
}

#[test]
fn cross_volume_cut_names_the_recently_deleted_original_when_history_skips_bytes() -> io::Result<()>
{
    use amplefile_core::{
        FileOperation, execute_transfer_with_progress, list_recently_deleted,
        restore_recently_deleted, review_transfer,
    };
    use std::io::{Seek, SeekFrom, Write};

    let temp = transfer_directory(std::env::temp_dir())?;
    let Some(destination) = second_volume()? else {
        return Ok(());
    };
    assert_ne!(
        fs::metadata(temp.path())?.dev(),
        fs::metadata(destination.path())?.dev()
    );
    let state = temp.path().join("state");
    let root = temp.path().join("Workshop");
    let source = root.join("Project");
    fs::create_dir_all(&source)?;
    let folder = Registry::connect(&state, &root)?;
    let needs_original_folder = recovery_metadata::needs_original(&source)?;
    let mut file = fs::File::create(source.join("large.txt"))?;
    file.seek(SeekFrom::Start(100 * 1024 * 1024))?;
    file.write_all(b"last byte range")?;
    fs::write(source.join("note.txt"), b"smaller neighbor")?;
    let review = review_transfer(
        &state,
        std::slice::from_ref(&source),
        destination.path(),
        true,
    )?;
    let progress = FileOperation::default();
    let answer = execute_transfer_with_progress(
        &state,
        &review,
        &Default::default(),
        "cross-volume-cut",
        &progress,
        |_, _, _| Err(io::Error::other("No replacement was requested.")),
    )?;
    assert!(!answer.partial, "{answer:?}");
    let status = progress.status();
    assert_eq!(status.items_done, 1);
    assert!(status.bytes_done > 0, "{status:?}");
    assert!(!progress.stop());
    assert!(!source.exists());
    assert_eq!(answer.moves.len(), 1);
    assert_eq!(answer.recently_deleted.len(), 1);
    assert_eq!(answer.recently_deleted[0]["path"], "Project");
    let entry = answer.recently_deleted[0]["entryId"]
        .as_str()
        .expect("entry id");
    let listing = list_recently_deleted(&state)?;
    assert_eq!(listing.entries[0]["connectedFolderId"], folder.id);
    let reason = if needs_original_folder {
        "excluded"
    } else {
        "too_large"
    };
    assert_eq!(listing.entries[0]["uncovered"][0]["reason"], reason);

    restore_recently_deleted(&state, entry)?;
    let mut restored = fs::File::open(source.join("large.txt"))?;
    restored.seek(SeekFrom::Start(100 * 1024 * 1024))?;
    let mut tail = String::new();
    std::io::Read::read_to_string(&mut restored, &mut tail)?;
    assert_eq!(tail, "last byte range");
    assert_eq!(fs::read(source.join("note.txt"))?, b"smaller neighbor");
    let arrived = destination.path().join("Project");
    assert_eq!(
        fs::metadata(arrived.join("large.txt"))?.len(),
        restored.metadata()?.len()
    );
    assert_eq!(fs::read(arrived.join("note.txt"))?, b"smaller neighbor");
    Ok(())
}

/// Set this to a disposable mount whose renameat2 rejects RENAME_NOREPLACE.
#[cfg(target_os = "linux")]
#[test]
fn filesystem_without_noreplace_keeps_occupants_and_moves_files_and_folders() -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use std::os::unix::fs::MetadataExt;
    let Some(volume) = noreplace_mount::NoReplaceMount::open()? else {
        return Ok(());
    };
    let profile = tempfile::tempdir()?;
    let mount = tempfile::tempdir_in(volume.path())?;
    let file = mount.path().join("original");
    let free = mount.path().join("renamed");
    let occupied = mount.path().join("occupied");
    let destination = mount.path().join("destination");
    fs::write(&file, b"source")?;
    fs::write(&occupied, b"keep")?;
    fs::create_dir(&destination)?;

    let unsupported = renameat_with(CWD, &file, CWD, &free, RenameFlags::NOREPLACE);
    assert!(
        matches!(
            unsupported,
            Err(rustix::io::Errno::INVAL | rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOSYS)
        ),
        "{unsupported:?}"
    );
    let pin = fs::metadata(&file)?;
    let error = amplefile_core::move_path(profile.path(), &file, &occupied, pin.dev(), pin.ino())
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&occupied)?, b"keep");
    amplefile_core::move_path(profile.path(), &file, &free, pin.dev(), pin.ino())?;
    assert_eq!(fs::read(&free)?, b"source");
    assert!(!file.exists());

    let folder = mount.path().join("folder");
    fs::create_dir(&folder)?;
    fs::write(folder.join("child"), b"child")?;
    let review = amplefile_core::review_transfer(
        profile.path(),
        std::slice::from_ref(&folder),
        &destination,
        true,
    )?;
    let moved = amplefile_core::execute_transfer(
        profile.path(),
        &review,
        &Default::default(),
        "mount-test",
        |_, _, _| panic!("unexpected replacement"),
    )?;
    assert!(!moved.partial, "{:?}", moved.failed);
    assert!(!folder.exists());
    assert_eq!(fs::read(destination.join("folder/child"))?, b"child");

    let review = amplefile_core::review_transfer(
        profile.path(),
        std::slice::from_ref(&free),
        &destination,
        false,
    )?;
    let copied = amplefile_core::execute_transfer(
        profile.path(),
        &review,
        &Default::default(),
        "mount-copy-test",
        |_, _, _| panic!("unexpected replacement"),
    )?;
    assert!(!copied.partial, "{:?}", copied.failed);
    assert_eq!(fs::read(destination.join("renamed"))?, b"source");

    let connected = mount.path().join("Connected");
    fs::create_dir_all(connected.join("Inbox"))?;
    let folder = Registry::connect(profile.path(), &connected)?;
    fs::write(connected.join("notes"), b"registered content")?;
    amplefile_core::rename_entry(profile.path(), &folder, Path::new("notes"), "renamed")?;
    amplefile_core::move_entry(
        profile.path(),
        &folder,
        Path::new("renamed"),
        Path::new("Inbox"),
    )?;
    assert_eq!(
        fs::read(connected.join("Inbox/renamed"))?,
        b"registered content"
    );

    let tracked = connected.join("Inbox/renamed");
    let added = connected.join("Inbox/added");
    let saved = amplefile_core::save_checkpoint(profile.path(), &folder, Some("Before editing"))?;
    fs::write(&tracked, b"edited content")?;
    fs::write(&added, b"added after saving")?;
    let restored = amplefile_core::restore_checkpoint(
        profile.path(),
        &folder,
        &saved.checkpoint.checkpoint_id,
    )?;
    assert_eq!(fs::read(&tracked)?, b"registered content");
    assert!(!added.exists());
    amplefile_core::restore_checkpoint(profile.path(), &folder, &restored.safety_checkpoint_id)?;
    assert_eq!(fs::read(&tracked)?, b"edited content");
    assert_eq!(fs::read(&added)?, b"added after saving");
    assert!(
        fs::read_dir(&connected)?.all(|entry| entry.is_ok_and(|entry| {
            !entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(b".amplefile-copy-")
        }))
    );
    Ok(())
}

#[test]
fn a_terminal_receipt_failure_preserves_the_report_of_a_completed_departure() -> io::Result<()> {
    use amplefile_core::{
        ConflictPolicy, DepartureJournal, FileOperation, execute_receipted_transfer,
        review_transfer,
    };
    use serde_json::Value;
    struct BrokenJournal(Vec<Value>);
    impl DepartureJournal for BrokenJournal {
        fn begin(
            &mut self,
            source: &Path,
            from: Option<&str>,
            to: Option<&str>,
        ) -> io::Result<String> {
            assert_eq!(source.file_name().unwrap(), "departing.txt");
            assert!(from.is_some() && to.is_none());
            Ok("fixture-departure".into())
        }
        fn finish(&mut self, receipt: &str, result: io::Result<Value>) -> io::Result<()> {
            assert_eq!(receipt, "fixture-departure");
            self.0.push(result?);
            Err(io::Error::other(
                "receipt filesystem stopped accepting writes",
            ))
        }
    }

    let scratch = tempfile::tempdir()?;
    let state = scratch.path().join("profile");
    let project = scratch.path().join("Project");
    let destination = scratch.path().join("Destination");
    fs::create_dir(&project)?;
    fs::create_dir(&destination)?;
    let registered = Registry::connect(&state, &project)?;
    let item = project.join("departing.txt");
    fs::write(&item, b"the file moved")?;
    let review = review_transfer(&state, std::slice::from_ref(&item), &destination, true)?;
    let mut journal = BrokenJournal(Vec::new());
    let answer = execute_receipted_transfer(
        &state,
        &review,
        &ConflictPolicy::default(),
        "fixture",
        &FileOperation::default(),
        &mut journal,
        |_, _, _| unreachable!(),
    )?;

    let landed = destination.join("departing.txt");
    assert!(!item.exists());
    assert_eq!(fs::read(&landed)?, b"the file moved");
    assert_eq!(answer.written, [landed]);
    assert_eq!(answer.moves.len(), 1);
    assert_eq!(journal.0[0]["connectedFolderId"], registered.id);
    assert!(!answer.partial);
    assert!(answer.failed.is_none());
    assert_eq!(answer.warnings[0]["path"], serde_json::json!(item));
    assert!(
        answer.warnings[0]["message"]
            .as_str()
            .unwrap()
            .contains("receipt filesystem stopped accepting writes")
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn cross_device_move_retains_a_differently_labelled_selinux_original() -> io::Result<()> {
    let source_dir = tempfile::tempdir()?;
    let target_dir = tempfile::tempdir_in("/dev/shm")?;
    let state = source_dir.path().join("profile");
    fs::create_dir(&state)?;
    let source = source_dir.path().join("labelled");
    let expected = target_dir.path().join("label-probe");
    fs::write(&source, b"keep both labelled copies")?;
    fs::write(&expected, b"probe")?;
    let label = xattr::get(&source, "security.selinux")?;
    let target_label = xattr::get(&expected, "security.selinux")?;
    let pin = fs::metadata(&source)?;
    if label.is_none()
        || target_label.is_none()
        || label == target_label
        || pin.dev() == fs::metadata(&expected)?.dev()
    {
        use std::io::Write;
        writeln!(
            io::stderr(),
            "SKIP labelled move: the fixture needs two mounts with different SELinux labels"
        )?;
        return Ok(());
    }
    let target = target_dir.path().join("labelled");
    let result = move_path(&state, &source, &target, pin.dev(), pin.ino())?;
    assert!(!result.original_removed, "{result:?}");
    assert_eq!(fs::read(&source)?, b"keep both labelled copies");
    assert_eq!(fs::read(&target)?, b"keep both labelled copies");
    assert_eq!(xattr::get(&source, "security.selinux")?, label);
    assert_eq!(xattr::get(&target, "security.selinux")?, target_label);
    Ok(())
}
