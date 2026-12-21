use crate::portable::{child_dir, invalid, json_at, optional, root_dir};
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    env, fs, io,
    os::{fd::OwnedFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

pub(crate) const REGISTRY: &str = "connected-folder-registry.json";
pub(crate) const MANIFEST: &str = "connected-folder.json";

pub fn state_root() -> crate::CoreResult<PathBuf> {
    for key in ["AMPLEFILE_DESKTOP_STATE_DIR", "AMPLEFILE_STATE_DIR"] {
        if let Some(path) = env::var_os(key).filter(|s| !s.is_empty()) {
            return std::path::absolute(path).map_err(Into::into);
        }
    }
    #[cfg(target_os = "macos")]
    if crate::identity::MAC_PRODUCTION && !in_mac_bundle(&env::current_exe()?) {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::PermissionDenied,
            "Run AmpleFile from its Mac app or set AMPLEFILE_DESKTOP_STATE_DIR to use a separate profile.",
        ));
    }
    #[cfg(target_os = "linux")]
    if crate::identity::RELEASED_LINUX && !installed_release()? {
        return Err(crate::CoreError::with_kind(
            io::ErrorKind::PermissionDenied,
            "Run the installed AmpleFile app, or set AMPLEFILE_DESKTOP_STATE_DIR to use a separate profile.",
        ));
    }
    let home = || {
        env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| invalid("Set an AmpleFile state directory or a home folder."))
    };
    let base = if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else {
        match env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|v| v.is_absolute())
        {
            Some(p) => p,
            None => home()?.join(".config"),
        }
    };
    Ok(base.join(crate::identity::PROFILE))
}

