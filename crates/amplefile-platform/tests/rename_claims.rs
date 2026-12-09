#![cfg(target_os = "linux")]

#[path = "../../amplefile-core/tests/support/noreplace_mount.rs"]
mod noreplace_mount;

use amplefile_platform::Entry;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{ffi::OsStr, fs, io};

#[test]
fn window_rename_requires_the_shared_crash_record_on_a_fuse_mount() -> io::Result<()> {
    let Some(volume) = noreplace_mount::NoReplaceMount::open()? else {
        return Ok(());
    };
    let root = tempfile::tempdir_in(volume.path())?;
    let profile = tempfile::tempdir()?;
    let source = root.path().join("source");
    let dest = root.path().join("destination");
    fs::write(&source, b"original bytes")?;
    let failed = renameat_with(CWD, &source, CWD, &dest, RenameFlags::NOREPLACE);
    assert!(matches!(
        failed,
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOSYS)
    ));

    let entry = Entry::open(&source)?;
    let records = profile.path().join("native-rename-claims");
    fs::write(&records, b"cannot open this as a crash record directory")?;
    assert!(
        entry
            .move_into(profile.path(), root.path(), OsStr::new("destination"))
            .is_err()
    );
    assert_eq!(fs::read(&source)?, b"original bytes");
    assert!(!dest.exists());
    fs::remove_file(&records)?;

    assert_eq!(
        entry.move_into(profile.path(), root.path(), OsStr::new("destination"))?,
        dest
    );
    assert_eq!(fs::read(&dest)?, b"original bytes");
    assert_eq!(fs::read_dir(records)?.count(), 0);
    Ok(())
}
