use super::*;
use crate::{
    Registry, create_managed_folder, list_recently_deleted, rename_connected_folder,
    unregister_folder,
};
use std::{env, fs as disk, os::unix::fs::MetadataExt, process::Command};

const FIXTURE: &str = "AMPLEFILE_MANAGED_FAULT_FIXTURE";

fn child(name: &str) -> Option<(PathBuf, PathBuf)> {
    if let Some(root) = env::var_os(FIXTURE).map(PathBuf::from) {
        return Some((root.join("state"), root.join("linked")));
    }
    let root =
        crate::test_volumes::directory(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"))
            .unwrap();
    let second = env::var_os("AMPLEFILE_TEST_SECOND_VOLUME").unwrap_or_else(|| "/dev/shm".into());
    let content = crate::test_volumes::directory(second)
        .expect("set AMPLEFILE_TEST_SECOND_VOLUME to writable scratch on a second filesystem");
    assert_ne!(
        disk::metadata(root.path()).unwrap().dev(),
        disk::metadata(content.path()).unwrap().dev()
    );
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("managed_recovery::tests::{name}"),
            "--nocapture",
        ])
        .env(FIXTURE, root.path())
        .env("AMPLEFILE_CONTENT_DIR", content.path())
        .status()
        .unwrap();
    assert!(status.success());
    None
}

fn registry_usable(state: &Path, linked: &Path) {
    disk::create_dir_all(linked).unwrap();
    let folder = Registry::connect(state, linked).unwrap();
    assert!(!state.join(INTENT).exists());
    let renamed = rename_connected_folder(state, &folder, "Registry still works").unwrap();
    assert!(!unregister_folder(state, &renamed).unwrap());
}

