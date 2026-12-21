//! A sidebar row and an eject request use path-specific IDs. Tabs need a
//! separate identity that can survive a rename. Only the volume fingerprint
//! and the mount root travel with a saved tab, never a live device number.
use super::*;
use rustix::fs::{self, Mode, OFlags};
use std::{
    collections::BTreeMap,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::Component,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacMounts {
    ready: bool,
    roots: BTreeMap<PathBuf, Option<MacVolumeBinding>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacVolumeBinding {
    root: PathBuf,
    volume: [u8; 32],
    #[serde(skip)]
    device: Option<String>,
}

impl MacVolumeBinding {
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// A saved Back or Forward path is usable only on its original volume.
    /// The device identifier is a live-session constraint.
    fn still_at(&self, observed: &Self) -> bool {
        self.root == observed.root
            && self.volume == observed.volume
            && (self.device.is_none() || self.device == observed.device)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MacVolumeMatch {
    Here,
    Moved(PathBuf),
    /// Absent, replaced, or the new path cannot be followed safely.
    Gone,
    /// Incomplete or ambiguous inventory. Never redirect on this result.
    Unknown,
    /// The drive was verified, but the original folder is unavailable.
    Unavailable(io::ErrorKind),
}

/// Obtain rows and tab identities in the same diskutil pass.
pub fn mac_drives() -> crate::PlatformResult<(Vec<Drive>, MacMounts)> {
    let mut mounts = MacMounts::default();
    let rows = mac_volumes(Some(&mut mounts))?;
    mounts.ready = true;
    Ok((rows.into_iter().map(|v| v.drive).collect(), mounts))
}

fn fingerprint(uuid: &str) -> Option<[u8; 32]> {
    let hex = uuid.replace('-', "");
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let id = u128::from_str_radix(&hex, 16).ok()?;
    (id != 0).then(|| Sha256::digest(id.to_be_bytes()).into())
}

impl MacMounts {
    pub(super) fn observe(&mut self, path: &Path, identity: Option<(&str, &str)>) {
        let binding = identity.and_then(|(uuid, device)| {
            Some(MacVolumeBinding {
                root: path.to_owned(),
                volume: fingerprint(uuid)?,
                device: Some(device.to_owned()),
            })
        });
        self.roots.insert(path.to_owned(), binding);
    }

    /// Pure inventory lookup for session saves. Never bind to a duplicate UUID.
    pub fn binding(&self, path: &Path) -> Option<MacVolumeBinding> {
        let candidate = self
            .roots
            .values()
            .flatten()
            .find(|m| path.starts_with(&m.root))?;
        suffix(path, candidate.root())?;
        (self.matches(candidate).count() == 1).then(|| candidate.clone())
    }

    fn matches(&self, binding: &MacVolumeBinding) -> impl Iterator<Item = &MacVolumeBinding> {
        let volume = binding.volume;
        self.roots
            .values()
            .flatten()
            .filter(move |m| m.volume == volume)
    }

    fn locate(&self, binding: &MacVolumeBinding) -> Result<&MacVolumeBinding, MacVolumeMatch> {
        use MacVolumeMatch::{Gone, Unknown};
        if !self.ready || matches!(self.roots.get(binding.root()), Some(None)) {
            return Err(Unknown);
        }
        let mut matches = self.matches(binding);
        let current = matches.next().ok_or(Gone)?;
        if matches.next().is_some() {
            return Err(Unknown);
        }
        if binding.device.is_some() && binding.device != current.device {
            return Err(Gone);
        }
        Ok(current)
    }

    /// An inconclusive refresh must not erase navigation history. The
    /// directory itself is checked only when the tab tries to read it.
    pub fn at_original_root(&self, binding: &MacVolumeBinding) -> Option<bool> {
        match self.locate(binding) {
            Ok(current) => Some(binding.still_at(current)),
            Err(MacVolumeMatch::Gone) => Some(false),
            Err(_) => None,
        }
    }

    /// Resolve on a background thread. A live tab requires the same device.
    /// A restored tab can use a new device number for a unique volume.
    pub fn resolve(&self, binding: &MacVolumeBinding, path: &Path) -> MacVolumeMatch {
        self.resolve_with(binding, path, verify)
    }

    fn resolve_with(
        &self,
        binding: &MacVolumeBinding,
        path: &Path,
        check: impl FnOnce(&MacVolumeBinding, &Path) -> Result<bool, io::ErrorKind>,
    ) -> MacVolumeMatch {
        use MacVolumeMatch::*;
        let Some(relative) = suffix(path, binding.root()) else {
            return Gone;
        };
        let current = match self.locate(binding) {
            Ok(mount) => mount,
            Err(outcome) => return outcome,
        };
        let same = current.root == binding.root;
        match check(current, relative) {
            // A directory watcher can run before the volume rename signal.
            // A stale snapshot cannot prove that the drive has gone.
            Ok(false) if same => return Unknown,
            Err(kind) if same => return Unavailable(kind),
            Err(_) | Ok(false) => return Gone,
            Ok(true) => {}
        }
        if same {
            Here
        } else if relative.as_os_str().is_empty() {
            Moved(current.root.clone())
        } else {
            Moved(current.root.join(relative))
        }
    }
}

fn suffix<'a>(path: &'a Path, root: &Path) -> Option<&'a Path> {
    if root.parent() != Some(Path::new("/Volumes")) || root.file_name().is_none() {
        return None;
    }
    let relative = path.strip_prefix(root).ok()?;
    relative
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        .then_some(relative)
}

// Recheck the open mount, including its UUID, in case the same BSD device
// number and name were reused between the inventory and this navigation.
fn verify(mount: &MacVolumeBinding, relative: &Path) -> Result<bool, io::ErrorKind> {
    let Some(dir) = verified_root(mount) else {
        return Ok(false);
    };
    real_descendant(dir, relative)
}

fn verified_root(mount: &MacVolumeBinding) -> Option<OwnedFd> {
    let dir = crate::directory(&mount.root).ok()?;
    let info = fs::fstatfs(&dir).ok()?;
    let device = mount.device.as_deref()?;
    let matches_name = |bytes: &[std::ffi::c_char], name: &[u8]| {
        bytes
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| b as u8)
            .eq(name.iter().copied())
    };
    (matches_name(&info.f_mntonname, mount.root.as_os_str().as_bytes())
        && matches_name(&info.f_mntfromname, format!("/dev/{device}").as_bytes())
        && volume_id(&dir) == Some(mount.volume))
    .then_some(dir)
}

fn real_descendant(mut dir: OwnedFd, relative: &Path) -> Result<bool, io::ErrorKind> {
    let kind = |error: rustix::io::Errno| io::Error::from(error).kind();
    let root = fs::fstat(&dir).map_err(kind)?;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::DIRECTORY;
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Ok(false);
        };
        dir = fs::openat(&dir, name, flags, Mode::empty()).map_err(kind)?;
        if fs::fstat(&dir).map_err(kind)?.st_dev != root.st_dev {
            return Ok(false);
        }
    }
    Ok(true)
}

