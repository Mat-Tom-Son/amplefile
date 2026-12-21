use super::*;
use std::{fs as disk, io::Write, os::unix::fs::symlink};

struct Example {
    _temp: tempfile::TempDir,
    state: PathBuf,
    parent: PathBuf,
    path: PathBuf,
    held: Option<Stage>,
}

impl Example {
    fn new() -> crate::CoreResult<Self> {
        Self::with_read_only_child(false)
    }

    fn with_read_only_child(read_only: bool) -> crate::CoreResult<Self> {
        let temp = tempfile::tempdir()?;
        let state = temp.path().join("profile");
        let parent = temp.path().join("disk");
        disk::create_dir(&parent)?;
        disk::create_dir(&state)?;
        disk::write(parent.join("outside"), b"original")?;
        let mut stage = Stage::for_copy(&root_dir(&parent)?)?;
        let path = parent.join(&stage.name);
        let watch = Watch::mark(&state, &parent, &mut stage)?;
        let nested = path.join("album");
        disk::create_dir(&nested)?;
        let child = child_dir(&stage.dir, "album")?;
        watch.witness.directory(&child);
        symlink(parent.join("outside"), nested.join("alias"))?;
        watch.witness.link(&child, c"alias");
        let mut file = File::create_new(nested.join("ready"))?;
        watch.witness.writing(&file);
        file.write_all(b"first")?;
        file.sync_all()?;
        watch.witness.complete(&fs::fstat(&file)?);
        let mut part = File::create_new(nested.join("partial"))?;
        watch.witness.writing(&part);
        part.write_all(b"interrupted")?;
        part.sync_all()?;
        if read_only {
            fs::fchmod(&child, Mode::from_raw_mode(0o555))?;
        }
        watch.record(&stage, SystemTime::now())?;
        // Model the now-inaccessible disk. Stage::drop cannot clear it.
        stage.preserve = true;
        Ok(Self {
            _temp: temp,
            state,
            parent,
            path,
            held: Some(stage),
        })
    }

    fn release(&mut self) {
        drop(self.held.take());
    }
    fn count(&self) -> crate::CoreResult<usize> {
        Ok(disk::read_dir(self.state.join(STORE))?.count())
    }
    fn recover(&self) -> crate::CoreResult<usize> {
        recover_interrupted_copies(&self.state)
    }
}

#[test]
fn a_finished_stage_releases_its_lock_before_a_child_executes() -> crate::CoreResult<()> {
    let mut example = Example::new()?;
    // A child between fork and exec still has the same open file description.
    // A duplicate models that interval without relying on thread scheduling.
    let inherited = example.held.as_ref().unwrap().dir.try_clone()?;
    assert_eq!(example.recover()?, 0, "the live copy is still protected");
    example.release();
    assert_eq!(example.recover()?, 1);
    assert!(!example.path.exists());
    assert_eq!(example.count()?, 0);
    drop(inherited);
    Ok(())
}

#[test]
fn reclaim_one_unpublished_copy_only_when_the_disk_is_back() -> crate::CoreResult<()> {
    let mut e = Example::new()?;
    assert_eq!(e.recover()?, 0, "live stage lock");
    e.release();
    let aside = e.state.with_file_name("aside");
    disk::rename(&e.parent, &aside)?;
    assert_eq!(e.recover()?, 0, "offline");
    disk::create_dir(&e.parent)?;
    let other = e.parent.join(e.path.file_name().unwrap());
    disk::create_dir(&other)?;
    disk::write(other.join("own"), b"separate")?;
    assert_eq!(e.recover()?, 0, "substituted mount");
    assert_eq!(disk::read(other.join("own"))?, b"separate");
    disk::rename(&e.parent, e.state.with_file_name("other"))?;
    disk::rename(&aside, &e.parent)?;
    assert_eq!(recover(&e.state, Some(&aside))?, 0);
    assert_eq!(e.count()?, 1);
    assert_eq!(recover(&e.state, Some(&e.parent))?, 1);
    assert_eq!(e.count()?, 0);
    assert!(!e.path.exists());
    assert_eq!(disk::read(e.parent.join("outside"))?, b"original");
    assert_eq!(e.recover()?, 0);
    Ok(())
}

#[test]
fn an_unwritable_directory_stops_cleanup_before_removal() -> crate::CoreResult<()> {
    let mut e = Example::with_read_only_child(true)?;
    e.release();
    let album = e.path.join("album");
    let child = root_dir(&album)?;
    let accessible = can_remove_children(&child).is_ok();
    // A privileged test runner or an ACL can override the mode bits.
    if !accessible {
        assert_eq!(e.recover()?, 0);
        assert_eq!(e.count()?, 1);
        assert_eq!(disk::read(album.join("ready"))?, b"first");
        assert_eq!(disk::read(album.join("partial"))?, b"interrupted");
    }
    fs::fchmod(&child, Mode::from_raw_mode(0o700))?;
    Ok(())
}

