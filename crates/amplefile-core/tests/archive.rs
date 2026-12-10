use amplefile_core::{
    ConflictChoice, ConflictPolicy, FileOperation, InsideChoice, Registry, prepare_compress,
    prepare_extract, review_extract,
};
use serde_json::Value;
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
};
use zip::{ZipWriter, write::SimpleFileOptions};
fn setup() -> io::Result<(tempfile::TempDir, PathBuf, PathBuf)> {
    let t = tempfile::tempdir()?;
    let s = t.path().join("state");
    let root = t.path().join("notes");
    fs::create_dir(&root)?;
    Registry::connect(&s, &root)?;
    Ok((t, s, root))
}
fn never(_: &Path, _: u64, _: u64) -> io::Result<String> {
    panic!("a plain original was unexpectedly replaced")
}
fn extract(s: &Path, p: &Path, policy: ConflictPolicy) -> io::Result<Value> {
    let r = review_extract(s, p)?;
    let prepared = prepare_extract(s, p, &r.token, policy, FileOperation::default())?;
    prepared
        .publish(s, "archive-test", never)
        .map_err(Into::into)
}
fn zip(p: &Path, entries: &[(&str, &str)], links: &[(&str, &str)]) -> io::Result<()> {
    let mut w = ZipWriter::new(fs::File::create(p)?);
    for (n, t) in entries {
        w.start_file(*n, SimpleFileOptions::default().unix_permissions(0o755))?;
        w.write_all(t.as_bytes())?
    }
    for (n, t) in links {
        w.add_symlink(*n, *t, SimpleFileOptions::default())?;
    }
    w.finish()?;
    Ok(())
}
#[test]
fn compress_roundtrip_hides_metadata_preserves_links_and_produces_targeted_history()
-> io::Result<()> {
    let (_t, s, root) = setup()?;
    let dir = root.join("Ideas");
    fs::create_dir_all(dir.join(".pi"))?;
    fs::write(dir.join(".pi/private"), "hidden")?;
    fs::create_dir_all(dir.join("docs"))?;
    fs::write(dir.join("docs/one"), "recipe")?;
    fs::set_permissions(dir.join("docs/one"), fs::Permissions::from_mode(0o755))?;
    symlink("docs/one", dir.join("shortcut"))?;
    let control = FileOperation::default();
    let v = prepare_compress(&s, std::slice::from_ref(&dir), control.clone())?
        .publish(&s, "compress", never)?;
    assert_eq!(v["path"], root.join("Ideas.zip").to_str().unwrap());
    assert!(!v["restorePoints"].as_array().unwrap().is_empty());
    assert_eq!(control.status().items_done, 4);
    let z = root.join("Ideas.zip");
    let a = review_extract(&s, &z)?;
    assert_eq!(a.name, "Ideas");
    assert!(a.conflicts[0].can_merge);
    assert!(a.conflicts[0].inside_clashes.is_none());
    let v = extract(&s, &z, Default::default())?;
    assert_eq!(v["path"], root.join("Ideas copy").to_str().unwrap());
    assert_eq!(fs::read(root.join("Ideas copy/shortcut"))?, b"recipe");
    assert!(fs::symlink_metadata(root.join("Ideas copy/shortcut"))?.is_symlink());
    assert!(!root.join("Ideas copy/.pi").exists());
    assert_eq!(
        fs::metadata(root.join("Ideas copy/docs/one"))?
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    assert_ne!(v["restorePoints"], serde_json::json!([]));
    Ok(())
}
#[test]
fn compress_and_extract_round_trip_more_than_200000_entries() -> io::Result<()> {
    // Over 400,000 directory entries and a large archive: keep them on disk under
    // Cargo's target directory, not in a RAM-backed /tmp.
    let fixture = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR"))?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("notes");
    fs::create_dir(&root)?;
    Registry::connect(&state, &root)?;
    let source = root.join("Collection");
    fs::create_dir(&source)?;
    for group in 0..100 {
        let directory = source.join(format!("{group:02}"));
        fs::create_dir(&directory)?;
        let original = directory.join("note-0000");
        fs::write(&original, "original bytes")?;
        for file in 1..2000 {
            fs::hard_link(&original, directory.join(format!("note-{file:04}")))?;
        }
    }
    let result = prepare_compress(&state, &[source], FileOperation::default())?.publish(
        &state,
        "large-archive",
        never,
    )?;
    let path = Path::new(result["path"].as_str().expect("published filename"));
    let review = review_extract(&state, path)?;
    assert_eq!(review.name, "Collection");
    let op = FileOperation::default();
    let result = prepare_extract(&state, path, &review.token, Default::default(), op.clone())?
        .publish(&state, "extract-large-archive", never)?;
    assert_eq!(op.status().total_items, Some(200_101));
    let copy = Path::new(result["path"].as_str().expect("extracted folder"));
    assert_eq!(copy, root.join("Collection copy"));
    assert_eq!(fs::read(copy.join("00/note-0000"))?, b"original bytes");
    assert_eq!(fs::read(copy.join("99/note-1999"))?, b"original bytes");
    Ok(())
}

#[test]
fn compress_refuses_names_that_cannot_round_trip() -> io::Result<()> {
    let (fixture, state, connected) = setup()?;
    let standard = fixture.path().join("standard");
    fs::create_dir(&standard)?;
    for (folder, name, message) in [
        (
            &standard,
            r"report\draft",
            "The selected item has a path that cannot be extracted.",
        ),
        (
            &connected,
            r"report\draft",
            "Choose a content path inside this Connected Folder.",
        ),
        (
            &connected,
            "a:b",
            "An archive entry would land outside its folder. Nothing was extracted.",
        ),
    ] {
        let source = folder.join(name);
        fs::write(&source, "keep these bytes")?;
        let result = prepare_compress(
            &state,
            std::slice::from_ref(&source),
            FileOperation::default(),
        );
        assert_eq!(
            result.err().expect("Compress refused the name").to_string(),
            message
        );
        assert_eq!(fs::read(source)?, b"keep these bytes");
        assert!(!folder.join(format!("{name}.zip")).exists());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn compress_refuses_an_archive_path_over_4096_bytes() -> io::Result<()> {
    use rustix::fs::{self as unix, Mode, OFlags};

    let (_fixture, state, root) = setup()?;
    let source = root.join("Deep");
    fs::create_dir(&source)?;
    let mut parent = unix::open(&source, OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty())?;
    let component = "x".repeat(255);
    // Walk by descriptor so this fixture can exceed PATH_MAX on disk.
    for _ in 0..16 {
        unix::mkdirat(&parent, component.as_str(), Mode::from_raw_mode(0o700))?;
        parent = unix::openat(
            &parent,
            component.as_str(),
            OFlags::RDONLY | OFlags::DIRECTORY,
            Mode::empty(),
        )?;
    }
    let result = prepare_compress(&state, &[source], FileOperation::default());
    assert_eq!(
        result.err().expect("Compress refused the path").to_string(),
        "Archive entry path is too long."
    );
    assert!(!root.join("Deep.zip").exists());
    Ok(())
}

#[test]
fn refuses_invalid_paths_and_uses_an_enclosing_folder_for_instructions() -> io::Result<()> {
    let (t, s, root) = setup()?;
    let z = root.join("Delivery.zip");
    zip(&z, &[("AGENTS.md", "ordinary data")], &[])?;
    let v = extract(&s, &z, Default::default())?;
    assert_eq!(v["path"], root.join("Delivery").to_str().unwrap());
    assert!(!root.join("AGENTS.md").exists());
    let bad = root.join("Invalid.zip");
    zip(&bad, &[("safe", "first"), ("../outside", "bad")], &[])?;
    assert!(review_extract(&s, &bad).is_err());
    assert!(!t.path().join("outside").exists());
    assert!(!root.join("safe").exists());
    let l = root.join("Links.zip");
    zip(
        &l,
        &[
            ("items/okay", "data"),
            ("items/.amplefile/session", "private"),
            ("items/._okay", "metadata"),
            ("__MACOSX/ignore", "meta"),
        ],
        &[
            ("items/good", "okay"),
            ("items/bad", "../outside"),
            ("items/chain", "bad/../../escape"),
        ],
    )?;
    let v = extract(&s, &l, Default::default())?;
    assert_eq!(fs::read(root.join("items/good"))?, b"data");
    assert!(!root.join("items/.amplefile").exists());
    assert!(!root.join("items/._okay").exists());
    assert!(fs::symlink_metadata(root.join("items/bad")).is_err());
    assert!(fs::symlink_metadata(root.join("items/chain")).is_err());
    assert!(v["skipped"].as_array().unwrap().len() >= 3);
    Ok(())
}
#[test]
fn merge_never_retargets_links_and_changed_or_cancelled_extract_keeps_existing_bytes()
-> io::Result<()> {
    let (_t, s, root) = setup()?;
    let z = root.join("project.zip");
    zip(
        &z,
        &[("Project/note", "incoming"), ("Project/new/deep", "new")],
        &[
            ("Project/link", "note"),
            ("Project/new/internal", "deep"),
            ("Project/new/leaves", "../note"),
        ],
    )?;
    let a = root.join("Project");
    fs::create_dir(&a)?;
    fs::write(a.join("note"), "old")?;
    let r = review_extract(&s, &z)?;
    let op = FileOperation::default();
    let mut policy = ConflictPolicy::default();
    policy
        .items
        .insert(z.to_str().unwrap().into(), ConflictChoice::Merge);
    policy.inside = Some(InsideChoice::KeepBoth);
    let stop = prepare_extract(&s, &z, &r.token, policy.clone(), op.clone())?;
    assert!(op.stop());
    assert_eq!(
        stop.publish(&s, "stopped", never).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert!(!a.join("new").exists());
    let staged = prepare_extract(&s, &z, &r.token, policy.clone(), Default::default())?;
    fs::write(a.join("new arrival"), "new owner bytes")?;
    assert!(staged.publish(&s, "stale", never).is_err());
    assert!(!a.join("new").exists());
    let v = extract(&s, &z, policy)?;
    assert!(v["failed"].is_null(), "{v}");
    assert_eq!(v["path"], a.to_str().unwrap());
    assert_eq!(fs::read(a.join("note"))?, b"old");
    assert_eq!(fs::read(a.join("note copy"))?, b"incoming");
    assert_eq!(fs::read(a.join("new/internal"))?, b"new");
    assert!(fs::symlink_metadata(a.join("link")).is_err());
    assert!(fs::symlink_metadata(a.join("new/leaves")).is_err());
    Ok(())
}
#[test]
#[ignore = "requires Python's independent ZIP/TAR/GZIP readers and writers"]
fn python_tar_zip_interoperability_and_large_stream_stop() -> io::Result<()> {
    let (_t, s, root) = setup()?;
    let result=Command::new("python3").arg("-c").arg(r#"
import io,sys,tarfile,zipfile,pathlib
p=pathlib.Path(sys.argv[1])
for name,mode in [('sample.tar','w'),('compressed.tgz','w:gz')]:
 with tarfile.open(p/name,mode,format=tarfile.PAX_FORMAT) as tar:
  data=b'hello tar'; item=tarfile.TarInfo('materials/'+('long-'*36)+'recipe');item.size=len(data);item.mode=0o755;tar.addfile(item,io.BytesIO(data))
  item=tarfile.TarInfo('materials/note');item.type=tarfile.SYMTYPE;item.linkname=('long-'*36)+'recipe';tar.addfile(item)
with zipfile.ZipFile(p/'external.zip','w',compression=zipfile.ZIP_DEFLATED) as z:
 z.writestr('external.txt','external content'); z.writestr('external.txt','duplicate must not replace')
with open(p/'wide.zip','w+b') as f:
 f.seek(0x100000010)
 with zipfile.ZipFile(f,'w') as z:z.writestr('tiny.txt','zip64 offsets')
"#).arg(&root).status()?;
    assert!(result.success());
    for (n, d) in [
        ("sample.tar", "materials"),
        ("compressed.tgz", "materials copy"),
    ] {
        let v = extract(&s, &root.join(n), Default::default())?;
        assert_eq!(v["path"], root.join(d).to_str().unwrap());
        assert_eq!(fs::read(root.join(d).join("note"))?, b"hello tar");
    }
    let wide = extract(&s, &root.join("wide.zip"), Default::default())?;
    assert_eq!(fs::read(wide["path"].as_str().unwrap())?, b"zip64 offsets");
    let duplicates = extract(&s, &root.join("external.zip"), Default::default())?;
    assert!(
        duplicates["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["reason"] == "repeat")
    );
    let file = root.join("external.txt");
    let z = prepare_compress(&s, std::slice::from_ref(&file), Default::default())?
        .publish(&s, "compress", never)?;
    assert!(Command::new("python3").arg("-c").arg("import zipfile,sys; z=zipfile.ZipFile(sys.argv[1]); assert z.read('external.txt')==b'external content'; assert z.testzip() is None").arg(z["path"].as_str().unwrap()).status()?.success());
    let large = root.join("large.bin");
    fs::File::create(&large)?.set_len(64 * 1024 * 1024)?;
    let op = FileOperation::default();
    std::thread::scope(|scope| {
        let job = scope.spawn(|| prepare_compress(&s, std::slice::from_ref(&large), op.clone()));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while op.status().bytes_done < 128 * 1024 && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        assert!(op.status().bytes_done >= 128 * 1024);
        assert!(op.stop());
        assert!(matches!(job.join().unwrap(),Err(e) if e.kind()==io::ErrorKind::Interrupted));
    });
    assert!(!root.join("large.bin.zip").exists());
    assert!(!fs::read_dir(root)?.any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".amplefile-copy-")
    }));
    Ok(())
}

#[test]
fn restart_only_discards_the_exact_abandoned_archive_working_tree() -> io::Result<()> {
    const STATE: &str = "AMPLEFILE_TEST_ARCHIVE_RECOVERY_STATE";
    if let (Some(state), Some(file)) = (
        std::env::var_os(STATE),
        std::env::var_os("AMPLEFILE_TEST_ARCHIVE_RECOVERY_FILE"),
    ) {
        let pending = prepare_compress(Path::new(&state), &[file.into()], Default::default())?;
        assert_eq!(amplefile_core::recover_archive_work(Path::new(&state))?, 0);
        std::mem::forget(pending);
        std::process::exit(71);
    }
    let (_t, state, root) = setup()?;
    let file = root.join("notes.txt");
    fs::write(&file, "durable input")?;
    fn interrupted(state: &Path, file: &Path) -> io::Result<()> {
        let status = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "restart_only_discards_the_exact_abandoned_archive_working_tree",
            ])
            .env(STATE, state)
            .env("AMPLEFILE_TEST_ARCHIVE_RECOVERY_FILE", file)
            .status()?;
        assert_eq!(status.code(), Some(71));
        Ok(())
    }
    interrupted(&state, &file)?;
    assert_eq!(amplefile_core::recover_archive_work(&state)?, 1);
    assert_eq!(amplefile_core::recover_archive_work(&state)?, 0);
    assert!(!root.join("notes.txt.zip").exists());
    assert_eq!(fs::read(&file)?, b"durable input");
    interrupted(&state, &file)?;
    let stage = fs::read_dir(&root)?
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".amplefile-copy-")
        })
        .unwrap()
        .path();
    fs::rename(&stage, root.join("moved stage"))?;
    fs::create_dir(&stage)?;
    fs::write(stage.join("other"), "leave alone")?;
    assert_eq!(amplefile_core::recover_archive_work(&state)?, 0);
    assert_eq!(fs::read(stage.join("other"))?, b"leave alone");
    Ok(())
}