fn scenario(name: &str, fault_at: Step, restore: bool) {
    let Some((state, linked)) = child(name) else {
        return;
    };
    disk::create_dir(&state).unwrap();
    let folder = create_managed_folder(&state, "Studio").unwrap();
    disk::write(folder.root.join("!first"), b"!first").unwrap();
    disk::write(folder.root.join("second"), b"second").unwrap();

    let prior = restore.then(|| {
        let result = delete_managed_folder(&state, &folder, "fixture").unwrap();
        result["recentlyDeleted"]["entryId"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    let original = prior.as_ref().map_or_else(
        || folder.root.clone(),
        |id| {
            state
                .join("recently-deleted/entries")
                .join(id)
                .join("payload")
                .join(folder.root.file_name().unwrap())
        },
    );
    let changed = original.join("new file");
    let mut fired = false;
    FAULT.with_borrow_mut(|hook| {
        *hook = Some(Box::new(move |step| {
            if step != fault_at || fired {
                return Ok(());
            }
            fired = true;
            match step {
                Step::BeforePublish | Step::BeforeClaim => disk::write(&changed, b"late bytes"),
                Step::Published | Step::Discarded | Step::CopyPrepared | Step::VerifiedRelease => {
                    Err(io::Error::other("injected interruption"))
                }
            }
        }))
    });
    let result = match &prior {
        Some(id) => restore_managed_folder(&state, id),
        None => delete_managed_folder(&state, &folder, "fixture"),
    };
    FAULT.with_borrow_mut(|hook| *hook = None);

    assert_eq!(
        result.is_err(),
        matches!(fault_at, Step::BeforePublish | Step::Published)
    );
    if fault_at == Step::Published {
        crate::recover_folder_edits(&state).unwrap();
    }
    registry_usable(&state, &linked);
    let rows = list_recently_deleted(&state).unwrap().entries;
    if fault_at == Step::BeforePublish {
        assert_eq!(
            disk::read(original.join("new file")).unwrap(),
            b"late bytes"
        );
        assert_eq!(rows.len(), usize::from(restore));
        assert_eq!(
            Registry::load(&state).unwrap().select(&folder.id).is_ok(),
            !restore
        );
        return;
    }
    if matches!(fault_at, Step::BeforeClaim | Step::Discarded) {
        let receipt = result.unwrap();
        assert_eq!(receipt["retainedOriginal"], json!(&original));
        let partial = fault_at == Step::Discarded;
        let status = if partial {
            "The original was partly removed."
        } else {
            "Original material remains"
        };
        assert_eq!(receipt["partlyRemoved"], json!(partial));
        assert!(receipt["note"].as_str().unwrap().contains(status));
        assert!(rows[0]["note"].as_str().unwrap().contains(status));
        assert!(
            !original
                .parent()
                .unwrap()
                .read_dir()
                .unwrap()
                .flatten()
                .any(|e| e
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".amplefile-trash-"))
        );
        if fault_at == Step::BeforeClaim {
            assert_eq!(
                disk::read(original.join("new file")).unwrap(),
                b"late bytes"
            );
        } else {
            assert!(
                ["!first", "second"]
                    .iter()
                    .any(|name| !original.join(name).exists())
            );
            assert!(
                ["!first", "second"]
                    .iter()
                    .any(|name| original.join(name).exists())
            );
        }
    } else {
        assert!(!original.exists());
    }
    let registry = Registry::load(&state).unwrap();
    if restore {
        assert_eq!(registry.select(&folder.id).unwrap().root, folder.root);
        assert_eq!(disk::read(folder.root.join("second")).unwrap(), b"second");
    } else {
        assert!(registry.select(&folder.id).is_err());
        let archived = state
            .join("recently-deleted/entries")
            .join(rows[0]["id"].as_str().unwrap())
            .join("payload")
            .join(folder.root.file_name().unwrap());
        assert_eq!(disk::read(archived.join("!first")).unwrap(), b"!first");
        assert_eq!(disk::read(archived.join("second")).unwrap(), b"second");
    }
}

macro_rules! both_directions {
    ($step:ident, $delete:ident, $restore:ident) => {
        #[test]
        fn $delete() {
            scenario(stringify!($delete), Step::$step, false);
        }
        #[test]
        fn $restore() {
            scenario(stringify!($restore), Step::$step, true);
        }
    };
}
both_directions!(
    BeforePublish,
    delete_refuses_changed_source,
    restore_refuses_changed_archive
);
both_directions!(
    BeforeClaim,
    delete_exposes_changed_original,
    restore_preserves_changed_archive
);
both_directions!(
    Published,
    delete_finishes_after_publication,
    restore_finishes_after_publication
);
both_directions!(
    Discarded,
    delete_exposes_partial_original,
    restore_keeps_partial_archive
);

#[test]
fn crash_during_release_reports_partly_removed_after_restart() {
    const CRASH: &str = "AMPLEFILE_CRASH_MANAGED_RELEASE";
    let Some((state, linked)) = child("crash_during_release_reports_partly_removed_after_restart")
    else {
        return;
    };
    if env::var_os(CRASH).is_some() {
        let registry = Registry::load(&state).unwrap();
        let folder = registry.select("Studio").unwrap();
        FAULT.with_borrow_mut(|hook| {
            *hook = Some(Box::new(|step| {
                if step == Step::Discarded {
                    std::process::exit(42);
                }
                Ok(())
            }));
        });
        delete_managed_folder(&state, folder, "fixture").unwrap();
        panic!("the process did not crash during source removal");
    }
    disk::create_dir(&state).unwrap();
    let folder = create_managed_folder(&state, "Studio").unwrap();
    disk::write(folder.root.join("!first"), b"first").unwrap();
    disk::write(folder.root.join("second"), b"second").unwrap();
    let status = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "managed_recovery::tests::crash_during_release_reports_partly_removed_after_restart",
        ])
        .env(CRASH, "1")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(42));
    assert!(state.join(INTENT).exists());
    assert!(!folder.root.exists());
    crate::recover_folder_edits(&state).unwrap();
    registry_usable(&state, &linked);

    let records = list_recently_deleted(&state).unwrap().entries;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["partlyRemoved"], true);
    assert!(
        records[0]["note"]
            .as_str()
            .unwrap()
            .contains("partly removed")
    );
    assert!(!folder.root.join("!first").exists());
    assert_eq!(disk::read(folder.root.join("second")).unwrap(), b"second");
    let restored = restore_managed_folder(&state, records[0]["id"].as_str().unwrap()).unwrap();
    let restored = Path::new(restored["connectedFolderRoot"].as_str().unwrap());
    assert_eq!(disk::read(restored.join("!first")).unwrap(), b"first");
    assert_eq!(disk::read(restored.join("second")).unwrap(), b"second");
}

