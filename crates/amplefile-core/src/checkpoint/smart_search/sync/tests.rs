//! Refresh coverage for committed snapshots, cancellation and recovery.

use super::files::CONTENT_SLICE;
use super::*;
use std::cell::Cell;

fn rollback_index() -> io::Result<(tempfile::TempDir, PathBuf, ConnectedFolder, Connection)> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("folder");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    std::fs::write(root.join("notes.txt"), "A cobalt archive.")?;
    set_smart_search_enabled(&state, &folder, true)?;
    refresh_smart_search(&state, &folder)?;
    let legacy = Connection::open(
        state
            .join("state/connected-folders")
            .join(state_key(&root))
            .join("index/index.sqlite"),
    )
    .map_err(sql)?;
    let journal: String = legacy
        .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
        .map_err(sql)?;
    assert_eq!(journal, "delete");
    Ok((fixture, state, folder, legacy))
}

#[test]
fn a_legacy_reader_defers_wal_migration_until_the_next_pass() -> io::Result<()> {
    let (_fixture, state, folder, legacy) = rollback_index()?;
    let snapshot = legacy.unchecked_transaction().map_err(sql)?;
    assert_eq!(
        count(&snapshot, "SELECT count(*) FROM files").map_err(sql)?,
        1
    );
    std::fs::write(folder.root.join("new.txt"), "The alpine crossing.")?;

    let (status, retry) = refresh_watching(&state, &folder, &mut |_| {}, &|| false)?;
    assert!(retry);
    assert_eq!(status.files, Some(1));
    assert!(status.progress.is_none());
    assert_eq!(smart_search(&state, &folder, "cobalt", 5)?.hits.len(), 1);
    drop(snapshot);
    let file = legacy.path().expect("on-disk index").to_owned();
    drop(legacy);

    let (status, retry) = refresh_watching(&state, &folder, &mut |_| {}, &|| false)?;
    assert!(!retry);
    assert_eq!(status.files, Some(2));
    let reopened = Connection::open(file).map_err(sql)?;
    let journal: String = reopened
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .map_err(sql)?;
    assert_eq!(journal, "wal");
    assert_eq!(smart_search(&state, &folder, "alpine", 5)?.hits.len(), 1);
    Ok(())
}

#[test]
fn a_locked_index_is_busy_in_status_and_ranked_search() -> io::Result<()> {
    let (_fixture, state, folder, legacy) = rollback_index()?;
    legacy.execute_batch("BEGIN EXCLUSIVE").map_err(sql)?;
    let status = smart_search_status(&state, &folder);
    let ranked = smart_search(&state, &folder, "cobalt", 5);
    let is_busy = |error: &crate::CoreError| {
        error.kind() == io::ErrorKind::WouldBlock
            && error.to_string() == "Smart Search is busy. Try again."
    };
    assert!(
        status.as_ref().is_err_and(is_busy) && ranked.as_ref().is_err_and(is_busy),
        "status: {status:?}; ranked: {ranked:?}"
    );

    let everywhere = smart_search_everywhere(&state, "cobalt", &Default::default())?;
    assert!(everywhere.not_indexed.is_empty());
    assert_eq!(everywhere.failed.len(), 1);
    assert_eq!(everywhere.failed[0]["id"], folder.id);

    legacy.execute_batch("ROLLBACK").map_err(sql)?;
    assert_eq!(smart_search_status(&state, &folder)?.files, Some(1));
    assert_eq!(smart_search(&state, &folder, "cobalt", 5)?.hits.len(), 1);
    Ok(())
}

