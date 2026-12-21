//! Transfer recovery and cancellation through the public operations.

use super::*;
use serde_json::Value;
use std::fs as disk;

#[test]
fn stop_before_publication_rolls_back_the_staged_move() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let source_dir = temp.path().join("source");
    let target_dir = temp.path().join("target");
    for folder in [&state, &source_dir, &target_dir] {
        disk::create_dir(folder)?;
    }
    let source = source_dir.join("notes");
    let target = target_dir.join("notes");
    disk::write(&source, "incoming")?;
    disk::write(&target, "original")?;

    let receipt = uuid::Uuid::new_v4().to_string();
    let registry = Registry::load(&state)?;
    let review = review_transfer(&state, std::slice::from_ref(&source), &target_dir, true)?;
    let policy = ConflictPolicy {
        apply: Some(ConflictChoice::Replace),
        ..Default::default()
    };
    let (plan, cut) = plan_transfer(&state, &registry, &review, &policy)?;
    let progress = FileOperation::default();
    let mut staged = plan
        .units
        .into_iter()
        .map(|unit| {
            Staged::make(
                &state,
                &registry,
                unit,
                cut,
                &receipt,
                false,
                Some(&progress),
            )
        })
        .collect::<crate::CoreResult<Vec<_>>>()?;
    assert_eq!(staged.len(), 1);
    assert!(!source.exists());
    assert_eq!(disk::read_to_string(&staged[0].path)?, "incoming");
    assert_eq!(disk::read_to_string(&target)?, "original");
    let journals = state.join("native-transfer-recovery");
    let notes = disk::read_dir(&journals)?.collect::<io::Result<Vec<_>>>()?;
    assert_eq!(notes.len(), 1);
    let record: Value = serde_json::from_reader(disk::File::open(notes[0].path())?)?;
    assert_eq!(record["receipt"], receipt);
    assert_eq!(record["source"], json!(&source));
    assert_eq!(record["target"], json!(&target));

    assert!(progress.stop());
    let mut answer = TransferAnswer::default();
    assert!(!publish_staged(
        &state,
        &registry,
        (&receipt, &mut None),
        Some(&progress),
        &mut staged,
        &mut |_, _, _| panic!("a stopped transfer cannot dispose of the original target"),
        &mut answer,
    ));
    drop(staged);
    assert!(answer.partial);
    assert_eq!(
        answer.failed.expect("stop reported")["error"],
        "File operation stopped."
    );
    assert!(answer.written.is_empty() && answer.moves.is_empty());
    assert!(answer.left_in_target.is_empty());
    assert!(progress.status().stopping);
    assert_eq!(disk::read_to_string(source)?, "incoming");
    assert_eq!(disk::read_to_string(target)?, "original");
    assert_eq!(disk::read_dir(target_dir)?.count(), 1);
    assert!(disk::read_dir(journals)?.next().is_none());
    Ok(())
}