#[test]
fn published_deletion_and_its_history_recover_after_repeated_failures() {
    let Some((state, _)) =
        child("published_deletion_and_its_history_recover_after_repeated_failures")
    else {
        return;
    };
    disk::create_dir(&state).unwrap();
    let folder = create_managed_folder(&state, "Studio").unwrap();
    disk::write(folder.root.join("document"), b"original bytes").unwrap();
    let history = state
        .join("state/connected-folders")
        .join(state_key(&folder.root));
    disk::create_dir_all(&history).unwrap();
    disk::write(history.join("fixture"), b"history state").unwrap();

    let state_for_fault = state.clone();
    FAULT.with_borrow_mut(|hook| {
        *hook = Some(Box::new(move |step| {
            if step == Step::Published {
                let entry = disk::read_dir(state_for_fault.join("recently-deleted/entries"))?
                    .next()
                    .expect("a published payload has an entry")?
                    .path();
                disk::create_dir(entry.join("state"))?;
                disk::write(entry.join("state/occupant"), b"keep this")?;
            }
            Ok(())
        }));
    });
    let result = delete_managed_folder(&state, &folder, "fixture");
    FAULT.with_borrow_mut(|hook| *hook = None);
    assert!(result.is_err());
    assert!(!folder.root.exists());

    let listing = list_recently_deleted(&state).unwrap();
    assert_eq!(listing.entries.len(), 1);
    let row = &listing.entries[0];
    let id = row["id"].as_str().unwrap();
    assert_eq!(row["restorable"], "blocked");
    assert_eq!(row["managedTransferRetry"], true);
    assert!(row["note"].as_str().unwrap().contains("needs recovery"));
    crate::recover_folder_edits(&state).unwrap();
    assert!(retry_managed_folder_transfer(&state, id, &folder.id).is_err());

    let manifest = state
        .join("recently-deleted/entries")
        .join(id)
        .join("manifest.json");
    let held_manifest = disk::read(&manifest).unwrap();
    disk::remove_file(&manifest).unwrap();
    let listing = list_recently_deleted(&state).unwrap();
    assert_eq!(listing.entries[0]["id"], id);
    assert_eq!(listing.entries[0]["managedTransferRetry"], true);
    disk::write(&manifest, held_manifest).unwrap();
    let occupied = state
        .join("recently-deleted/entries")
        .join(id)
        .join("state");
    assert_eq!(disk::read(occupied.join("occupant")).unwrap(), b"keep this");
    assert_eq!(
        disk::read(history.join("fixture")).unwrap(),
        b"history state"
    );
    disk::rename(&occupied, state.join("preserved-occupant")).unwrap();

    registry_usable(&state, &state.with_file_name("unrelated-linked"));
    assert!(history.join("fixture").is_file());
    assert_eq!(
        list_recently_deleted(&state).unwrap().entries[0]["managedTransferRetry"],
        true
    );
    retry_managed_folder_transfer(&state, id, &folder.id).unwrap();
    let listing = list_recently_deleted(&state).unwrap();
    assert_eq!(listing.entries[0]["restorable"], "in-place");
    assert!(listing.entries[0]["held"].is_null());
    assert_eq!(listing.entries[0]["id"], id);
    let restored = restore_managed_folder(&state, id).unwrap();
    assert_eq!(restored["connectedFolder"]["id"], folder.id);
    assert_eq!(
        disk::read(folder.root.join("document")).unwrap(),
        b"original bytes"
    );
    assert_eq!(
        disk::read(history.join("fixture")).unwrap(),
        b"history state"
    );
    assert_eq!(
        disk::read(state.join("preserved-occupant/occupant")).unwrap(),
        b"keep this"
    );
}

#[test]
fn published_restore_can_retry_when_the_archived_copy_is_already_gone() {
    let Some((state, _)) =
        child("published_restore_can_retry_when_the_archived_copy_is_already_gone")
    else {
        return;
    };
    disk::create_dir(&state).unwrap();
    let folder = create_managed_folder(&state, "Studio").unwrap();
    disk::write(folder.root.join("document"), b"original bytes").unwrap();
    let history = state
        .join("state/connected-folders")
        .join(state_key(&folder.root));
    disk::create_dir_all(&history).unwrap();
    disk::write(history.join("fixture"), b"history state").unwrap();
    let deletion = delete_managed_folder(&state, &folder, "fixture").unwrap();
    let id = deletion["recentlyDeleted"]["entryId"].as_str().unwrap();
    let blocked_history = history.clone();
    FAULT.with_borrow_mut(|hook| {
        *hook = Some(Box::new(move |step| {
            if step == Step::Published {
                disk::create_dir(&blocked_history)?;
            }
            Ok(())
        }));
    });
    let result = restore_managed_folder(&state, id);
    FAULT.with_borrow_mut(|hook| *hook = None);
    assert!(result.is_err());
    assert_eq!(
        disk::read(folder.root.join("document")).unwrap(),
        b"original bytes"
    );
    let listing = list_recently_deleted(&state).unwrap();
    assert_eq!(listing.entries.len(), 1);
    assert!(listing.damaged.is_empty());
    assert_eq!(listing.entries[0]["managedTransferRetry"], true);
    assert!(
        listing.entries[0]["note"]
            .as_str()
            .unwrap()
            .contains("restore needs recovery")
    );
    disk::remove_dir(&history).unwrap();
    retry_managed_folder_transfer(&state, id, &folder.id).unwrap();
    assert!(list_recently_deleted(&state).unwrap().entries.is_empty());
    assert_eq!(
        disk::read(history.join("fixture")).unwrap(),
        b"history state"
    );
    assert!(Registry::load(&state).unwrap().select(&folder.id).is_ok());
}