#[test]
fn edited_unexpected_and_replaced_items_keep_the_entire_copy() -> crate::CoreResult<()> {
    for change in [
        "edited", "partial", "replaced", "renamed", "added", "alias", "marker", "missing", "stage",
    ] {
        let mut e = Example::new()?;
        e.release();
        let folder = e.path.join("album");
        let ready = folder.join("ready");
        let mut expected = b"first".as_slice();
        match change {
            "edited" => {
                expected = b"later";
                let old = ready.metadata()?.modified()?;
                disk::write(&ready, expected)?;
                File::open(&ready)?.set_modified(old)?;
            }
            "partial" => disk::write(folder.join("partial"), b"replacement")?,
            "replaced" => {
                disk::remove_file(&ready)?;
                disk::write(&ready, expected)?;
            }
            "renamed" => disk::rename(folder.join("partial"), folder.join("other"))?,
            "added" => disk::write(folder.join("addition"), b"important")?,
            "alias" => {
                disk::remove_file(folder.join("alias"))?;
                symlink(&e.state, folder.join("alias"))?;
            }
            "marker" => File::open(&e.path)?.remove_xattr(MARKER)?,
            "missing" => disk::remove_file(folder.join("partial"))?,
            "stage" => {
                let original = e.parent.join("moved");
                disk::rename(&e.path, &original)?;
                symlink(&original, &e.path)?;
            }
            _ => unreachable!(),
        }
        assert_eq!(e.recover()?, 0, "{change}");
        assert_eq!(e.count()?, 1);
        assert_eq!(disk::read(&ready)?, expected, "{change}");
        assert_eq!(disk::read(e.parent.join("outside"))?, b"original");
    }
    Ok(())
}

#[test]
fn a_local_or_reachable_stage_never_leaves_a_recovery_note() -> crate::CoreResult<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path();
    let parent = root_dir(path)?;
    let mut stage = Stage::for_copy(&parent)?;
    assert!(Watch::start(path, path, &mut stage)?.is_none());
    Watch::mark(path, path, &mut stage)?.interrupted(&mut stage, false)?;
    assert!(!path.join(&stage.name).exists());
    assert!(!path.join(STORE).exists());
    drop(stage);
    let untracked = path.join(format!(".amplefile-copy-{}", uuid::Uuid::new_v4()));
    disk::create_dir(&untracked)?;
    disk::write(untracked.join("untracked"), b"original")?;
    disk::create_dir(path.join(STORE))?;
    let note = path.join(STORE).join(format!(
        "{}.json",
        untracked.file_name().unwrap().to_string_lossy()
    ));
    disk::write(note, b"incomplete")?;
    assert_eq!(recover_interrupted_copies(path)?, 0);
    assert_eq!(disk::read(untracked.join("untracked"))?, b"original");
    Ok(())
}

#[test]
fn lost_drive_errors_defer_cleanup_even_if_a_stat_still_succeeds() -> crate::CoreResult<()> {
    use rustix::io::Errno;
    let Some(volume) = std::env::var_os("AMPLEFILE_TEST_SECOND_VOLUME") else {
        return Ok(());
    };
    let state = tempfile::tempdir()?;
    let target = tempfile::tempdir_in(volume)?;
    for code in [
        Errno::IO,
        Errno::BADF,
        Errno::NOTDIR,
        Errno::NOENT,
        Errno::NOSPC,
    ] {
        let mut stage = Stage::for_copy(&root_dir(target.path())?)?;
        let path = target.path().join(&stage.name);
        let error = stage
            .copy_and_sync::<()>(Some((state.path(), target.path())), |_, _, witness| {
                let witness = witness.expect("witness on separate APFS volume");
                let mut file = File::create_new(path.join("partial"))?;
                witness.writing(&file);
                file.write_all(b"unfinished")?;
                Err(code.into())
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::Error::from(code).kind());
        drop(stage);
        if code == Errno::NOSPC {
            assert!(!path.exists());
            assert_eq!(recover_interrupted_copies(state.path())?, 0);
        } else {
            assert_eq!(disk::read(path.join("partial"))?, b"unfinished");
            assert_eq!(recover_interrupted_copies(state.path())?, 1);
            assert!(!path.exists());
        }
    }
    Ok(())
}

#[test]
fn failed_note_keeps_the_original_error_and_warns_without_private_paths() -> crate::CoreResult<()> {
    use rustix::io::Errno;
    use std::error::Error;

    let Some(volume) = std::env::var_os("AMPLEFILE_TEST_SECOND_VOLUME") else {
        return Ok(());
    };
    let state = tempfile::tempdir()?;
    let target = tempfile::tempdir_in(volume)?;
    // A broken state path prevents writing any new recovery notes.
    let marker = state.path().join(STORE);
    disk::write(&marker, b"keep")?;
    let mut stage = Stage::for_copy(&root_dir(target.path())?)?;
    let path = target.path().join(&stage.name);
    let error = stage
        .copy_and_sync::<()>(Some((state.path(), target.path())), |_, _, witness| {
            let witness = witness.expect("witness on separate APFS volume");
            let mut file = File::create_new(path.join("part"))?;
            witness.writing(&file);
            file.write_all(b"partial")?;
            Err(Errno::IO.into())
        })
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("source and destination drives"),
        "{message}"
    );
    assert!(message.contains("cleanup record"), "{message}");
    for private in [state.path(), target.path(), Path::new(&stage.name)] {
        assert!(!message.contains(private.to_str().unwrap()), "{message}");
    }
    assert_eq!(error.kind(), io::Error::from(Errno::IO).kind());
    let mut cause: &dyn Error = &error;
    while let Some(next) = cause.source() {
        cause = next;
    }
    assert_eq!(
        cause
            .downcast_ref::<io::Error>()
            .and_then(io::Error::raw_os_error),
        Some(Errno::IO.raw_os_error())
    );
    drop(stage);
    assert_eq!(disk::read(&marker)?, b"keep");
    assert_eq!(disk::read(path.join("part"))?, b"partial");
    Ok(())
}