#[test]
fn a_legacy_index_migrates_to_wal_and_readers_keep_their_snapshot() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("folder");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;
    let note = root.join("notes.txt");
    std::fs::write(&note, "The first revision describes a cobalt archive.")?;
    refresh_smart_search(&state, &folder)?;
    let index = state
        .join("state/connected-folders")
        .join(state_key(&root))
        .join("index");
    let file = index.join("index.sqlite");
    {
        let legacy = Connection::open(&file).map_err(sql)?;
        let mode: String = legacy
            .query_row("PRAGMA journal_mode=DELETE", [], |row| row.get(0))
            .map_err(sql)?;
        assert_eq!(mode, "delete");
    }
    refresh_smart_search(&state, &folder)?;
    let scope = Scope::new(&state, &folder, false)?;
    let writer = open_db(&scope, &state, true)?.expect("writer");
    let journal: String = writer
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .map_err(sql)?;
    assert_eq!(journal, "wal");
    for (pragma, want) in [
        ("synchronous", 1),
        ("wal_autocheckpoint", 128),
        ("busy_timeout", 25),
    ] {
        let value: i64 = writer
            .pragma_query_value(None, pragma, |row| row.get(0))
            .map_err(sql)?;
        assert_eq!(value, want, "{pragma}");
    }
    drop(writer);
    assert!(!index.join("index.sqlite-wal").exists());
    assert!(!index.join("index.sqlite-shm").exists());

    // Reset must wait for even a read-only WAL snapshot before unlinking it.
    let (ready, erased) = std::thread::scope(|threads| -> io::Result<_> {
        let reader = open_db(&scope, &state, false)?.expect("reader");
        let snapshot = reader.unchecked_transaction().map_err(sql)?;
        let contents = |db: &Connection| -> io::Result<String> {
            db.query_row(
                "SELECT identity FROM files WHERE path='notes.txt'",
                [],
                |row| row.get(0),
            )
            .map_err(sql)
        };
        let old = contents(&snapshot)?;
        std::fs::write(&note, "The new revision describes the alpine crossing.")?;
        refresh_smart_search(&state, &folder)?;
        assert_eq!(contents(&snapshot)?, old);
        assert_eq!(smart_search(&state, &folder, "alpine", 5)?.hits.len(), 1);
        assert!(index.join("index.sqlite-wal").exists());

        let reset = threads.spawn(|| set_smart_search_master(&state, false));
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        let marker = state.join("search-index-off");
        while !marker.exists() && !reset.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let ready = marker.exists() && !reset.is_finished() && file.exists();
        drop(snapshot);
        drop(reader);
        Ok((ready, !reset.join().expect("reset thread")?))
    })?;
    assert!(ready && erased);
    assert!(!index.exists());
    assert!(set_smart_search_master(&state, true)?);
    refresh_smart_search(&state, &folder)?;
    assert_eq!(smart_search(&state, &folder, "alpine", 5)?.hits.len(), 1);
    drop(scope);
    assert!(!crate::unregister_folder(&state, &folder)?);
    assert!(!index.exists());
    Ok(())
}

#[test]
fn file_scan_uses_private_scratch_and_cleans_up_after_cancellation() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("profile");
    let root = fixture.path().join("folder");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    std::fs::write(root.join("notes.txt"), "The charcoal drawing.")?;
    set_smart_search_enabled(&state, &folder, true)?;
    let scope = Scope::new(&state, &folder, true)?;
    let index = state
        .join("state/connected-folders")
        .join(state_key(&root))
        .join("index");
    let mut writer = open_db(&scope, &state, true)?.expect("writer");
    let temp: i64 = writer
        .query_row("PRAGMA temp_store", [], |row| row.get(0))
        .map_err(sql)?;
    assert_eq!(temp, 2);
    writer.attach_file_scan()?;
    assert!(index.join(SCAN_DB).is_file());
    let journal: String = writer
        .query_row("PRAGMA scan.journal_mode", [], |row| row.get(0))
        .map_err(sql)?;
    assert_eq!(journal, "off");
    let synchronous: i64 = writer
        .query_row("PRAGMA scan.synchronous", [], |row| row.get(0))
        .map_err(sql)?;
    assert_eq!(synchronous, 0);
    drop(writer);
    assert!(!index.join(SCAN_DB).exists());

    drop(scope);
    std::fs::write(index.join(SCAN_DB), "scratch left by a stopped process")?;
    let walking = Cell::new(false);
    let stop = || walking.get();
    let mut monitor = |_: &Path| {
        assert!(index.join(SCAN_DB).is_file());
        walking.set(true);
    };
    let error = refresh_watching(&state, &folder, &mut monitor, &stop).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert!(walking.get());
    assert!(!index.join(SCAN_DB).exists());
    refresh_smart_search(&state, &folder)?;
    assert_eq!(smart_search(&state, &folder, "charcoal", 5)?.hits.len(), 1);
    Ok(())
}