#[test]
fn archive_replace_pins_nested_original_bytes_and_preserves_their_recovery() -> io::Result<()> {
    let (_t, s, root) = setup()?;
    let z = root.join("bundle.zip");
    let file = root.join("notes");
    fs::write(&file, "old text")?;
    zip(&z, &[("notes", "new text")], &[])?;
    let policy = ConflictPolicy {
        apply: Some(ConflictChoice::Replace),
        ..Default::default()
    };
    let applied = extract(&s, &z, policy.clone())?;
    assert_eq!(fs::read(file)?, b"new text");
    assert_eq!(applied["replaced"].as_array().unwrap().len(), 1);
    assert_ne!(applied["restorePoints"], serde_json::json!([]));
    let z = root.join("tree.zip");
    let dir = root.join("Folder");
    fs::create_dir(&dir)?;
    fs::write(dir.join("inside"), "old")?;
    zip(&z, &[("Folder/new-file", "new")], &[])?;
    let captured = review_extract(&s, &z)?;
    fs::write(dir.join("inside"), "a later edit")?;
    assert!(prepare_extract(&s, &z, &captured.token, policy, Default::default()).is_err());
    assert_eq!(fs::read(dir.join("inside"))?, b"a later edit");
    let captured = review_extract(&s, &z)?;
    assert!(
        captured
            .skipped(
                &z,
                &captured.token,
                &ConflictPolicy {
                    apply: Some(ConflictChoice::Skip),
                    ..Default::default()
                }
            )?
            .unwrap()["path"]
            .is_null()
    );
    Ok(())
}
