//! Private records outlive a process that exits after making a claim. A
//! name alone, even an empty one, is never evidence of ownership.
use crate::portable::*;
use rustix::fs::{self, AtFlags, FileType, FlockOperation, StatxFlags};
use serde::{Deserialize, Serialize};
use std::{
    ffi::{CStr, CString, OsStr},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Component, Path},
};

const DIRECTORY: &str = "native-rename-claims";

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Proof {
    device: (u32, u32),
    inode: u64,
    mode: u16,
    links: u32,
    size: u64,
    changed: (i64, u32),
    modified: (i64, u32),
    created: Option<(i64, u32)>,
}

impl Proof {
    pub(super) fn read(dir: &OwnedFd, name: &CStr, flags: AtFlags) -> crate::CoreResult<Self> {
        let required = StatxFlags::TYPE
            | StatxFlags::MODE
            | StatxFlags::NLINK
            | StatxFlags::INO
            | StatxFlags::SIZE
            | StatxFlags::MTIME
            | StatxFlags::CTIME;
        // Force network clients to revalidate rather than comparing cached
        // timestamps against another client's edits.
        let stat = fs::statx(
            dir,
            name,
            flags | AtFlags::STATX_FORCE_SYNC,
            required | StatxFlags::BTIME,
        )?;
        let available = StatxFlags::from_bits_retain(stat.stx_mask);
        if !available.contains(required) {
            return Err(invalid("The filesystem cannot verify the rename placeholder.").into());
        }
        Ok(Self {
            device: (stat.stx_dev_major, stat.stx_dev_minor),
            inode: stat.stx_ino,
            mode: stat.stx_mode,
            links: stat.stx_nlink,
            size: stat.stx_size,
            changed: (stat.stx_ctime.tv_sec, stat.stx_ctime.tv_nsec),
            modified: (stat.stx_mtime.tv_sec, stat.stx_mtime.tv_nsec),
            created: available
                .contains(StatxFlags::BTIME)
                .then_some((stat.stx_btime.tv_sec, stat.stx_btime.tv_nsec)),
        })
    }

    pub(super) fn matches(&self, dir: &OwnedFd, name: &CStr) -> crate::CoreResult<bool> {
        Ok(
            optional(Self::read(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(Into::into))?
                .as_ref()
                == Some(self),
        )
    }

    pub(super) fn remove_if_empty(&self, dir: &OwnedFd, name: &CStr) -> crate::CoreResult<()> {
        let flags = match FileType::from_raw_mode(self.mode.into()) {
            FileType::Directory => AtFlags::REMOVEDIR,
            FileType::RegularFile if self.size == 0 && self.links == 1 => AtFlags::empty(),
            _ => return Ok(()),
        };
        if self.matches(dir, name)? {
            fs::unlinkat(dir, name, flags)?;
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    parent_path: Vec<u8>,
    parent_identity: (u64, u64),
    name: Vec<u8>,
    claim: Proof,
}

pub(super) struct Log {
    store: OwnedFd,
    id: String,
    parent_path: Vec<u8>,
    parent_identity: (u64, u64),
}

impl Log {
    pub(super) fn open(state: &Path, destination: &OwnedFd) -> crate::CoreResult<Self> {
        let store = ensure_dir_at(&root_dir_no_link(state)?, DIRECTORY)?;
        fs::flock(&store, FlockOperation::LockExclusive)?;
        let parent = std::fs::read_link(format!("/proc/self/fd/{}", destination.as_raw_fd()))?;
        let parent_identity = directory_identity(destination)?;
        if !parent.is_absolute()
            || directory_identity(&root_dir_no_link(&parent)?)? != parent_identity
        {
            return Err(invalid("The destination folder changed while claiming its name.").into());
        }
        Ok(Self {
            store,
            id: format!("{}.json", uuid::Uuid::new_v4()),
            parent_path: parent.as_os_str().as_bytes().to_vec(),
            parent_identity,
        })
    }

    pub(super) fn record(
        &self,
        dst: &OwnedFd,
        name: &CStr,
        proof: &Proof,
    ) -> crate::CoreResult<()> {
        atomic_json(
            &self.store,
            &self.id,
            &Record {
                parent_path: self.parent_path.clone(),
                parent_identity: self.parent_identity,
                name: name.to_bytes().to_vec(),
                claim: *proof,
            },
            false,
        )?;
        fs::fsync(dst)?;
        Ok(())
    }

    pub(super) fn finish(&self, dst: &OwnedFd) -> crate::CoreResult<()> {
        fs::fsync(dst)?;
        remove_record(&self.store, &self.id)
    }
}

fn remove_record(store: &OwnedFd, id: &str) -> crate::CoreResult<()> {
    match fs::unlinkat(store, id, AtFlags::empty()) {
        Ok(()) => Ok(fs::fsync(store)?),
        Err(rustix::io::Errno::NOENT) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn recover_one(store: &OwnedFd, id: &str) -> crate::CoreResult<()> {
    let record: Record = json_at(store, id, 128 * 1024)?;
    let parent = Path::new(OsStr::from_bytes(&record.parent_path));
    let name = Path::new(OsStr::from_bytes(&record.name));
    if !parent.is_absolute()
        || name.file_name() != Some(name.as_os_str())
        || !matches!(name.components().next(), Some(Component::Normal(_)))
    {
        return Err(invalid("Invalid rename claim path.").into());
    }
    let dir = root_dir_no_link(parent)?;
    if directory_identity(&dir)? != record.parent_identity {
        return Err(invalid("The rename claim's destination folder changed.").into());
    }
    let leaf = CString::new(record.name)?;
    record.claim.remove_if_empty(&dir, &leaf)?;
    fs::fsync(&dir)?;
    remove_record(store, id)
}

pub(super) fn recover(state: &Path) -> crate::CoreResult<()> {
    let Some(store) = optional(child_dir(&root_dir_no_link(state)?, DIRECTORY))? else {
        return Ok(());
    };
    fs::flock(&store, FlockOperation::LockExclusive)?;
    for name in filenames(&store)? {
        if name
            .strip_suffix(".json")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
            && let Err(error) = recover_one(&store, &name)
        {
            eprintln!("AmpleFile could not examine a rename placeholder: {error}");
        }
    }
    Ok(())
}