#[test]
fn refresh_reports_its_live_phase_separately_from_committed_counts() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("folder");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    std::fs::write(root.join("notes.txt"), "A searchable fixture.")?;
    set_smart_search_enabled(&state, &folder, true)?;

    let mut observed = Vec::new();
    let mut monitor = |path: &Path| {
        let status = smart_search_status(&state, &folder).expect("read live index status");
        assert!(status.indexing_now);
        assert_eq!(status.last_sync_at, None);
        assert!(
            serde_json::to_value(&status)
                .unwrap()
                .get("progress")
                .is_none()
        );
        if path == root.join(".amplefile") {
            assert_eq!(status.files, Some(1));
        }
        observed.push((path.to_owned(), status.progress.unwrap().phase));
    };
    let (finished, _) = refresh_watching(&state, &folder, &mut monitor, &|| false)?;

    assert_eq!(
        observed,
        [
            (root.clone(), IndexPhase::Checking),
            (root.join(".amplefile"), IndexPhase::ReadingChats),
        ]
    );
    assert_eq!(finished.files, Some(1));
    assert!(finished.last_sync_at.is_some());
    assert!(!finished.indexing_now);
    assert!(finished.progress.is_none());
    Ok(())
}

#[test]
fn a_child_waiting_to_exec_does_not_keep_the_finished_refresh_active() -> io::Result<()> {
    use std::{
        net::Shutdown,
        os::unix::{net::UnixStream, process::CommandExt},
        process::Command,
    };

    struct ReleaseChild(UnixStream);
    impl Drop for ReleaseChild {
        fn drop(&mut self) {
            let _ = self.0.shutdown(Shutdown::Both);
        }
    }

    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("folder");
    std::fs::create_dir(&root)?;
    std::fs::write(root.join("notes.txt"), "A searchable fixture.")?;
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;

    let (observer, child) = UnixStream::pair()?;
    observer.set_read_timeout(Some(Duration::from_secs(60)))?;
    std::thread::scope(|threads| -> io::Result<()> {
        let mut release = ReleaseChild(observer);
        let mut child = Some(child);
        let mut process = None;
        let mut monitor = |_: &Path| {
            if let Some(child) = child.take() {
                process = Some(threads.spawn(move || {
                    let mut command = Command::new("/bin/sh");
                    command.args(["-c", ":"]);
                    // SAFETY: only async-signal-safe I/O runs between fork and exec.
                    unsafe {
                        command.pre_exec(move || {
                            rustix::io::retry_on_intr(|| rustix::io::write(&child, &[1]))?;
                            rustix::io::retry_on_intr(|| rustix::io::read(&child, &mut [0]))?;
                            Ok(())
                        });
                    }
                    command.status()
                }));
                release
                    .0
                    .read_exact(&mut [0])
                    .expect("child reached pre-exec");
            }
        };
        let (finished, _) = refresh_watching(&state, &folder, &mut monitor, &|| false)?;
        let independently_observed = smart_search_status(&state, &folder)?;
        drop(release);
        assert!(
            process
                .expect("child started")
                .join()
                .expect("child joined")?
                .success()
        );
        assert!(
            !finished.indexing_now,
            "the returned refresh status is still active"
        );
        assert!(!independently_observed.indexing_now);
        Ok(())
    })
}