#[test]
fn stop_after_the_last_direct_move_preserves_the_answer_and_finishes_the_merge() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let source = temp.path().join("source/Project");
    let destination = temp.path().join("target");
    let target = destination.join("Project");
    for folder in [&state, &source, &target] {
        disk::create_dir_all(folder)?;
    }
    disk::write(source.join("notes"), "incoming")?;
    disk::write(target.join("existing"), "original")?;
    let registry = Registry::load(&state)?;
    let review = review_transfer(&state, std::slice::from_ref(&source), &destination, true)?;
    let policy = ConflictPolicy {
        apply: Some(ConflictChoice::Merge),
        ..Default::default()
    };
    let (plan, cut) = plan_transfer(&state, &registry, &review, &policy)?;
    assert!(cut);
    assert_eq!(plan.units.len(), 1);
    let unit = &plan.units[0];
    assert!(unit.same_mount && unit.existing.is_none());
    let progress = FileOperation::default();
    begin_unit(Some(&progress), 0, &unit.source)?;
    disk::rename(&unit.source, &unit.target)?;
    let arrivals = [Arrival::from_unit(unit, &unit.target, true)];
    let mut answer = TransferAnswer {
        written: vec![unit.target.clone()],
        moves: vec![json!({"from":unit.source,"to":unit.target})],
        ..Default::default()
    };

    assert!(progress.stop());
    finish_direct_move(
        &state,
        &registry,
        &arrivals,
        plan.merged,
        Some(&progress),
        &mut answer,
    );

    assert!(!source.exists());
    assert_eq!(disk::read_to_string(target.join("notes"))?, "incoming");
    assert_eq!(disk::read_to_string(target.join("existing"))?, "original");
    assert_eq!(answer.written, [target.join("notes")]);
    assert_eq!(
        answer.moves,
        [json!({"from":source.join("notes"),"to":target.join("notes")})]
    );
    assert_eq!(answer.merged, [target]);
    assert!(!answer.partial && answer.failed.is_none());
    let status = progress.status();
    assert_eq!(
        (status.stage.as_str(), status.items_done, status.stopping),
        ("finishing", 1, false)
    );
    assert!(!progress.stop());
    Ok(())
}
#[cfg(target_os = "linux")]
#[test]
fn final_directory_sync_reports_a_warning_after_the_rename_landed() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let source = scratch.path().join("before");
    let destination = scratch.path().join("after");
    std::fs::write(&source, b"moved")?;
    std::fs::rename(&source, &destination)?;
    let dir = crate::portable::root_dir(scratch.path())?;
    // An O_PATH descriptor gives the real fsync call an EBADF after
    // placement, without changing the filesystem or invoking a mock.
    let unsyncable = fs::openat(&dir, c".", OFlags::PATH | OFlags::CLOEXEC, Mode::empty())?;
    let mut answer = TransferAnswer {
        written: vec![destination.clone()],
        ..Default::default()
    };
    sync_move((&source, &unsyncable), (&destination, &dir), &mut answer);
    assert_eq!(
        answer.written.as_slice(),
        std::slice::from_ref(&destination)
    );
    assert_eq!(std::fs::read(destination)?, b"moved");
    assert!(!source.exists());
    assert!(answer.failed.is_none());
    assert_eq!(answer.warnings.len(), 1);
    assert_eq!(answer.warnings[0]["path"], json!(source));
    Ok(())
}

#[test]
fn stopping_a_staged_folder_copy_keeps_the_original_and_replacement() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let state = temp.path().join("state");
    let input = temp.path().join("source/Notes");
    let dest = temp.path().join("target");
    let existing = dest.join("Notes");
    for p in [&state, &input, &existing] {
        disk::create_dir_all(p)?;
    }
    for n in 0..32 {
        disk::write(input.join(format!("item-{n}")), [n as u8; 128])?;
    }
    disk::write(existing.join("mine"), b"keep me")?;
    let registry = Registry::load(&state)?;
    let review = review_transfer(&state, std::slice::from_ref(&input), &dest, false)?;
    let policy = ConflictPolicy {
        apply: Some(ConflictChoice::Replace),
        ..Default::default()
    };
    let (plan, cut) = plan_transfer(&state, &registry, &review, &policy)?;
    assert!(!cut);
    let receipt = uuid::Uuid::new_v4().to_string();
    let progress = FileOperation::default();
    let [unit] = plan.units.try_into().ok().expect("one folder copy");
    let mut staged = vec![Staged::make(
        &state,
        &registry,
        unit,
        false,
        &receipt,
        false,
        Some(&progress),
    )?];
    assert_eq!(disk::read_dir(&staged[0].path)?.count(), 32);
    assert!(progress.stop());
    let mut answer = TransferAnswer::default();
    assert!(!publish_staged(
        &state,
        &registry,
        (&receipt, &mut None),
        Some(&progress),
        &mut staged,
        &mut |_, _, _| panic!("a stopped copy cannot replace a folder"),
        &mut answer,
    ));
    drop(staged);
    assert!(answer.failed.is_some() && answer.written.is_empty());
    assert_eq!(disk::read_dir(&dest)?.count(), 1);
    assert_eq!(disk::read_dir(&existing)?.count(), 1);
    assert_eq!(disk::read(existing.join("mine"))?, b"keep me");
    for n in 0..32 {
        assert_eq!(disk::read(input.join(format!("item-{n}")))?, [n as u8; 128]);
    }
    Ok(())
}
