use amplefile_core::{
    Registry, create_managed_folder, delete_managed_folder, list_checkpoints,
    list_recently_deleted, restore_managed_folder, save_checkpoint,
};
use std::{env, fs, io, os::unix::fs::MetadataExt, path::Path, process::Command};

#[path = "support/volumes.rs"]
mod volumes;

#[test]
fn managed_content_moves_between_volumes_with_its_identity_and_history() -> io::Result<()> {
    let marker = "AMPLEFILE_TEST_CROSS_VOLUME_STATE";
    if let Some(state) = env::var_os(marker) {
        let state = Path::new(&state);
        let folder = create_managed_folder(state, "Studio")?;
        assert_ne!(
            fs::metadata(state)?.dev(),
            fs::metadata(&folder.root)?.dev()
        );
        let file = folder.root.join("score");
        fs::write(&file, b"original score\n")?;
        std::os::unix::fs::symlink("score", folder.root.join("alias"))?;
        xattr::set(&file, "user.amplefile-test", b"record")?;
        let checkpoint = save_checkpoint(state, &folder, Some("Original score"))?;
        let result = delete_managed_folder(state, &folder, "cross-volume-fixture")?;
        let id = result["recentlyDeleted"]["entryId"].as_str().unwrap();
        assert!(!folder.root.exists());
        assert_eq!(
            list_recently_deleted(state)?.entries[0]["connectedFolderId"],
            folder.id
        );
        assert!(Registry::load(state)?.select(&folder.id).is_err());

        restore_managed_folder(state, id)?;
        let registry = Registry::load(state)?;
        let restored = registry.select(&folder.id)?;
        assert_eq!(folder.root, restored.root);
        assert_eq!(fs::read(&file)?, b"original score\n");
        assert_eq!(
            fs::read_link(folder.root.join("alias"))?,
            Path::new("score")
        );
        assert_eq!(
            xattr::get(&file, "user.amplefile-test")?.as_deref(),
            Some(b"record".as_slice())
        );
        assert!(list_recently_deleted(state)?.entries.is_empty());
        assert!(
            list_checkpoints(state, &folder.root)?
                .iter()
                .any(|c| c.checkpoint_id == checkpoint.checkpoint.checkpoint_id)
        );
        return Ok(());
    }

    let executable = env::current_exe()?;
    let test_output = executable
        .parent()
        .ok_or_else(|| io::Error::other("Missing Cargo test output directory."))?;
    let state = volumes::directory(test_output)?;
    let second = env::var_os("AMPLEFILE_TEST_SECOND_VOLUME");
    #[cfg(target_os = "linux")]
    let second = second.or_else(|| Some("/dev/shm".into()));
    let Some(second) = second else {
        return Ok(());
    };
    let storage = volumes::directory(second)?;
    if fs::metadata(storage.path())?.dev() == fs::metadata(state.path())?.dev() {
        return Err(io::Error::other(
            "Set AMPLEFILE_TEST_SECOND_VOLUME to a writable second filesystem.",
        ));
    }
    let status = Command::new(executable)
        .args([
            "--exact",
            "managed_content_moves_between_volumes_with_its_identity_and_history",
        ])
        .env(marker, state.path())
        .env("AMPLEFILE_CONTENT_DIR", storage.path())
        .status()?;
    assert!(status.success());
    Ok(())
}