#[test]
fn release_verifies_without_application_locks_and_rechecks_the_published_copy() {
    let Some((state, _)) =
        child("release_verifies_without_application_locks_and_rechecks_the_published_copy")
    else {
        return;
    };
    disk::create_dir(&state).unwrap();
    let folder = create_managed_folder(&state, "Studio").unwrap();
    disk::write(folder.root.join("document"), b"original").unwrap();
    let state_for_fault = state.clone();
    let name = folder.root.file_name().unwrap().to_owned();
    FAULT.with_borrow_mut(|hook| {
        *hook = Some(Box::new(move |step| {
            if step != Step::VerifiedRelease {
                return Ok(());
            }
            let registry = root_dir_no_link(&state_for_fault)?;
            fs::flock(&registry, FlockOperation::NonBlockingLockExclusive)
                .expect("tree verification held the registry lock");
            let deleted = child_dir(&registry, "recently-deleted")?;
            fs::flock(&deleted, FlockOperation::NonBlockingLockExclusive)
                .expect("tree verification held the Recently Deleted lock");
            drop(deleted);
            drop(registry);
            create_managed_folder(&state_for_fault, "Created During Verification")?;
            let listing = list_recently_deleted(&state_for_fault)?;
            assert_eq!(listing.entries[0]["restorable"], "blocked");
            assert!(!listing.entries[0]["held"].is_null());
            let id = listing.entries[0]["id"].as_str().unwrap();
            let copy = state_for_fault
                .join("recently-deleted/entries")
                .join(id)
                .join("payload")
                .join(&name)
                .join("document");
            disk::write(copy, b"later edit to the published copy")
        }));
    });
    let result = delete_managed_folder(&state, &folder, "fixture").unwrap();
    FAULT.with_borrow_mut(|hook| *hook = None);
    assert_eq!(result["retainedOriginal"], json!(folder.root));
    assert_eq!(result["partlyRemoved"], false);
    assert_eq!(
        disk::read(folder.root.join("document")).unwrap(),
        b"original"
    );
    assert!(
        Registry::load(&state)
            .unwrap()
            .select("Created During Verification")
            .is_ok()
    );
    let id = result["recentlyDeleted"]["entryId"].as_str().unwrap();
    let restored = restore_managed_folder(&state, id).unwrap();
    let root = Path::new(restored["connectedFolderRoot"].as_str().unwrap());
    assert_eq!(
        disk::read(root.join("document")).unwrap(),
        b"later edit to the published copy"
    );
}

#[test]
fn release_preserves_a_later_file_if_either_verified_inode_is_replaced() {
    let Some((state, _)) =
        child("release_preserves_a_later_file_if_either_verified_inode_is_replaced")
    else {
        return;
    };
    disk::create_dir(&state).unwrap();
    for (title, change_copy) in [("Source Edit", false), ("Copy Edit", true)] {
        let folder = create_managed_folder(&state, title).unwrap();
        disk::write(folder.root.join("!first"), b"first").unwrap();
        disk::write(folder.root.join("second"), b"second").unwrap();
        let state_for_fault = state.clone();
        let root = folder.root.clone();
        let mut fired = false;
        FAULT.with_borrow_mut(|hook| {
            *hook = Some(Box::new(move |step| {
                if step != Step::Discarded || fired {
                    return Ok(());
                }
                fired = true;
                let change =
                    json_at::<Change>(&root_dir_no_link(&state_for_fault)?, INTENT, 128 * 1024)?;
                let path = if change_copy {
                    state_for_fault
                        .join("recently-deleted/entries")
                        .join(&change.entry)
                        .join("payload")
                        .join(&change.leaf)
                } else {
                    root.parent()
                        .unwrap()
                        .join(format!(".amplefile-{}", change.entry))
                };
                let victim = path.join("second");
                let replacement = path.join("replacement");
                disk::write(&replacement, b"second")?;
                let metadata = disk::metadata(&victim)?;
                disk::set_permissions(&replacement, metadata.permissions())?;
                disk::File::open(&replacement)?
                    .set_times(disk::FileTimes::new().set_modified(metadata.modified()?))?;
                disk::rename(replacement, victim)
            }));
        });
        let result = delete_managed_folder(&state, &folder, "fixture").unwrap();
        FAULT.with_borrow_mut(|hook| *hook = None);
        assert_eq!(result["partlyRemoved"], true, "{title}: {result}");
        assert_eq!(result["retainedOriginal"], json!(folder.root));
        assert_eq!(disk::read(folder.root.join("second")).unwrap(), b"second");
    }
}

