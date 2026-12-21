#![cfg(target_os = "macos")]

use amplefile_core::{
    Registry, SearchOptions, entry_visible, list_folder, measure_folder_size, read_folder_entry,
    resolve_content_path, search_standard_folder,
};
use std::{ffi::OsStr, fs, io, os::unix::fs::symlink, path::Path};

#[test]
fn data_volume_is_never_a_second_folder_tree() {
    let parent = Path::new("/System/Volumes");
    for hidden in [false, true] {
        assert!(!entry_visible(parent, OsStr::new("Data"), hidden));
        assert!(!entry_visible(
            Path::new("/sYsTeM/vOlUmEs"),
            OsStr::new("dAtA"),
            hidden
        ));
        assert!(entry_visible(parent, OsStr::new("Data Archive"), hidden));
        assert!(entry_visible(
            Path::new("/Volumes"),
            OsStr::new("Data"),
            hidden
        ));
    }
    assert!(resolve_content_path(&parent.join("Data")).is_err());
}

#[test]
fn mac_data_volume_alias_uses_one_identity_and_one_set_of_entry_paths() -> io::Result<()> {
    let fixture = tempfile::tempdir_in("/private/tmp")?;
    let state = fixture.path().join("state");
    let root = fixture.path().join("Reports");
    let alias = Path::new("/System/Volumes/Data").join(root.strip_prefix("/").unwrap());
    fs::create_dir(&root)?;
    let report = root.join("Report.txt");
    fs::write(&report, "testing")?;
    let via_alias = alias.join("Report.txt");
    assert_eq!(resolve_content_path(&alias)?, root);
    assert_eq!(resolve_content_path(&via_alias)?, report);
    assert_eq!(list_folder(&alias, false)?[0].path, report);
    assert_eq!(read_folder_entry(&via_alias, false)?.unwrap().path, report);
    assert_eq!(measure_folder_size(&alias)?.files, 1);
    let page = search_standard_folder(&state, &alias, "Report", &SearchOptions::default())?;
    assert_eq!(page.names[0].path, "Report.txt");

    let link = root.join("Link");
    symlink("Report.txt", &link)?;
    let item = read_folder_entry(&alias.join("Link"), false)?.unwrap();
    assert_eq!(item.path, link);
    assert_eq!(item.kind, amplefile_core::EntryKind::Symlink);
    let connected = Registry::connect(&state, &alias)?;
    assert_eq!(connected.root, root);
    let registry = Registry::load(&state)?;
    assert_eq!(registry.context(&alias).unwrap().id, connected.id);
    assert_eq!(registry.context(&root).unwrap().id, connected.id);
    assert!(resolve_content_path(&alias.join(".amplefile")).is_err());
    Ok(())
}
