use super::*;
use crate::{
    Registry, disconnect_linked_folder, list_recently_deleted, recover_folder_edits,
    restore_checkpoint, restore_recently_deleted, save_checkpoint,
};
use std::{env, fs as disk, path::PathBuf, process::Command};

const ORIGINAL: &[u8] = b"the original\x00\xff contents";

#[test]
fn interrupted_full_restore_preserves_originals_through_disconnect() {
    let fixture =
        crate::test_volumes::directory(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"))
            .unwrap();
    for (before_disconnect, cross_volume, blocked_archive) in [
        (true, false, false),
        (false, false, false),
        (true, true, false),
        (false, false, true),
    ] {
        let run = tempfile::tempdir_in(fixture.path()).unwrap();
        let other_volume = cross_volume.then(|| {
            crate::test_volumes::directory(
                env::var_os("AMPLEFILE_TEST_SECOND_VOLUME").unwrap_or_else(|| "/dev/shm".into()),
            )
            .unwrap()
        });
        let content = other_volume.as_ref().map_or(run.path(), |dir| dir.path());
        let state = run.path().join("state");
        let root = content.join("linked");
        disk::create_dir(&state).unwrap();
        disk::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        disk::write(root.join("restore.txt"), b"checkpoint version").unwrap();
        let folder = Registry::connect(&state, &root).unwrap();
        let cp = save_checkpoint(&state, &folder, Some("Before edit")).unwrap();
        disk::write(root.join("restore.txt"), ORIGINAL).unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "checkpoint::restore_recovery::tests::crash_during_restore",
            ])
            .env(FIXTURE, &state)
            .env(
                "AMPLEFILE_RESTORE_CRASH_CHECKPOINT",
                cp.checkpoint.checkpoint_id,
            )
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(93));
        assert!(!root.join("restore.txt").exists());
        let stage_parent = if cross_volume {
            root.clone()
        } else {
            state
                .join("state/connected-folders")
                .join(state_key(&root))
                .join("history/restore-staging")
        };
        let stage = disk::read_dir(&stage_parent)
            .unwrap()
            .map(|entry| entry.unwrap())
            .find(|entry| is_stage(entry.file_name().to_str().unwrap()))
            .unwrap()
            .path();
        assert_eq!(disk::read(stage.join("withdrawn-0")).unwrap(), ORIGINAL);
        disk::write(root.join("restore.txt"), b"new occupant").unwrap();
        if before_disconnect {
            recover_folder_edits(&state).unwrap();
            assert_eq!(list_recently_deleted(&state).unwrap().entries.len(), 1);
        }
        if blocked_archive {
            let store = state.join("recently-deleted");
            disk::write(&store, b"archive unavailable").unwrap();
            assert!(crate::unregister_folder(&state, &folder).unwrap());
            let bucket = state.join("state/connected-folders");
            let claimed = disk::read_dir(bucket)
                .unwrap()
                .map(|entry| entry.unwrap())
                .find(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".space-removal_")
                })
                .unwrap();
            let original = claimed
                .path()
                .join("history/restore-staging")
                .join(stage.file_name().unwrap())
                .join("withdrawn-0");
            assert_eq!(disk::read(original).unwrap(), ORIGINAL);
            disk::remove_file(store).unwrap();
            recover_folder_edits(&state).unwrap();
        } else {
            disconnect_linked_folder(&state, &folder).unwrap();
        }
        assert!(!stage.exists());
        assert!(Registry::load(&state).unwrap().folders().is_empty());
        let listing = list_recently_deleted(&state).unwrap();
        assert!(listing.damaged.is_empty());
        assert_eq!(listing.entries.len(), 1);
        let entry = &listing.entries[0];
        assert_eq!(entry["reason"], "history.restore.interrupted");
        assert!(
            entry["note"]
                .as_str()
                .unwrap()
                .contains("interrupted History restore")
        );
        assert_eq!(entry["restorable"], "blocked");
        let reconnected = Registry::connect(&state, &root).unwrap();
        assert_eq!(reconnected.id, folder.id);
        let restored = restore_recently_deleted(&state, entry["id"].as_str().unwrap()).unwrap();
        let recovered = root.join(restored.restored["path"].as_str().unwrap());
        assert_eq!(disk::read(recovered.join("withdrawn-0")).unwrap(), ORIGINAL);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(
                &disk::read(recovered.join("withdrawn-0.json")).unwrap()
            )
            .unwrap()["originalPath"],
            "restore.txt"
        );
        assert_eq!(
            disk::read(root.join("restore.txt")).unwrap(),
            b"new occupant"
        );
    }
}

#[test]
fn crash_during_restore() {
    let Some(state) = env::var_os(FIXTURE).map(PathBuf::from) else {
        return;
    };
    let registry = Registry::load(&state).unwrap();
    let cp = env::var("AMPLEFILE_RESTORE_CRASH_CHECKPOINT").unwrap();
    restore_checkpoint(&state, &registry.folders()[0], &cp).unwrap();
    panic!("The restore did not reach the withdrawal fault.");
}
