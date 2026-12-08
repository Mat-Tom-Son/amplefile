use crate::portable::{child_dir, invalid, json_at, optional, root_dir};
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
};

pub(crate) const REGISTRY: &str = "connected-folder-registry.json";
pub(crate) const MANIFEST: &str = "connected-folder.json";

pub fn state_root() -> io::Result<PathBuf> {
    for key in ["AMPLEFILE_DESKTOP_STATE_DIR", "AMPLEFILE_STATE_DIR"] {
        if let Some(path) = env::var_os(key).filter(|s| !s.is_empty()) {
            return std::path::absolute(path);
        }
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
    Ok(base.join("AmpleFile Rust Development"))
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

pub(crate) fn identity_from(mut value: Value) -> io::Result<FolderIdentity> {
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
        return Err(invalid("Invalid Connected Folder identity."));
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

pub fn read_identity(root: &Path) -> io::Result<Option<FolderIdentity>> {
    let Some(dir) = optional(child_dir(&root_dir(root)?, ".amplefile"))? else {
        return Ok(None);
    };
    optional(json_at::<Value>(&dir, MANIFEST, 1024 * 1024))?
        .map(identity_from)
        .transpose()
}

#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FolderLocation {
    pub kind: String,
    pub storage: String,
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
}

impl ConnectedFolder {
    fn physical_root(&self) -> io::Result<PathBuf> {
        fs::canonicalize(&self.root).map(|path| usual_root(&path))
    }

    /// Interpret a registered spelling or a path already resolved by the
    /// caller. A leaf link still names an entry in its containing folder.
    pub fn relative_path<'a>(&self, path: &'a Path) -> io::Result<&'a Path> {
        if let Ok(relative) = path.strip_prefix(&self.root) {
            return Ok(relative);
        }
        path.strip_prefix(self.physical_root()?)
            .map_err(|_| invalid("The item is outside this Connected Folder."))
    }

    pub fn occupies(&self, path: &Path, descendants: bool) -> bool {
        let contains = |root: &Path| root == path || descendants && root.starts_with(path);
        contains(&self.root) || self.physical_root().is_ok_and(|root| contains(&root))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Removal {
    pub connected_folder_id: String,
    pub connected_folder_root: PathBuf,
    pub storage: String,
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
pub(crate) fn registry_data(state: &Path) -> io::Result<(Value, RegistryData)> {
    let raw = optional(
        root_dir(state).and_then(|dir| json_at::<Value>(&dir, REGISTRY, 64 * 1024 * 1024)),
    )?
    .unwrap_or_else(|| serde_json::json!({"version":1,"connectedFolders":[],"pendingRemovals":[]}));
    let mut data: RegistryData = serde_json::from_value(raw.clone())?;
    let mut ids = HashSet::new();
    if data.version != 1
        || data.connected_folders.iter().any(|f| {
            !valid_id(&f.id)
                || !ids.insert(&f.id)
                || !f.root.is_absolute()
                || f.name.is_empty()
                || f.location.kind != "local"
                || !matches!(f.location.storage.as_str(), "managed" | "linked")
        })
    {
        return Err(invalid("Invalid Connected Folder registry."));
    }
    if data.pending_removals.iter().any(|r| {
        !data.connected_folders.iter().any(|f| {
            f.id == r.connected_folder_id
                && f.root == r.connected_folder_root
                && f.location.storage == r.storage
        })
    }) {
        return Err(invalid("Inconsistent Connected Folder removal intent."));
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
            if let (Ok(a), Ok(b)) = (fs::metadata(path), fs::metadata(&usual)) {
                if a.dev() == b.dev() && a.ino() == b.ino() {
                    return usual;
                }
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
        .filter(|f| f.location.storage == "managed")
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
    pub fn load(state: &Path) -> io::Result<Self> {
        let (_, mut data) = registry_data(state)?;
        let state = fs::canonicalize(state).or_else(|_| std::path::absolute(state))?;
        let allowed: HashSet<_> = data
            .connected_folders
            .iter()
            .filter(|f| {
                f.location.storage == "managed"
                    || f.physical_root().is_ok_and(|root| {
                        !crate::folder::path_reserved(&root)
                            && separated(&root, &state, &data.connected_folders)
                    })
            })
            .map(|f| f.id.clone())
            .collect();
        data.connected_folders.retain(|f| {
            allowed.contains(&f.id)
                && !data
                    .pending_removals
                    .iter()
                    .any(|r| r.connected_folder_id == f.id)
                && f.root.is_dir()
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
        self.folders
            .iter()
            .filter_map(|folder| Some((folder, folder.relative_path(&path).ok()?)))
            .min_by_key(|(_, relative)| relative.components().count())
            .map(|(folder, _)| folder)
    }
    pub fn select(&self, selector: &str) -> io::Result<&ConnectedFolder> {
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
                return Err(invalid(
                    "Several Connected Folders have that name. Use an id or an absolute path.",
                ));
            }
            return Ok(folder);
        }
        if Path::new(selector).is_absolute() {
            let root = usual_root(Path::new(selector));
            if let Some(folder) = self.folders.iter().find(|f| f.occupies(&root, false)) {
                return Ok(folder);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Connected Folder not found.",
        ))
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

pub fn read_role_purpose(root: &Path) -> io::Result<Option<String>> {
    Ok(crate::read_role(root).and_then(|r| r.fields.purpose))
}

pub(crate) fn lexical(path: &Path) -> io::Result<PathBuf> {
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
pub fn assert_plain_path(state: &Path, path: &Path, includes_children: bool) -> io::Result<()> {
    use crate::{connect::projected_path, folder::path_reserved};
    let written = lexical(path)?;
    if path_reserved(path) || path_reserved(&written) {
        return Err(invalid("Choose a path outside private AmpleFile metadata."));
    }
    let mut names = vec![written.clone()];
    // Resolve the parent independently to cover a leaf link being moved as
    // an item, even when its target points to an unrelated directory.
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
        && let Some(name) = path.file_name()
    {
        names.push(fs::canonicalize(parent)?.join(name));
    }
    fn resolve_target(path: &Path, depth: usize) -> io::Result<PathBuf> {
        if depth >= 40 {
            return Err(invalid("Too many symbolic links."));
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
            Err(e) => Err(e),
        }
    }
    names.push(resolve_target(path, 0)?);
    if names.iter().any(|p| path_reserved(p)) {
        return Err(invalid("Choose a path outside private AmpleFile metadata."));
    }
    let names: Vec<_> = names.iter().map(|p| comparable(p)).collect();
    let (_, data) = registry_data(state)?;
    let protected = std::iter::once(state)
        .chain(data.connected_folders.iter().map(|f| f.root.as_path()))
        .chain(
            data.pending_removals
                .iter()
                .map(|r| r.connected_folder_root.as_path()),
        );
    for root in protected {
        for root in [
            comparable(&lexical(root)?),
            comparable(&projected_path(root)?),
        ] {
            if names.iter().any(|name| {
                name.starts_with(&root) || (includes_children && root.starts_with(name))
            }) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "This item belongs to AmpleFile or a Connected Folder.",
                ));
            }
        }
    }
    Ok(())
}