// Keep a production-identity executable in a build directory from opening
// the person's profile. A user may rename the .app in Finder.
#[cfg(target_os = "macos")]
fn in_mac_bundle(executable: &Path) -> bool {
    // macOS can report the path used to launch the CLI, including the
    // Contents/bin or ~/.local/bin symlink. Check the actual program.
    let Ok(executable) = executable.canonicalize() else {
        return false;
    };
    let Some(macos) = executable.parent() else {
        return false;
    };
    let Some(contents) = macos.parent() else {
        return false;
    };
    let Some(app) = contents.parent() else {
        return false;
    };
    app.extension().is_some_and(|s| s == "app")
        && contents.ends_with("Contents")
        && macos.ends_with("MacOS")
        && contents.join("Info.plist").is_file()
        && contents.join("Resources/input-manifest.json").is_file()
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn mac_default_profile_requires_the_assembled_app() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let contents = root.path().join("Renamed.app/Contents");
    fs::create_dir_all(contents.join("Resources"))?;
    fs::create_dir_all(contents.join("MacOS"))?;
    let engine = contents.join("MacOS/amplefile-engine");
    fs::write(&engine, b"")?;
    assert!(!in_mac_bundle(&engine));
    fs::write(contents.join("Info.plist"), b"")?;
    fs::write(contents.join("Resources/input-manifest.json"), b"")?;
    assert!(in_mac_bundle(&engine));
    fs::create_dir(root.path().join("release"))?;
    for path in [
        root.path().join("release/amplefile-engine"),
        contents.join("Resources/amplefile-engine"),
    ] {
        fs::write(&path, b"")?;
        assert!(!in_mac_bundle(&path));
    }
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn mac_default_profile_checks_the_target_of_cli_links() -> io::Result<()> {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir()?;
    let contents = root.path().join("AmpleFile.app/Contents");
    for dir in ["Resources", "MacOS", "bin"] {
        fs::create_dir_all(contents.join(dir))?;
    }
    fs::write(contents.join("Info.plist"), b"")?;
    fs::write(contents.join("Resources/input-manifest.json"), b"")?;
    let binary = contents.join("MacOS/amplefile-cli");
    let bundled = contents.join("bin/amplefile");
    let local = root.path().join(".local/bin/amplefile");
    fs::write(&binary, b"")?;
    fs::create_dir_all(root.path().join(".local/bin"))?;
    symlink("../MacOS/amplefile-cli", &bundled)?;
    symlink(&binary, &local)?;
    assert!(in_mac_bundle(&bundled));
    assert!(in_mac_bundle(&local));

    let outside = root.path().join("amplefile-cli");
    fs::rename(&binary, &outside)?;
    assert!(!in_mac_bundle(&bundled));
    symlink(&outside, &binary)?;
    for path in [&binary, &bundled, &local] {
        assert!(!in_mac_bundle(path));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn installed_release() -> crate::CoreResult<bool> {
    use rustix::fs::{AtFlags, CWD, StatxFlags, statx};
    use std::io::Read;
    let executable = fs::read_link("/proc/self/exe")?;
    let prefix = Path::new(crate::identity::INSTALL_PREFIX);
    if executable.starts_with(prefix) {
        return Ok(true);
    }
    let Some(mount) =
        env::var_os("APPDIR").and_then(|value| PathBuf::from(value).canonicalize().ok())
    else {
        return Ok(false);
    };
    let bundle = mount.join(prefix.strip_prefix("/").map_err(io::Error::other)?);
    // APPDIR and APPIMAGE can also be set by scripts or by extract-and-run.
    // Only the real AppImage FUSE mount can grant access to the default profile.
    let mount_id = |path: &Path| {
        statx(CWD, path, AtFlags::empty(), StatxFlags::MNT_ID)
            .ok()
            .filter(|info| info.stx_mask & StatxFlags::MNT_ID.bits() != 0)
            .map(|info| info.stx_mnt_id)
    };
    if !executable.starts_with(bundle)
        || !rustix::fs::statfs(&mount).is_ok_and(|info| info.f_type == 0x6573_5546)
        || !mount_id(&mount).is_some_and(|id| {
            mount
                .parent()
                .and_then(mount_id)
                .is_some_and(|parent| parent != id)
                && mount_id(&executable) == Some(id)
        })
    {
        return Ok(false);
    }
    let mut header = [0; 11];
    Ok(env::var_os("APPIMAGE").is_some_and(|image| {
        fs::File::open(image)
            .and_then(|mut file| file.read_exact(&mut header))
            .is_ok()
            && header.starts_with(b"\x7fELF")
            && &header[8..] == b"AI\x02"
    }))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FolderIdentity {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.strip_prefix("space-").is_some_and(|v| {
        v.len() == 16
            && v.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}

pub(crate) fn identity_from(mut value: Value) -> crate::CoreResult<FolderIdentity> {
    // The released identity reader only checks the identity and dates. A
    // manifest with an unfamiliar or absent version can still carry them.
    if let Some(fields) = value.as_object_mut()
        && fields
            .get("version")
            .and_then(Value::as_u64)
            .is_none_or(|v| !(1..=u64::from(u32::MAX)).contains(&v))
    {
        fields.insert("version".into(), 1.into());
    }
    let mut id: FolderIdentity = serde_json::from_value(value)?;
    if !valid_id(&id.id)
        || id.name.trim().is_empty()
        || [&id.created_at, &id.updated_at]
            .iter()
            .any(|s| !portable_timestamp(s))
    {
        return Err(invalid("Invalid Connected Folder identity.").into());
    }
    id.name = id
        .name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    Ok(id)
}

fn portable_timestamp(value: &str) -> bool {
    let value = value.trim();
    DateTime::parse_from_rfc3339(value).is_ok()
        || DateTime::parse_from_rfc2822(value).is_ok()
        || NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
        || NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f").is_ok()
        || NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f").is_ok()
}

pub fn read_identity(root: &Path) -> crate::CoreResult<Option<FolderIdentity>> {
    let Some(dir) = optional(child_dir(&root_dir(root)?, ".amplefile"))? else {
        return Ok(None);
    };
    optional(json_at::<Value>(&dir, MANIFEST, 1024 * 1024))?
        .map(identity_from)
        .transpose()
}

#[derive(Deserialize, Serialize, Debug, Clone, Eq, PartialEq)]
#[serde(from = "String", into = "String")]
pub enum FolderStorage {
    Managed,
    Linked,
    Other(String),
}

impl FolderStorage {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Managed => "managed",
            Self::Linked => "linked",
            Self::Other(value) => value,
        }
    }
}

impl From<String> for FolderStorage {
    fn from(storage: String) -> Self {
        match storage.as_str() {
            "managed" => Self::Managed,
            "linked" => Self::Linked,
            _ => Self::Other(storage),
        }
    }
}

impl From<&str> for FolderStorage {
    fn from(storage: &str) -> Self {
        Self::from(storage.to_owned())
    }
}

impl From<FolderStorage> for String {
    fn from(storage: FolderStorage) -> Self {
        match storage {
            FolderStorage::Other(value) => value,
            known => known.as_str().into(),
        }
    }
}

impl PartialEq<&str> for FolderStorage {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FolderLocation {
    pub kind: String,
    pub storage: FolderStorage,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_hint: Option<String>,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedFolder {
    pub id: String,
    pub name: String,
    #[serde(rename = "connectedFolderRoot")]
    pub root: PathBuf,
    pub location: FolderLocation,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) root_binding: Option<Box<RootBinding>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct DirectoryPin {
    device: u64,
    inode: u64,
    filesystem: Option<u64>,
}

impl DirectoryPin {
    pub(crate) fn from_fd(dir: &OwnedFd) -> crate::CoreResult<Self> {
        let metadata = rustix::fs::fstat(dir)?;
        Ok(Self {
            device: crate::portable::device(&metadata),
            inode: metadata.st_ino,
            filesystem: crate::portable::filesystem_id(dir),
        })
    }

    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok().filter(|m| m.is_dir())?;
        Some(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            filesystem: crate::portable::path_filesystem_id(path),
        })
    }

    pub(crate) fn matches(&self, other: &Self) -> bool {
        if self.inode != other.inode {
            return false;
        }
        match (self.filesystem, other.filesystem) {
            (Some(saved), Some(current)) => saved == current,
            _ => self.device == other.device,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct RootBinding {
    physical: PathBuf,
    device: u64,
    inode: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filesystem: Option<u64>,
    #[serde(skip)]
    transient: bool,
}

impl RootBinding {
    pub(crate) fn new(physical: PathBuf, dir: &OwnedFd) -> crate::CoreResult<Self> {
        let pin = DirectoryPin::from_fd(dir)?;
        Ok(Self {
            physical,
            device: pin.device,
            inode: pin.inode,
            filesystem: pin.filesystem,
            transient: false,
        })
    }

    pub(crate) fn read(root: &Path) -> crate::CoreResult<Self> {
        let physical = usual_root(&fs::canonicalize(root)?);
        let dir = crate::portable::root_dir_no_link(&physical)?;
        Self::new(physical, &dir)
    }

    pub(crate) fn pin(&self) -> DirectoryPin {
        DirectoryPin {
            device: self.device,
            inode: self.inode,
            filesystem: self.filesystem,
        }
    }

    pub(crate) fn has_filesystem(&self) -> bool {
        self.filesystem.is_some()
    }

    pub(crate) fn needs_filesystem_upgrade(&self) -> bool {
        cfg!(target_os = "linux") && self.filesystem.is_none()
    }

    /// Upgrade a legacy binding that only recorded an ephemeral `st_dev`
    /// (which shifts across reboots on Linux Btrfs and removable mounts).
    /// Only upgrades the canonical `physical` directory with the same inode;
    /// if `st_dev` already shifted, also requires its portable manifest id
    /// to match so a swapped directory or retargeted link can never pass.
    pub(crate) fn upgraded_at_physical(&self, folder_id: &str) -> Option<Self> {
        if !self.needs_filesystem_upgrade() {
            return None;
        }
        let canonical = usual_root(&fs::canonicalize(&self.physical).ok()?);
        if canonical != self.physical {
            return None;
        }
        let dir = crate::portable::root_dir_no_link(&self.physical).ok()?;
        let live = Self::new(self.physical.clone(), &dir).ok()?;
        if live.inode != self.inode || live.filesystem.is_none() {
            return None;
        }
        if live.device != self.device {
            let identity = child_dir(&dir, ".amplefile")
                .and_then(|meta| json_at::<Value>(&meta, MANIFEST, 1024 * 1024))
                .and_then(identity_from)
                .ok()?;
            if identity.id != folder_id {
                return None;
            }
        }
        Some(Self {
            transient: self.transient,
            ..live
        })
    }

    pub(crate) fn refresh_legacy_in_memory(&mut self, folder_id: &str) {
        if let Some(upgraded) = self.upgraded_at_physical(folder_id) {
            *self = upgraded;
        }
    }
}

impl ConnectedFolder {
    pub(crate) fn physical_root(&self) -> crate::CoreResult<PathBuf> {
        match &self.root_binding {
            Some(binding) => Ok(binding.physical.clone()),
            None => fs::canonicalize(&self.root)
                .map(|path| usual_root(&path))
                .map_err(Into::into),
        }
    }

    pub(crate) fn root_pin(&self) -> Option<DirectoryPin> {
        self.root_binding
            .as_deref()
            .map(RootBinding::pin)
            .or_else(|| DirectoryPin::from_path(&self.root))
    }

    pub(crate) fn refreshed_root_pin(&self) -> Option<DirectoryPin> {
        self.root_binding
            .as_deref()
            .map(|binding| {
                binding
                    .upgraded_at_physical(&self.id)
                    .map_or_else(|| binding.pin(), |upgraded| upgraded.pin())
            })
            .or_else(|| DirectoryPin::from_path(&self.root))
    }

    pub(crate) fn can_repair_missing_identity(&self) -> crate::CoreResult<bool> {
        Ok(self.location.storage != crate::FolderStorage::Linked
            || self
                .root_binding
                .as_ref()
                .is_some_and(|binding| !binding.transient)
            || self.physical_root()? == self.root)
    }

    pub(crate) fn verify_open_root(&self, dir: &OwnedFd) -> crate::CoreResult<()> {
        let live = DirectoryPin::from_fd(dir)?;
        if self
            .root_binding
            .as_ref()
            .is_some_and(|binding| !binding.pin().matches(&live))
        {
            return Err(invalid("The Connected Folder registration changed.").into());
        }
        Ok(())
    }

    /// Match the root itself, including another name for the same directory.
    pub fn is_root(&self, path: &Path) -> bool {
        DirectoryPin::from_path(path)
            .is_some_and(|live| self.root_pin().is_some_and(|pin| pin.matches(&live)))
    }

    /// A leaf link still names an entry in its containing folder.
    pub fn relative_path<'a>(&self, path: &'a Path) -> crate::CoreResult<&'a Path> {
        let error = || invalid("The item is outside this Connected Folder.");
        if let Ok(relative) = path.strip_prefix(&self.root) {
            return Ok(relative);
        }
        if let Ok(root) = self.physical_root()
            && let Ok(relative) = path.strip_prefix(root)
        {
            return Ok(relative);
        }
        let pin = self.root_pin().ok_or_else(error)?;
        path.ancestors()
            .find(|ancestor| {
                DirectoryPin::from_path(ancestor).is_some_and(|live| pin.matches(&live))
            })
            .and_then(|ancestor| path.strip_prefix(ancestor).ok())
            .ok_or_else(error)
            .map_err(Into::into)
    }

    pub fn occupies(&self, path: &Path, descendants: bool) -> bool {
        let contains = |root: &Path| root == path || descendants && root.starts_with(path);
        contains(&self.root)
            || self.physical_root().is_ok_and(|root| contains(&root))
            || self.is_root(path)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Removal {
    pub connected_folder_id: String,
    pub connected_folder_root: PathBuf,
    pub storage: FolderStorage,
    pub folder_disposition: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegistryData {
    version: u32,
    pub connected_folders: Vec<ConnectedFolder>,
    #[serde(default)]
    pub pending_removals: Vec<Removal>,
}

/// Keep the original JSON when updating one registration so extra fields and
/// removal intents belonging to another version survive unchanged.
pub(crate) fn registry_data(state: &Path) -> crate::CoreResult<(Value, RegistryData)> {
    let raw = optional(
        root_dir(state)
            .and_then(|dir| json_at::<Value>(&dir, REGISTRY, 64 * 1024 * 1024))
            .map_err(std::io::Error::from),
    )?
    .unwrap_or_else(|| serde_json::json!({"version":1,"connectedFolders":[],"pendingRemovals":[]}));
    let mut data: RegistryData = serde_json::from_value(raw.clone())?;
    let mut ids = HashSet::new();
    if data.version != 1
        || data.connected_folders.iter().any(|f| {
            !valid_id(&f.id)
                || !ids.insert(&f.id)
                || !f.root.is_absolute()
                || f.root_binding
                    .as_ref()
                    .is_some_and(|binding| !binding.physical.is_absolute())
                || f.name.is_empty()
                || f.location.kind != "local"
                || matches!(f.location.storage, FolderStorage::Other(_))
        })
    {
        return Err(invalid("Invalid Connected Folder registry.").into());
    }
    if data.pending_removals.iter().any(|r| {
        !data.connected_folders.iter().any(|f| {
            f.id == r.connected_folder_id
                && f.root == r.connected_folder_root
                && f.location.storage == r.storage
        })
    }) {
        return Err(invalid("Inconsistent Connected Folder removal intent.").into());
    }
    for f in &mut data.connected_folders {
        f.root = usual_root(&f.root);
    }
    Ok((raw, data))
}

pub(crate) fn usual_root(path: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(rest) = path.strip_prefix("/System/Volumes/Data") {
            let usual = Path::new("/").join(rest);
            if let (Ok(a), Ok(b)) = (fs::metadata(path), fs::metadata(&usual))
                && a.dev() == b.dev()
                && a.ino() == b.ino()
            {
                return usual;
            }
        }
    }
    path.to_owned()
}

pub(crate) fn separated(root: &Path, state: &Path, folders: &[ConnectedFolder]) -> bool {
    if !root.starts_with(state) && !state.starts_with(root) {
        return true;
    }
    folders
        .iter()
        .filter(|f| f.location.storage == crate::FolderStorage::Managed)
        .any(|f| {
            root.strip_prefix(&f.root).is_ok_and(|p| {
                p.components().next().is_some()
                    && p.components()
                        .all(|c| !c.as_os_str().as_encoded_bytes().starts_with(b"."))
            })
        })
}

#[derive(Debug, Default)]
pub struct Registry {
    folders: Vec<ConnectedFolder>,
}
impl Registry {
    /// Watch the state directory for replacement of this file, not its inode.
    pub const FILE_NAME: &'static str = REGISTRY;

    pub fn load(state: &Path) -> crate::CoreResult<Self> {
        let (_, mut data) = registry_data(state)?;
        let state = fs::canonicalize(state).or_else(|_| std::path::absolute(state))?;
        let managed: Vec<_> = data
            .connected_folders
            .iter()
            .filter(|folder| folder.location.storage == crate::FolderStorage::Managed)
            .cloned()
            .collect();
        data.connected_folders.retain_mut(|folder| {
            if data
                .pending_removals
                .iter()
                .any(|row| row.connected_folder_id == folder.id)
            {
                return false;
            }
            // Released registries have no binding. Resolve each of those
            // rows once per operation. Legacy bindings without a persistent
            // filesystem id refresh in memory if `st_dev` shifted after reboot.
            if folder.root_binding.is_none() {
                folder.root_binding = RootBinding::read(&folder.root).ok().map(|mut binding| {
                    binding.transient = true;
                    Box::new(binding)
                });
            } else if let Some(binding) = folder.root_binding.as_deref_mut() {
                binding.refresh_legacy_in_memory(&folder.id);
            }
            folder.root_binding.as_ref().is_some_and(|binding| {
                folder.location.storage == crate::FolderStorage::Managed
                    || !crate::folder::path_reserved(&binding.physical)
                        && separated(&binding.physical, &state, &managed)
            })
        });
        data.connected_folders
            .sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(Self {
            folders: data.connected_folders,
        })
    }
    pub fn folders(&self) -> &[ConnectedFolder] {
        &self.folders
    }
    pub fn context(&self, cwd: &Path) -> Option<&ConnectedFolder> {
        let path = usual_root(cwd);
        let ids: Vec<_> = path
            .ancestors()
            .enumerate()
            .filter_map(|(depth, ancestor)| Some((depth, DirectoryPin::from_path(ancestor)?)))
            .collect();
        self.folders
            .iter()
            .filter_map(|folder| {
                let binding = folder.root_binding.as_ref()?;
                let pin = binding.pin();
                let spelling = [&folder.root, &binding.physical]
                    .into_iter()
                    .filter_map(|root| path.strip_prefix(root).ok())
                    .map(|rest| rest.components().count())
                    .min();
                let identity = ids
                    .iter()
                    .find(|(_, live)| pin.matches(live))
                    .map(|(depth, _)| *depth);
                spelling
                    .into_iter()
                    .chain(identity)
                    .min()
                    .map(|depth| (depth, folder))
            })
            .min_by_key(|(depth, _)| *depth)
            .map(|(_, folder)| folder)
    }

    pub fn root_at(&self, path: &Path) -> Option<&ConnectedFolder> {
        let live = DirectoryPin::from_path(path)?;
        self.folders
            .iter()
            .find(|folder| folder.root_pin().is_some_and(|pin| pin.matches(&live)))
    }

    pub fn select(&self, selector: &str) -> crate::CoreResult<&ConnectedFolder> {
        self.select_folder(selector).map_err(Into::into)
    }

    pub fn select_folder(
        &self,
        selector: &str,
    ) -> Result<&ConnectedFolder, crate::FolderSelectionError> {
        use crate::FolderSelectionError;

        if let Some(folder) = self.folders.iter().find(|f| f.id == selector) {
            return Ok(folder);
        }
        let selector_fold = selector.to_lowercase();
        let mut matches = self
            .folders
            .iter()
            .filter(|f| f.name.to_lowercase() == selector_fold);
        if let Some(folder) = matches.next() {
            if matches.next().is_some() {
                return Err(FolderSelectionError::AmbiguousName);
            }
            return Ok(folder);
        }
        if Path::new(selector).is_absolute() {
            let root = usual_root(Path::new(selector));
            if let Some(folder) = self.folders.iter().find(|f| f.occupies(&root, false)) {
                return Ok(folder);
            }
        }
        Err(FolderSelectionError::Missing)
    }
    pub fn parent(&self, folder: &ConnectedFolder) -> Option<&ConnectedFolder> {
        folder
            .physical_root()
            .ok()
            .as_deref()
            .and_then(Path::parent)
            .and_then(|parent| self.context(parent))
    }
}

pub fn read_role_purpose(root: &Path) -> crate::CoreResult<Option<String>> {
    Ok(crate::read_role(root).and_then(|r| r.fields.purpose))
}

pub(crate) fn lexical(path: &Path) -> crate::CoreResult<PathBuf> {
    use std::path::Component;
    let absolute = std::path::absolute(path)?;
    let mut out = PathBuf::new();
    for c in absolute.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part.as_os_str()),
        }
    }
    Ok(out)
}

fn comparable(path: &Path) -> PathBuf {
    let path = usual_root(path);
    #[cfg(target_os = "macos")]
    {
        use icu_normalizer::ComposingNormalizer;
        if let Some(path) = path.to_str() {
            return PathBuf::from(
                ComposingNormalizer::new_nfc()
                    .normalize(path)
                    .to_lowercase(),
            );
        }
    }
    path
}
/// Authorize a plain-folder operation while its caller holds the host's
/// registration/work reservation. Check written and physical names, including
/// a link as a directory entry and the object to which it resolves.
pub fn assert_plain_path(
    state: &Path,
    path: &Path,
    includes_children: bool,
) -> crate::CoreResult<()> {
    use crate::{connect::projected_path, folder::path_reserved};
    let written = lexical(path)?;
    if path_reserved(path) || path_reserved(&written) {
        return Err(invalid("Choose a path outside private AmpleFile metadata.").into());
    }
    let mut names = vec![written.clone()];
    // Resolve the parent independently to cover a leaf link being moved as
    // an item, even when its target points to an unrelated directory.
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && let Some(name) = path.file_name()
    {
        names.push(fs::canonicalize(parent)?.join(name));
    }
    fn resolve_target(path: &Path, depth: usize) -> crate::CoreResult<PathBuf> {
        if depth >= 40 {
            return Err(invalid("Too many symbolic links.").into());
        }
        match fs::canonicalize(path) {
            Ok(real) => Ok(real),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if let Some(target) = optional(fs::read_link(path)).or_else(|error| {
                    if error.kind() == io::ErrorKind::InvalidInput {
                        Ok(None)
                    } else {
                        Err(error)
                    }
                })? {
                    let target = if target.is_absolute() {
                        target
                    } else {
                        path.parent()
                            .ok_or_else(|| invalid("Invalid symbolic link parent."))?
                            .join(target)
                    };
                    resolve_target(&target, depth + 1)
                } else {
                    projected_path(path)
                }
            }
            Err(e) => Err(e.into()),
        }
    }
    let resolved = resolve_target(path, 0)?;
    names.push(resolved.clone());
    if names.iter().any(|p| path_reserved(p)) {
        return Err(invalid("Choose a path outside private AmpleFile metadata.").into());
    }
    let (_, data) = registry_data(state)?;
    let ids: Vec<_> = names
        .iter()
        .flat_map(|name| name.ancestors())
        .filter_map(DirectoryPin::from_path)
        .collect();
    let names: Vec<_> = names.iter().map(|p| comparable(p)).collect();
    let overlaps = |root: &Path| {
        names
            .iter()
            .any(|name| name.starts_with(root) || (includes_children && root.starts_with(name)))
    };
    let protected = |root: &Path| -> io::Result<bool> {
        Ok(overlaps(&comparable(&lexical(root)?)) || overlaps(&comparable(&projected_path(root)?)))
    };
    let refused = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "This item belongs to AmpleFile or a Connected Folder.",
        )
    };
    if protected(state)? {
        return Err(refused().into());
    }
    for folder in &data.connected_folders {
        let matches = match &folder.root_binding {
            Some(binding) => {
                let pin = binding
                    .upgraded_at_physical(&folder.id)
                    .map_or_else(|| binding.pin(), |upgraded| upgraded.pin());
                overlaps(&comparable(&folder.root))
                    || overlaps(&comparable(&binding.physical))
                    || ids.iter().any(|live| pin.matches(live))
            }
            None => protected(&folder.root)?,
        };
        if matches {
            return Err(refused().into());
        }
    }
    // A preview upgraded after an alias was already retargeted has
    // no durable inode yet. A matching portable identity still fences
    // the old root from plain-folder effects until it is reconnected.
    let legacy: HashSet<_> = data
        .connected_folders
        .iter()
        .filter(|folder| folder.root_binding.is_none())
        .map(|folder| folder.id.as_str())
        .collect();
    if !legacy.is_empty()
        && resolved.ancestors().any(|ancestor| {
            read_identity(ancestor).is_ok_and(|identity| {
                identity.is_some_and(|identity| legacy.contains(identity.id.as_str()))
            })
        })
    {
        return Err(refused().into());
    }
    Ok(())
}