#[test]
fn a_file_replaced_after_enumeration_waits_for_the_next_index_pass() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("profile");
    let root = fixture.path().join("Project");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;
    let note = root.join("notes.txt");
    std::fs::write(&note, "before enumeration")?;
    std::fs::write(root.join("stable.txt"), "amber gannet")?;
    let changed = Cell::new(false);
    let replace = || {
        if !changed.get() {
            let status = smart_search_status(&state, &folder).expect("read index progress");
            if let Some(progress) = status.progress
                && progress.phase == IndexPhase::ReadingFiles
            {
                assert_eq!(progress.total, Some(2));
                assert_eq!(progress.done, 0);
                assert_eq!(
                    smart_search(&state, &folder, "gannet", 8)
                        .expect("recall during refresh")
                        .coverage["running"],
                    true,
                );
                std::fs::write(&note, "after enumeration").expect("replace queued file");
                changed.set(true);
            }
        }
        false
    };
    refresh_watching(&state, &folder, &mut |_| {}, &replace)?;
    assert!(changed.get());
    assert_eq!(smart_search(&state, &folder, "gannet", 8)?.hits.len(), 1);
    assert!(
        smart_search(&state, &folder, "enumeration", 8)?
            .hits
            .is_empty()
    );

    refresh_smart_search(&state, &folder)?;
    let found = smart_search(&state, &folder, "enumeration", 8)?;
    assert_eq!(found.hits.len(), 1);
    assert!(found.hits[0].excerpt.contains("after enumeration"));
    Ok(())
}

#[test]
fn a_content_key_collision_preserves_existing_chunks_and_other_files() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("folder");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;
    std::fs::write(root.join("original.txt"), "Cobalt archive")?;
    refresh_smart_search(&state, &folder)?;

    let scope = Scope::new(&state, &folder, true)?;
    let db = open_db(&scope, &state, true)?.expect("index database");
    // Construct a retained key from a different reader/file type. Keep
    // its live file and full-text references as an older index would.
    let conflicting = b"Amber collision";
    let key = format!("{:x}:text", Sha256::digest(conflicting));
    db.execute("UPDATE contents SET sha256=?, kind='document'", [&key])
        .map_err(sql)?;
    db.execute("UPDATE chunks SET sha256=?", [&key])
        .map_err(sql)?;
    db.execute("UPDATE files SET sha256=?", [&key])
        .map_err(sql)?;
    std::fs::write(root.join("collision.txt"), conflicting)?;
    std::fs::write(root.join("healthy.txt"), "Cerulean horizon")?;

    for _ in 0..2 {
        let refreshed = refresh_smart_search(&state, &folder)?;
        assert_eq!(refreshed.files, Some(2));
        let row = db
            .query_row(
                "SELECT status, reason, sha256 FROM files WHERE path='collision.txt'",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .map_err(sql)?;
        assert_eq!(
            row,
            ("unreadable".into(), "content-key-collision".into(), None)
        );
        assert_eq!(
            smart_search(&state, &folder, "cobalt", 10)?.hits[0]
                .path
                .as_deref(),
            Some("original.txt")
        );
        assert_eq!(
            smart_search(&state, &folder, "cerulean", 10)?.hits[0]
                .path
                .as_deref(),
            Some("healthy.txt")
        );
        assert!(smart_search(&state, &folder, "amber", 10)?.hits.is_empty());
    }
    Ok(())
}

#[test]
fn agent_background_updates_wait_for_first_recall() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path();
    let file = state.join("state/amplefile-agent/index/index.sqlite");
    let add = |id: &str, text: &str| {
        crate::append_agent_chat_message(
            state,
            "Research",
            &crate::ChatMessage::turn(id.into(), "user", text.into(), 1_700_000_000_000),
        )
    };
    add("before", "Bluebells in spring")?;
    refresh_agent_watching(state, &mut |_| {}, &|| false)?;
    assert!(!file.exists());

    set_smart_search_master(state, false)?;
    assert!(
        smart_search_agent_chats(state, "bluebells", 10, None)?
            .hits
            .is_empty()
    );
    assert!(!file.exists());
    set_smart_search_master(state, true)?;
    assert!(!file.exists());

    assert_eq!(
        smart_search_agent_chats(state, "bluebells", 10, None)?
            .hits
            .len(),
        1
    );
    assert!(file.exists());
    add("after", "Snowdrops in winter")?;
    refresh_agent_watching(state, &mut |_| {}, &|| false)?;
    let scope = agent_index_scope(state, false)?.expect("Agent Chat scope");
    assert_eq!(status(&scope, state)?.chat_messages, Some(2));
    Ok(())
}