fn volume_id(dir: &OwnedFd) -> Option<[u8; 32]> {
    use std::ffi::c_void;
    // Darwin <sys/attr.h>. Request only ATTR_VOL_INFO | ATTR_VOL_UUID.
    #[repr(C)]
    struct AttrList {
        count: u16,
        reserved: u16,
        groups: [u32; 5],
    }
    #[repr(C)]
    #[derive(Default)]
    struct Reply {
        length: u32,
        uuid: [u8; 16],
    }
    unsafe extern "C" {
        fn fgetattrlist(
            fd: i32,
            attrs: *mut c_void,
            data: *mut c_void,
            size: usize,
            options: u32,
        ) -> i32;
    }
    let mut attrs = AttrList {
        count: 5,
        reserved: 0,
        groups: [0, 0x8004_0000, 0, 0, 0],
    };
    let mut reply = Reply::default();
    // SAFETY: The open directory outlives this call. Both C-layout buffers
    // remain writable until it returns. The reply holds a length and uuid_t.
    let status = unsafe {
        fgetattrlist(
            dir.as_raw_fd(),
            (&raw mut attrs).cast(),
            (&raw mut reply).cast(),
            size_of::<Reply>(),
            0,
        )
    };
    (status == 0 && reply.length as usize == size_of::<Reply>() && reply.uuid != [0; 16])
        .then(|| Sha256::digest(reply.uuid).into())
}

#[cfg(test)]
mod tests;
