//! On APFS the decoder can page in a private snapshot on demand. Never map
//! the original descriptor, even when it was opened read-only.
use super::PdfData;
use memmap2::Mmap;
use rustix::fs::{AtFlags, CloneFlags, Mode, OFlags, fclonefileat, openat, unlinkat};
use std::{
    fs::{File, Metadata, Permissions},
    io,
    os::{
        macos::fs::MetadataExt as _,
        unix::fs::{MetadataExt, PermissionsExt},
    },
    process::Command,
    sync::Arc,
};
use tempfile::TempDir;

// Small, frequently opened thumbnails cost less to read directly. Avoid
// making temporary directories for them.
const CLONE_AT: u64 = 4 << 20;

pub(super) fn prepare(command: &mut Command, length: u64) -> Option<TempDir> {
    if length < CLONE_AT {
        return None;
    }
    let scratch = private_directory().ok()?;
    command.env("TMPDIR", scratch.path());
    Some(scratch)
}

fn private_directory() -> io::Result<TempDir> {
    tempfile::Builder::new()
        .permissions(Permissions::from_mode(0o700))
        .tempdir()
}

pub(super) fn try_clone(source: &File, before: &Metadata) -> Option<PdfData> {
    // Cloning copies BSD flags too. In particular an immutable or append-only
    // clone might not be removable. Other volumes can refuse cloning entirely.
    if before.len() < CLONE_AT || before.st_flags() != 0 {
        return None;
    }
    let scratch = private_directory().ok()?;
    let dir = File::open(scratch.path()).ok()?;
    let map = anonymous_clone(source, &dir, before).ok()?;
    Some(Arc::new(map).into())
}

fn anonymous_clone(source: &File, dir: &File, before: &Metadata) -> io::Result<Mmap> {
    const NAME: &str = "snapshot";
    fclonefileat(source, dir, NAME, CloneFlags::NOOWNERCOPY)?;
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let opened = openat(dir, NAME, flags, Mode::empty());
    unlinkat(dir, NAME, AtFlags::empty())?;
    let file = File::from(opened?);
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.nlink() != 0
        || metadata.len() != before.len()
        || metadata.dev() != before.dev()
        || metadata.ino() == before.ino()
    {
        return Err(io::Error::other("Could not isolate the PDF snapshot."));
    }
    // SAFETY: This is a separate copy-on-write inode created exclusively in
    // a fresh private directory. Its only descriptor is read-only and there
    // are no remaining links. Editing or removing the source cannot change
    // these pages. The mapping owns their lifetime after this file closes.
    unsafe { Mmap::map(&file) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{Seek, Write},
    };

    #[test]
    fn the_clone_has_no_name_and_survives_edits_and_truncation() -> io::Result<()> {
        let root = private_directory()?;
        let dir = File::open(root.path())?;
        let mut source = tempfile::NamedTempFile::new()?;
        source.write_all(b"original")?;
        source.as_file().set_len(CLONE_AT)?;
        let before = source.as_file().metadata()?;
        let map = anonymous_clone(source.as_file(), &dir, &before)?;
        assert_eq!(fs::read_dir(root.path())?.count(), 0);
        assert_eq!(source.stream_position()?, 8);
        source.rewind()?;
        source.write_all(b"changed!")?;
        source.as_file().set_len(0)?;
        assert_eq!(&map[..8], b"original");
        assert_eq!(map.len(), CLONE_AT as usize);
        assert_eq!(map[map.len() - 1], 0);
        Ok(())
    }

    #[test]
    fn another_volume_falls_back_to_a_stable_bounded_read() -> io::Result<()> {
        let Some(volume) = std::env::var_os("AMPLEFILE_TEST_SECOND_VOLUME") else {
            return Ok(());
        };
        let mut source = tempfile::NamedTempFile::new_in(volume)?;
        source.write_all(b"other volume")?;
        source.as_file().set_len(CLONE_AT)?;
        let file = source.as_file();
        assert!(try_clone(file, &file.metadata()?).is_none());
        let data = super::super::read_pdf(file)?;
        file.set_len(0)?;
        assert_eq!(data.as_ref().len(), CLONE_AT as usize);
        assert!(data.as_ref().starts_with(b"other volume"));
        assert_eq!(source.stream_position()?, 12);
        Ok(())
    }

    #[test]
    fn cloning_cannot_replace_an_existing_file_or_link() -> io::Result<()> {
        let root = private_directory()?;
        let dir = File::open(root.path())?;
        let source = tempfile::NamedTempFile::new()?;
        source.as_file().set_len(CLONE_AT)?;
        let existing = root.path().join("snapshot");
        std::os::unix::fs::symlink(source.path(), &existing)?;
        assert!(anonymous_clone(source.as_file(), &dir, &source.as_file().metadata()?).is_err());
        assert_eq!(fs::read_link(existing)?, source.path());
        assert_eq!(source.as_file().metadata()?.len(), CLONE_AT);
        Ok(())
    }
}