#[test]
fn an_inaccessible_stage_records_the_failure_but_keeps_a_renamed_copy() -> crate::CoreResult<()> {
    use rustix::io::Errno;
    let Some(volume) = std::env::var_os("AMPLEFILE_TEST_SECOND_VOLUME") else {
        return Ok(());
    };
    let state = tempfile::tempdir()?;
    let target = tempfile::tempdir_in(volume)?;
    let mut stage = Stage::for_copy(&root_dir(target.path())?)?;
    let path = target.path().join(&stage.name);
    let aside = target.path().join("aside");
    let error = stage
        .copy_and_sync::<()>(Some((state.path(), target.path())), |_, _, witness| {
            let witness = witness.expect("witness on separate APFS volume");
            let mut file = File::create_new(path.join("partial"))?;
            witness.writing(&file);
            file.write_all(b"interrupted")?;
            disk::rename(&path, &aside)?;
            Err(Errno::IO.into())
        })
        .unwrap_err();
    assert!(error.to_string().contains("source and destination drives"));
    assert_eq!(disk::read_dir(state.path().join(STORE))?.count(), 1);
    drop(stage);
    disk::rename(aside, &path)?;
    assert_eq!(recover_interrupted_copies(state.path())?, 0);
    assert_eq!(disk::read(path.join("partial"))?, b"interrupted");
    assert_eq!(disk::read_dir(state.path().join(STORE))?.count(), 1);
    Ok(())
}

#[test]
fn a_new_copy_can_reclaim_an_earlier_batch_on_a_second_apfs_volume() -> crate::CoreResult<()> {
    let Some(volume) = std::env::var_os("AMPLEFILE_TEST_SECOND_VOLUME") else {
        return Ok(());
    };
    let home = tempfile::tempdir()?;
    let disk = tempfile::tempdir_in(volume)?;
    let source = home.path().join("original");
    let state = home.path().join("profile");
    disk::create_dir(&source)?;
    disk::create_dir(&state)?;
    disk::write(source.join("first"), b"original")?;
    disk::write(source.join("Cafe\u{301} – 夕方.txt"), b"other")?;
    symlink("first", source.join("reference"))?;
    let input = root_dir(home.path())?;
    let parent = root_dir(disk.path())?;
    assert!(!same_mount(&parent, &input)?);
    let mut stage = Stage::for_copy(&parent)?;
    let path = disk.path().join(&stage.name);
    let watch = Watch::start(&state, disk.path(), &mut stage)?
        .expect("the disposable APFS volume must support private staging");
    let stats = FileSync::batch(&stage.dir, |sync| {
        let policy = CopyPolicy {
            witness: Some(&watch.witness),
            sync,
            source_owner: None,
            allow_top_link: false,
            preserve_whole_tree: false,
            preserve_attributes: false,
            destination: crate::portable::directory_identity(&parent)?,
            progress: None,
        };
        copy_tree(&policy, &input, c"original", &stage.dir, c"item", 0)
    })?;
    assert_eq!(stats.files, 2);
    assert_eq!(watch.witness.entries.borrow().len(), 4);
    assert_eq!(watch.witness.writing.get(), None);
    assert!(
        File::open(path.join("item/first"))?
            .get_xattr(MARKER)?
            .is_none()
    );
    // Simulate the instant between the last file sync and publication.
    watch.record(&stage, SystemTime::now())?;
    stage.preserve = true;
    drop(stage);
    assert!(path.exists());
    let mut next = Stage::for_copy(&parent)?;
    next.copy_and_sync(Some((&state, disk.path())), |_, _, witness| {
        assert!(witness.is_some());
        assert!(!path.exists());
        Ok(())
    })?;
    assert!(next.copy_lock.is_none(), "a finished batch needs no lock");
    assert_eq!(disk::read(source.join("first"))?, b"original");
    assert_eq!(disk::read_dir(state.join(STORE))?.count(), 0);
    Ok(())
}
