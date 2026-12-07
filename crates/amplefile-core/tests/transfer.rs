use amplefile_core::{Registry, move_path};
use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::Path,
};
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
#[cfg(target_os = "linux")]
#[test]
fn cross_device_move_verifies_every_file_link_and_attribute_before_removing_any_source()
-> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let other = tempfile::Builder::new()
        .prefix("amplefile-transfer-")
        .tempdir_in("/dev/shm")?;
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
    assert!(r.original_removed, "{:?}", r.note);
    assert!(!item.exists());
    assert_eq!(fs::read_link(dest.join("link"))?, Path::new("note"));
    assert!(dest.join(".amplefile/portable").is_file());
    assert_eq!(
        xattr::get(dest.join("note"), "user.amplefile-test")?.unwrap(),
        b"kept"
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