#[test]
fn long_file_chunks_survive_a_root_change_without_publishing_the_file() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("profile");
    let root = fixture.path().join("Project");
    let moved = fixture.path().join("Detached");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;
    let count_chunks = CONTENT_SLICE + 15;
    let section = "telescope ".repeat(400);
    std::fs::write(root.join("long.txt"), section.repeat(count_chunks))?;

    let scope = Scope::new(&state, &folder, true)?;
    let db = open_db(&scope, &state, true)?.expect("index database");
    let swap = || {
        if !moved.exists() && count(&db, "SELECT count(*) FROM chunks").unwrap() == CONTENT_SLICE {
            std::fs::rename(&root, &moved).unwrap();
            std::fs::create_dir(&root).unwrap();
        }
        false
    };
    let error = refresh_watching(&state, &folder, &mut |_| {}, &swap).unwrap_err();
    assert_eq!(
        error.to_string(),
        "The Connected Folder changed during this operation."
    );
    assert_eq!(
        count(&db, "SELECT count(*) FROM chunks").map_err(sql)?,
        CONTENT_SLICE
    );
    assert_eq!(
        count(&db, "SELECT count(*) FROM files WHERE status='pending'").map_err(sql)?,
        1
    );
    assert_eq!(
        count(&db, "SELECT count(*) FROM files WHERE status='indexed'").map_err(sql)?,
        0
    );
    assert_eq!(count(&db, "SELECT count(*) FROM contents").map_err(sql)?, 0);

    std::fs::remove_dir(&root)?;
    std::fs::rename(moved, &root)?;
    let finished = refresh_smart_search(&state, &folder)?;
    assert_eq!(finished.files, Some(1));
    assert_eq!(finished.chunks, Some(count_chunks));
    assert!(
        !smart_search(&state, &folder, "telescope", 2)?
            .hits
            .is_empty()
    );
    Ok(())
}

#[test]
fn stopped_first_refresh_keeps_committed_content_and_resumes() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("profile");
    let root = temp.path().join("Project");
    std::fs::create_dir(&root)?;
    let folder = Registry::connect(&state, &root)?;
    set_smart_search_enabled(&state, &folder, true)?;
    for n in 0..(CONTENT_SLICE + 55) {
        std::fs::write(root.join(format!("note-{n}.txt")), format!("parakeet {n}"))?;
    }
    let checks = Cell::new(0usize);
    let cancel = || {
        let count = checks.get() + 1;
        checks.set(count);
        count.is_multiple_of(20)
            && smart_search_status(&state, &folder).is_ok_and(|status| {
                status.files.is_some_and(|files| files >= CONTENT_SLICE) && status.indexing_now
            })
    };
    let result = refresh_watching(&state, &folder, &mut |_| {}, &cancel);
    assert!(matches!(result, Err(error) if error.kind() == io::ErrorKind::Interrupted));
    let partial = smart_search_status(&state, &folder)?;
    assert!((CONTENT_SLICE..CONTENT_SLICE + 55).contains(&partial.files.unwrap()));
    assert_eq!(partial.last_sync_at, None);
    let scope = Scope::new(&state, &folder, false)?;
    let db = open_db(&scope, &state, false)?.expect("committed index");
    let saved: (String, String) = db
        .query_row(
            "SELECT path,indexed_at FROM files WHERE indexed_at IS NOT NULL ORDER BY path LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(sql)?;
    drop(db);
    drop(scope);
    std::thread::sleep(Duration::from_millis(10));
    let finished = refresh_smart_search(&state, &folder)?;
    assert_eq!(finished.files, Some(CONTENT_SLICE + 55));
    assert_eq!(finished.pending, Some(0));
    assert_ne!(finished.last_sync_at.as_deref(), Some(saved.1.as_str()));
    let scope = Scope::new(&state, &folder, false)?;
    let db = open_db(&scope, &state, false)?.expect("completed index");
    let indexed_at: String = db
        .query_row(
            "SELECT indexed_at FROM files WHERE path=?",
            [&saved.0],
            |row| row.get(0),
        )
        .map_err(sql)?;
    assert_eq!(indexed_at, saved.1);
    Ok(())
}
