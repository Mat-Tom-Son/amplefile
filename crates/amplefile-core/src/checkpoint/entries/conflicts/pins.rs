//! Descriptor-relative identity checks and bounded directory reads.

use super::super::*;
use crate::portable::directory_identity as dir_pin;
use std::ffi::CString;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Pin {
    pub(super) device: u64,
    pub(super) inode: u64,
    pub(super) mode: rustix::fs::RawMode,
    pub(super) len: i64,
    pub(super) mtime: i64,
    pub(super) mtime_ns: i64,
    pub(super) ctime: i64,
    pub(super) ctime_ns: i64,
}
impl Pin {
    pub(super) fn get(dir: &OwnedFd, name: &CStr) -> crate::CoreResult<Self> {
        Ok(Self::from(&fs::statat(
            dir,
            name,
            AtFlags::SYMLINK_NOFOLLOW,
        )?))
    }
    pub(super) fn from(s: &fs::Stat) -> Self {
        Self {
            device: crate::portable::device(s),
            inode: s.st_ino,
            mode: s.st_mode,
            len: s.st_size,
            mtime: s.st_mtime,
            mtime_ns: s.st_mtime_nsec as i64,
            ctime: s.st_ctime,
            ctime_ns: s.st_ctime_nsec as i64,
        }
    }
    pub(super) fn kind(self) -> &'static str {
        match DiskType::from_raw_mode(self.mode) {
            DiskType::Directory => "folder",
            DiskType::RegularFile => "file",
            DiskType::Symlink => "link",
            _ => "other",
        }
    }
    pub(super) fn same(self, other: Self) -> bool {
        (self.device, self.inode) == (other.device, other.inode)
    }
    pub(super) fn same_entry(self, dir: &OwnedFd, name: &CStr) -> crate::CoreResult<()> {
        if Self::get(dir, name)? != self {
            return Err(invalid("A selected item changed. Review the transfer again.").into());
        }
        Ok(())
    }
}
pub(super) fn names(dir: &OwnedFd) -> crate::CoreResult<Vec<String>> {
    bounded_names(dir, 200_000)
}
pub(super) fn bounded_names(dir: &OwnedFd, limit: usize) -> crate::CoreResult<Vec<String>> {
    let mut out = Vec::new();
    for e in fs::Dir::read_from(dir)? {
        let e = e?;
        let n = e.file_name().to_str().map_err(io::Error::other)?;
        if !matches!(n, "." | "..") {
            if out.len() >= limit {
                return Err(invalid("Too many entries to count in this folder.").into());
            }
            out.push(n.into());
        }
    }
    out.sort();
    Ok(out)
}
pub(super) fn name(s: &str) -> crate::CoreResult<CString> {
    CString::new(s)
        .map_err(io::Error::other)
        .map_err(Into::into)
}
pub(super) fn directory(parent: &OwnedFd, n: &CStr) -> crate::CoreResult<OwnedFd> {
    let d = real_child(parent, n)?;
    if !crate::portable::same_mount(parent, &d)? {
        return Err(invalid("A mounted subtree cannot be merged or replaced.").into());
    }
    Ok(d)
}
pub(super) fn check_dir(dir: &OwnedFd, expected: (u64, u64)) -> crate::CoreResult<()> {
    if dir_pin(dir)? != expected {
        return Err(invalid("The transfer's parent folder changed.").into());
    }
    Ok(())
}
pub(super) fn child_pin(dir: &OwnedFd, n: &CStr) -> crate::CoreResult<Option<Pin>> {
    optional(Pin::get(dir, n))
}