#[test]
fn another_managed_transfer_reports_a_busy_message_for_delete_and_restore() {
    let Some((state, _)) =
        child("another_managed_transfer_reports_a_busy_message_for_delete_and_restore")
    else {
        return;
    };
    disk::create_dir(&state).unwrap();
    let archive = create_managed_folder(&state, "Archive").unwrap();
    let deleted = delete_managed_folder(&state, &archive, "fixture").unwrap();
    let id = deleted["recentlyDeleted"]["entryId"].as_str().unwrap();
    let folder = create_managed_folder(&state, "Local Work").unwrap();
    let guard = transfer_lock(&root_dir_no_link(&state).unwrap()).unwrap();
    for error in [
        delete_managed_folder(&state, &folder, "fixture").unwrap_err(),
        restore_managed_folder(&state, id).unwrap_err(),
    ] {
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(
            error
                .to_string()
                .contains("Another Connected Folder transfer")
        );
    }
    assert!(folder.root.exists());
    drop(guard);
    assert_eq!(
        restore_managed_folder(&state, id).unwrap()["connectedFolder"]["id"],
        archive.id
    );
}

fn abandoned_stage(name: &str, restore: bool) {
    let Some((state, linked)) = child(name) else {
        return;
    };
    disk::create_dir(&state).unwrap();
    let folder = create_managed_folder(&state, "Studio").unwrap();
    let bytes = b"the only user file";
    disk::write(folder.root.join("document"), bytes).unwrap();
    let prior = restore.then(|| {
        let result = delete_managed_folder(&state, &folder, "fixture").unwrap();
        result["recentlyDeleted"]["entryId"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    let workspace = if restore {
        folder.root.parent().unwrap().to_owned()
    } else {
        state.join("recently-deleted/incoming")
    };
    let during_copy = state.clone();
    let during_workspace = workspace.clone();
    FAULT.with_borrow_mut(|hook| {
        *hook = Some(Box::new(move |step| {
            if step != Step::CopyPrepared {
                return Ok(());
            }
            let lease = root_dir_no_link(&during_copy)?;
            fs::flock(&lease, FlockOperation::NonBlockingLockExclusive)
                .expect("copy holds the registry lock");
            // A separate mutation can run before publication and must leave the
            // live stage in place. Then fail like a process that never ran Drop.
            drop(lease);
            create_managed_folder(&during_copy, "Created during copy")?;
            assert!(stage_exists(&during_workspace));
            Err(io::Error::other("copy process interrupted"))
        }))
    });
    let failed = match &prior {
        Some(id) => restore_managed_folder(&state, id),
        None => delete_managed_folder(&state, &folder, "fixture"),
    };
    FAULT.with_borrow_mut(|hook| *hook = None);
    assert!(
        failed
            .unwrap_err()
            .to_string()
            .contains("copy process interrupted")
    );
    assert!(!state.join(INTENT).exists());
    assert!(stage_exists(&workspace));
    registry_usable(&state, &linked);
    assert!(stage_exists(&workspace));
    crate::recover_folder_edits(&state).unwrap();
    assert!(!stage_exists(&workspace));
    assert!(
        disk::read_dir(state.join("native-managed-staging"))
            .unwrap()
            .next()
            .is_none()
    );
    let entries = list_recently_deleted(&state).unwrap();
    assert!(entries.damaged.is_empty());
    assert_eq!(entries.entries.len(), usize::from(restore));
    if let Some(id) = prior {
        restore_managed_folder(&state, &id).unwrap();
    }
    assert_eq!(disk::read(folder.root.join("document")).unwrap(), bytes);
}

fn stage_exists(workspace: &Path) -> bool {
    disk::read_dir(workspace).unwrap().flatten().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .starts_with(".amplefile-copy-")
    })
}

#[test]
fn abandoned_delete_stage_is_collected() {
    abandoned_stage("abandoned_delete_stage_is_collected", false);
}

#[test]
fn abandoned_restore_stage_is_collected() {
    abandoned_stage("abandoned_restore_stage_is_collected", true);
}
