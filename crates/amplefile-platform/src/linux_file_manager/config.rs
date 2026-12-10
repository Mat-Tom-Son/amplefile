use super::{
    CHOOSER, DESKTOP_ID, PICKER_BUS, PICKER_ID, RELEASE_DESKTOP_ID, RELEASE_PICKER_ID, bus, legacy,
    problem,
};
use crate::identity::{PICKER_COPIED, PICKER_OWN};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) fn read(path: &Path, max: u64) -> crate::PlatformResult<Option<Vec<u8>>> {
    let f = match OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as _)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !f.metadata()?.is_file() || f.metadata()?.len() > max {
        return Err(problem("Desktop settings file is too large or is not a regular file.").into());
    }
    let mut b = Vec::new();
    f.take(max + 1).read_to_end(&mut b)?;
    if b.len() as u64 > max {
        return Err(problem("Desktop settings file grew while reading it.").into());
    }
    Ok(Some(b))
}
fn text(path: &Path) -> crate::PlatformResult<Option<String>> {
    read(path, 1024 * 1024)?
        .map(|b| String::from_utf8(b).map_err(problem))
        .transpose()
        .map_err(Into::into)
}
pub(super) fn regular_text(path: &Path) -> crate::PlatformResult<Option<String>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => text(path),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn write(path: &Path, b: &[u8]) -> crate::PlatformResult<()> {
    let dest = match fs::symlink_metadata(path) {
        Ok(m) if m.is_symlink() => path.canonicalize()?,
        _ => path.into(),
    };
    write_entry(&dest, b)
}

pub(super) fn write_entry(dest: &Path, b: &[u8]) -> crate::PlatformResult<()> {
    let dir = dest
        .parent()
        .ok_or_else(|| problem("Missing configuration directory."))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(b)?;
    f.as_file().sync_all()?;
    f.persist(dest)?;
    File::open(dir)?.sync_all().map_err(Into::into)
}
pub(super) fn setting<'a>(body: &'a str, group: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in body.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            inside = l.strip_prefix('[').and_then(|s| s.strip_suffix(']')) == Some(group);
        }
        if inside
            && let Some((k, v)) = l.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim());
        }
    }
    None
}
fn replace(body: &str, group: &str, key: &str, value: Option<&str>) -> String {
    let mut result = String::new();
    let mut inside = false;
    let mut found_group = false;
    let mut wrote = false;
    let line = |v: &str| format!("{key}={v}\n");
    for s in body.split_inclusive('\n') {
        let t = s.trim();
        if t.starts_with('[') {
            if inside
                && !wrote
                && let Some(v) = value
            {
                if !result.ends_with('\n') {
                    result.push('\n');
                }
                result.push_str(&line(v));
                wrote = true;
            }
            inside = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) == Some(group);
            found_group |= inside;
        } else if inside && t.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            if !wrote && let Some(v) = value {
                result.push_str(&line(v));
            }
            wrote = true;
            continue;
        }
        result.push_str(s);
    }
    if !wrote && let Some(v) = value {
        if !result.is_empty() && !result.ends_with('\n') {
            result.push('\n');
        }
        if !found_group {
            result.push_str(&format!("[{group}]\n"));
        }
        result.push_str(&line(v));
    }
    result
}
fn xdg(k: &str, fallback: PathBuf) -> PathBuf {
    env::var_os(k)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(fallback)
}
fn dirs(k: &str, fallback: &str) -> Vec<PathBuf> {
    env::split_paths(
        &env::var_os(k)
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| fallback.into()),
    )
    .filter(|p| p.is_absolute())
    .collect()
}
fn run(program: &str, args: &[&str]) -> crate::PlatformResult<String> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(problem(format!("exited {status}")).into());
            }
            let mut buf = String::new();
            child
                .stdout
                .take()
                .expect("The desktop preference command is spawned with piped stdout")
                .take(8192)
                .read_to_string(&mut buf)?;
            return Ok(buf.trim().into());
        }
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            return Err(problem("timed out").into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
const FOLDER_MIME: &str = "inode/directory";
const MISSING_MIME_TOOLS: &str = "Changing how folders open needs xdg-mime (from xdg-utils) or gio (from GLib), and neither is installed.";

fn mime_with_tools<T>(
    xdg: impl FnOnce() -> io::Result<T>,
    gio: impl FnOnce() -> io::Result<T>,
) -> crate::PlatformResult<T> {
    match xdg() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => match gio() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(problem(MISSING_MIME_TOOLS).into())
            }
            result => result.map_err(Into::into),
        },
        result => result.map_err(Into::into),
    }
}

fn mime_command(program: &str, args: &[&str], operation: &str) -> crate::PlatformResult<String> {
    run(program, args).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            error
        } else {
            problem(format!("{program} couldn't {operation} ({error}).")).into()
        }
    })
}

fn set_folder_handler(id: &str) -> crate::PlatformResult<()> {
    mime_with_tools(
        || {
            mime_command(
                "xdg-mime",
                &["default", id, FOLDER_MIME],
                "change how folders open",
            )
            .map_err(Into::into)
        },
        || {
            mime_command("gio", &["mime", FOLDER_MIME, id], "change how folders open")
                .map_err(Into::into)
        },
    )
    .map(drop)
}

fn values_without(entries: &str, remove: &str) -> String {
    entries
        .split_inclusive(';')
        .filter(|entry| entry.trim_end_matches(';').trim() != remove)
        .collect()
}

fn first_choice(value: Option<&str>) -> Option<&str> {
    value?.split(';').map(str::trim).find(|id| !id.is_empty())
}

const DEFAULT_APPLICATIONS: &str = "Default Applications";
const ASSOCIATION_GROUPS: [&str; 2] = ["Added Associations", "Removed Associations"];

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderPreference {
    user_entry: Option<String>,
    effective: Option<String>,
    #[serde(default)]
    associations: Option<[AssociationEntries; 2]>,
}

type AssociationEntries = [Option<String>; ASSOCIATION_GROUPS.len()];

fn associations(body: &str) -> AssociationEntries {
    ASSOCIATION_GROUPS.map(|group| setting(body, group, FOLDER_MIME).map(str::to_owned))
}

fn entries(value: Option<&str>) -> Vec<&str> {
    value
        .unwrap_or("")
        .split(';')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .collect()
}

fn clear_folder_state(path: &Path) -> crate::PlatformResult<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(Into::into),
    }
}

fn restore_association(body: &str, group: &str, original: Option<&str>) -> Option<String> {
    let current = setting(body, group, FOLDER_MIME);
    let mut current_apps = entries(current);
    let original_apps = entries(original);
    let old_position = original_apps.iter().position(|&id| id == DESKTOP_ID);
    let new_position = current_apps.iter().position(|&id| id == DESKTOP_ID);
    if old_position == new_position {
        return None;
    }
    current_apps.retain(|&id| id != DESKTOP_ID);
    if let Some(position) = old_position {
        current_apps.insert(position.min(current_apps.len()), DESKTOP_ID);
    }
    let value = if current_apps == original_apps {
        original.map(str::to_owned)
    } else if current_apps.is_empty() {
        None
    } else {
        Some(format!("{};", current_apps.join(";")))
    };
    Some(replace(body, group, FOLDER_MIME, value.as_deref()))
}

const PICKER_ADDED: &str = "# AmpleFile preview added the following FileChooser preference.\n";

pub(super) struct PickerStatus {
    pub enabled: bool,
    pub available: bool,
    pub behind_release: bool,
}
pub(super) struct Paths {
    profile: PathBuf,
    pub data: PathBuf,
    config: PathBuf,
    pub(super) data_dirs: Vec<PathBuf>,
}
impl Paths {
    pub fn new(profile: &Path) -> crate::PlatformResult<Self> {
        let home =
            PathBuf::from(env::var_os("HOME").ok_or_else(|| problem("HOME is unavailable."))?);
        Ok(Self {
            profile: profile.into(),
            data: xdg("XDG_DATA_HOME", home.join(".local/share")),
            config: xdg("XDG_CONFIG_HOME", home.join(".config")),
            data_dirs: dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
        })
    }
    pub fn lock(&self) -> crate::PlatformResult<File> {
        let p = self.profile.join("native-platform");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&p)?;
        let f = OpenOptions::new()
            .mode(0o600)
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(p.join("integration.lock"))?;
        f.lock()?;
        Ok(f)
    }
    fn user_mime(&self) -> PathBuf {
        self.config.join("mimeapps.list")
    }
    fn entry_path(&self, id: &str) -> Option<PathBuf> {
        if !super::desktop_entry::valid_id(id) {
            return None;
        }
        std::iter::once(&self.data)
            .chain(&self.data_dirs)
            .find_map(|dir| super::desktop_entry::locate(&dir.join("applications"), id))
    }
    pub fn can_set_folder_default(&self, effective: Option<&str>) -> crate::PlatformResult<bool> {
        let mime = text(&self.user_mime())?.unwrap_or_default();
        Ok(self.entry_path(DESKTOP_ID).is_some()
            && (crate::identity::RELEASED_LINUX
                || (effective != Some(RELEASE_DESKTOP_ID)
                    && first_choice(setting(&mime, "Default Applications", "inode/directory"))
                        != Some(RELEASE_DESKTOP_ID))))
    }
    fn folder_state(&self) -> PathBuf {
        if crate::identity::RELEASED_LINUX {
            self.profile.join("file-manager-integration.json")
        } else {
            self.profile
                .join("native-platform")
                .join(format!("{DESKTOP_ID}.json"))
        }
    }
    fn saved_folder_state(&self) -> crate::PlatformResult<Option<String>> {
        text(&self.folder_state())
    }
    pub fn handler_name(&self, id: &str) -> Option<String> {
        if !super::desktop_entry::valid_id(id) {
            return None;
        }
        let label = self
            .entry_path(id)
            .and_then(|p| read(&p, 256 * 1024).ok().flatten())
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| {
                super::desktop_entry::name(&text, super::desktop_entry::locale().as_deref())
            });
        label.or_else(|| id.strip_suffix(".desktop").map(str::to_owned))
    }
    pub fn previous_handler(&self) -> Option<String> {
        let body = self.saved_folder_state().ok()??;
        let saved: Value = serde_json::from_str(&body).ok()?;
        let prior = &saved["folderHandler"];
        prior["userEntry"]
            .as_str()
            .and_then(|v| v.split(';').find(|id| !id.is_empty()))
            .or_else(|| prior["effective"].as_str())
            .filter(|id| *id != DESKTOP_ID)
            .map(str::to_owned)
    }
    pub fn handler(&self) -> crate::PlatformResult<Option<String>> {
        mime_with_tools(
            || {
                let result = mime_command(
                    "xdg-mime",
                    &["query", "default", FOLDER_MIME],
                    "say how folders open",
                )?;
                Ok(result.lines().next().unwrap_or("").trim().to_owned())
            },
            || {
                let result = mime_command("gio", &["mime", FOLDER_MIME], "say how folders open")?;
                Ok(result
                    .lines()
                    .find_map(|line| {
                        let (label, id) = line.split_once(':')?;
                        label.starts_with("Default application").then(|| id.trim())
                    })
                    .unwrap_or("")
                    .to_owned())
            },
        )
        .map(|id| super::desktop_entry::valid_id(&id).then_some(id))
    }
    fn user_mime_files(&self) -> [PathBuf; 2] {
        // GLib and generic xdg-mime use XDG_CONFIG_HOME. KDE 4's xdg-mime
        // also writes the legacy association file in XDG_DATA_HOME.
        [
            self.user_mime(),
            self.data.join("applications/mimeapps.list"),
        ]
    }

    fn restore_folder_preference(&self, saved: &FolderPreference) -> crate::PlatformResult<()> {
        for (index, path) in self.user_mime_files().into_iter().enumerate() {
            let original = text(&path)?.unwrap_or_default();
            let mut updated = original.clone();
            if index == 0
                && first_choice(setting(&updated, DEFAULT_APPLICATIONS, FOLDER_MIME))
                    == Some(DESKTOP_ID)
            {
                let prior = saved
                    .user_entry
                    .as_deref()
                    .filter(|v| !v.contains(['\n', '\r']));
                let prior = prior.map(|value| values_without(value, DESKTOP_ID));
                updated = replace(
                    &updated,
                    DEFAULT_APPLICATIONS,
                    FOLDER_MIME,
                    prior.as_deref().filter(|value| !value.is_empty()),
                );
            }
            if let Some(entries) = &saved.associations {
                for (group, prior) in ASSOCIATION_GROUPS.into_iter().zip(&entries[index]) {
                    let prior = prior
                        .as_deref()
                        .filter(|value| !value.contains(['\n', '\r']));
                    if let Some(restored) = restore_association(&updated, group, prior) {
                        updated = restored;
                    }
                }
            }
            if updated != original {
                write(&path, updated.as_bytes())?;
            }
        }
        Ok(())
    }

    pub fn folder(&self, on: bool) -> crate::PlatformResult<()> {
        let body = text(&self.user_mime())?.unwrap_or_default();
        let old = setting(&body, DEFAULT_APPLICATIONS, FOLDER_MIME);
        let state = self.folder_state();
        let effective = self.handler()?;
        if on {
            if effective.as_deref() == Some(DESKTOP_ID) {
                return Ok(());
            }
            if !self.can_set_folder_default(effective.as_deref())? {
                return Err(problem(
                    "AmpleFile’s desktop entry is unavailable or another AmpleFile installation owns the folder default.",
                ).into());
            }
            // Reconcile any journal left after another app replaced our
            // default or after an interrupted integration change.
            if let Some(saved) = self.folder_preference()? {
                self.restore_folder_preference(&saved)?;
            }
            let [config, data] = self.user_mime_files();
            let config = text(&config)?.unwrap_or_default();
            let data = text(&data)?.unwrap_or_default();
            let saved = FolderPreference {
                user_entry: setting(&config, DEFAULT_APPLICATIONS, FOLDER_MIME).map(str::to_owned),
                effective,
                associations: Some([associations(&config), associations(&data)]),
            };
            write(
                &state,
                &serde_json::to_vec(&json!({"version":1,"folderHandler":saved}))?,
            )?;
            let result = set_folder_handler(DESKTOP_ID).and_then(|()| {
                if self.handler()?.as_deref() == Some(DESKTOP_ID) {
                    Ok(())
                } else {
                    Err(
                        problem("A higher priority desktop setting still owns the folder default.")
                            .into(),
                    )
                }
            });
            if let Err(error) = result {
                self.restore_folder_preference(&saved)?;
                clear_folder_state(&state)?;
                return Err(error);
            }
        } else {
            let saved = self.folder_preference()?;
            if effective.as_deref() != Some(DESKTOP_ID) && saved.is_none() {
                return Ok(());
            }
            let owns_default = first_choice(old) == Some(DESKTOP_ID);
            if !owns_default && effective.as_deref() == Some(DESKTOP_ID) && saved.is_none() {
                return Err(problem("The desktop owns this folder default.").into());
            }
            self.restore_folder_preference(&saved.unwrap_or_default())?;
            clear_folder_state(&state)?;
            if self.handler()?.as_deref() == Some(DESKTOP_ID) {
                return Err(problem(
                    "Folders still open with AmpleFile: the desktop's own default names it. Choose another app in your desktop's settings.",
                ).into());
            }
        }
        Ok(())
    }

    fn folder_preference(&self) -> crate::PlatformResult<Option<FolderPreference>> {
        let Some(text) = self.saved_folder_state()? else {
            return Ok(None);
        };
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct SavedPreferences {
            folder_handler: Option<FolderPreference>,
        }
        Ok(serde_json::from_str::<SavedPreferences>(&text)?.folder_handler)
    }

    fn portal_config(&self) -> (PathBuf, Option<PathBuf>) {
        let mut names = env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .filter(|d| {
                !d.is_empty()
                    && d.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
            .map(|d| format!("{}-portals.conf", d.to_ascii_lowercase()))
            .collect::<Vec<_>>();
        names.push("portals.conf".into());
        let candidates = |base: &Path| {
            names
                .iter()
                .map(|n| base.join("xdg-desktop-portal").join(n))
                .collect::<Vec<_>>()
        };
        let users = candidates(&self.config);
        let path = users
            .iter()
            .find(|p| p.is_file())
            .unwrap_or(&users[0])
            .clone();
        let mut parents = dirs("XDG_CONFIG_DIRS", "/etc/xdg");
        parents.extend([PathBuf::from("/etc"), self.data.clone()]);
        parents.extend(self.data_dirs.clone());
        let inherited = parents
            .iter()
            .flat_map(|p| candidates(p))
            .find(|p| p.is_file());
        (path, inherited)
    }
    pub fn picker_lock(&self) -> crate::PlatformResult<File> {
        // Use the same lock as the released picker around shared portal files.
        let home =
            PathBuf::from(env::var_os("HOME").ok_or_else(|| problem("HOME is unavailable."))?);
        let dir = xdg("XDG_RUNTIME_DIR", home.join(".cache"));
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        let lock = OpenOptions::new()
            .mode(0o600)
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(dir.join("amplefile-picker.lock"))?;
        lock.lock()?;
        Ok(lock)
    }
    fn picker_resources_at(base: &Path) -> [PathBuf; 2] {
        [
            base.join(format!("dbus-1/services/{PICKER_BUS}.service")),
            base.join(format!("xdg-desktop-portal/portals/{PICKER_ID}.portal")),
        ]
    }

    fn picker_resources(&self) -> [PathBuf; 2] {
        Self::picker_resources_at(&self.data)
    }

    fn system_picker(&self, launcher: &Path) -> crate::PlatformResult<bool> {
        if !crate::identity::RELEASED_LINUX
            || launcher != Path::new(crate::identity::INSTALLED_DESKTOP)
        {
            return Ok(false);
        }
        let command = format!(
            "{} --file-picker-portal",
            crate::identity::INSTALLED_DESKTOP
        );
        for base in &self.data_dirs {
            let [service, portal] = Self::picker_resources_at(base);
            if let (Some(service), Some(portal)) = (regular_text(&service)?, regular_text(&portal)?)
                && setting(&service, "D-BUS Service", "Exec") == Some(&command)
                && setting(&portal, "portal", "DBusName") == Some(PICKER_BUS)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn retire_released_picker_overrides(&self, launcher: &Path) -> crate::PlatformResult<bool> {
        if !self.system_picker(launcher)? {
            return Ok(false);
        }
        let _lock = self.picker_lock()?;
        let [service, portal] = self.picker_resources();
        let Some(old) = regular_text(&service)? else {
            return Ok(false);
        };
        let command = format!(
            "/usr/bin/python3 {}/resources/file-picker/portal.py",
            crate::identity::INSTALL_PREFIX
        );
        if !old.starts_with("# Installed by AmpleFile\n")
            || setting(&old, "D-BUS Service", "Name") != Some(PICKER_BUS)
            || setting(&old, "D-BUS Service", "Exec") != Some(&command)
        {
            return Ok(false);
        }
        // The system package supplies both resources under the same names on
        // upgrade and rollback. Preserve the person's existing backend choice.
        fs::remove_file(&service)?;
        if regular_text(&portal)?.is_some_and(|body| {
            body.starts_with("# Installed by AmpleFile\n")
                && setting(&body, "portal", "DBusName") == Some(PICKER_BUS)
        }) {
            fs::remove_file(portal)?;
        }
        Ok(true)
    }
    pub fn picker_status(&self, launcher: &Path) -> crate::PlatformResult<PickerStatus> {
        let (path, inherited) = self.portal_config();
        let body = text(&path)?;
        let body = match body {
            Some(body) => body,
            None => inherited_portal(inherited)?,
        };
        let chooser = setting(&body, "preferred", CHOOSER);
        let [service_file, portal_file] = self.picker_resources();
        let service = text(&service_file)?;
        let portal = text(&portal_file)?;
        let command = quote(launcher)
            .ok()
            .map(|command| format!("Exec={command} --file-picker-portal"));
        let available = command.is_some()
            && [service.as_deref(), portal.as_deref()]
                .into_iter()
                .all(|body| body.is_none_or(|body| body.starts_with(PICKER_OWN)));
        let local_ready = service
            .as_deref()
            .is_some_and(|body| body.lines().any(|line| Some(line) == command.as_deref()))
            && portal.as_deref().is_some_and(|body| {
                body.lines()
                    .any(|line| line.strip_prefix("DBusName=") == Some(PICKER_BUS))
            });
        let system_ready = service.is_none() && portal.is_none() && self.system_picker(launcher)?;
        let enabled = available
            && (local_ready || system_ready)
            && chooser.is_some_and(|value| value.split(';').any(|id| id.trim() == PICKER_ID));
        Ok(PickerStatus {
            enabled,
            available,
            behind_release: !crate::identity::RELEASED_LINUX
                && enabled
                && first_choice(chooser) == Some(RELEASE_PICKER_ID),
        })
    }
    pub fn remove_legacy_picker_preference(&self) -> crate::PlatformResult<()> {
        let (path, inherited) = self.portal_config();
        if let Some(body) = regular_text(&path)? {
            let base = inherited_portal(inherited)?;
            remove_picker_choice(&path, &body, &base, RELEASE_PICKER_ID)?;
        }
        Ok(())
    }
    pub fn picker(&self, on: bool, launcher: &Path) -> crate::PlatformResult<()> {
        let _lock = self.picker_lock()?;
        let (path, inherited) = self.portal_config();
        let base = inherited_portal(inherited)?;
        let existing = text(&path)?;
        let body = existing.as_deref().unwrap_or(&base);
        let resources = self.picker_resources();
        let mut previous_resources = Vec::new();
        let mut owned = Vec::new();
        for path in &resources {
            let previous = text(path)?;
            if let Some(body) = &previous {
                if body.starts_with(PICKER_OWN) {
                    owned.push(path);
                } else if on {
                    return Err(
                        problem(format!("Another installation owns {}.", path.display())).into(),
                    );
                }
            }
            previous_resources.push((path.clone(), previous));
        }
        if on {
            let contents = [
                format!(
                    "{PICKER_OWN}[D-BUS Service]\nName={PICKER_BUS}\nExec={} --file-picker-portal\n",
                    quote(launcher)?
                ),
                format!("{PICKER_OWN}[portal]\nDBusName={PICKER_BUS}\nInterfaces={CHOOSER};\n"),
            ];
            let mut changed = Vec::new();
            let result = (|| {
                for ((path, previous), content) in previous_resources.iter().zip(contents) {
                    changed.push((path, previous.as_deref()));
                    write(path, content.as_bytes())?;
                }
                let before = setting(body, "preferred", CHOOSER);
                let mut choices = chooser_ids(before);
                choices.retain(|entry| chooser_id(entry) != PICKER_ID);
                // 0.4.1's off switch removes its ID only when it is first.
                let position = usize::from(
                    choices
                        .first()
                        .is_some_and(|entry| chooser_id(entry) == RELEASE_PICKER_ID),
                );
                // An unterminated release entry needs a separator before the preview.
                let preview = if position == 1 && !choices[0].ends_with(';') {
                    format!(";{PICKER_ID};")
                } else {
                    format!("{PICKER_ID};")
                };
                choices.insert(position, &preview);
                let value = choices.concat();
                if Some(value.as_str()) != before {
                    let mut next = replace(body, "preferred", CHOOSER, Some(&value));
                    if before.is_none() {
                        next = next.replace(
                            &format!("{CHOOSER}={PICKER_ID};"),
                            &format!("{PICKER_ADDED}{CHOOSER}={PICKER_ID};"),
                        );
                    }
                    if existing.is_none() {
                        next = format!("{PICKER_COPIED}{next}");
                    }
                    changed.push((&path, existing.as_deref()));
                    write(&path, next.as_bytes())?;
                }
                bus::reload().map_err(|error| problem(format!("Could not reload D-Bus: {error}")))
            })();
            if let Err(error) = result {
                return Err(restore_picker_files(changed, error).into());
            }
        } else {
            if let Some(body) = existing {
                remove_picker_choice(&path, &body, &base, PICKER_ID)?;
            }
            for path in owned {
                fs::remove_file(path)?;
            }
            let _ = bus::reload();
        }
        Ok(())
    }
}

fn restore_picker_files(changed: Vec<(&PathBuf, Option<&str>)>, error: io::Error) -> io::Error {
    let mut failures = Vec::new();
    for (target, previous) in changed.into_iter().rev() {
        // An atomic write can fail either before or after renaming into place.
        // An untouched file, including a dangling symlink, needs no rollback.
        if text(target).is_ok_and(|current| current.as_deref() == previous) {
            continue;
        }
        let restored = match previous {
            Some(previous) => write(target, previous.as_bytes()),
            None => fs::remove_file(target).map_err(Into::into),
        };
        if let Err(restore) = restored {
            failures.push(format!("Could not restore {}: {restore}", target.display()));
        }
    }
    if failures.is_empty() {
        error
    } else {
        problem(format!("{error}. {}", failures.join(". ")))
    }
}

fn inherited_portal(path: Option<PathBuf>) -> crate::PlatformResult<String> {
    Ok(path
        .map(|p| text(&p))
        .transpose()?
        .flatten()
        .unwrap_or_default())
}

fn chooser_id(entry: &str) -> &str {
    entry.trim_end_matches(';').trim()
}

fn chooser_ids(value: Option<&str>) -> Vec<&str> {
    value
        .unwrap_or_default()
        .split_inclusive(';')
        .filter(|entry| !chooser_id(entry).is_empty())
        .collect()
}

fn remove_picker_choice(
    path: &Path,
    body: &str,
    base: &str,
    remove: &str,
) -> crate::PlatformResult<()> {
    let before = setting(body, "preferred", CHOOSER);
    let mut choices = chooser_ids(before);
    let count = choices.len();
    choices.retain(|entry| chooser_id(entry) != remove);
    if choices.len() == count {
        return Ok(());
    }
    let value = choices.concat();
    let mut next = replace(
        body,
        "preferred",
        CHOOSER,
        (!value.is_empty()).then_some(value.as_str()),
    );
    if choices.is_empty() {
        next = next
            .replace(PICKER_ADDED, "")
            .replace(legacy::PICKER_ADDED, "");
    } else if remove == PICKER_ID && first_choice(Some(&value)) == Some(RELEASE_PICKER_ID) {
        // If the preview originally supplied the group or line, let the
        // release discard it using its own normal cleanup when it turns off.
        if let Some(body) = next.strip_prefix(PICKER_COPIED) {
            next = format!("{}{body}", legacy::PICKER_COPIED);
        }
        next = next.replace(PICKER_ADDED, legacy::PICKER_ADDED);
    }
    if next
        .strip_prefix(PICKER_COPIED)
        .or_else(|| next.strip_prefix(legacy::PICKER_COPIED))
        .is_some_and(|body| body == base || (base.is_empty() && body == "[preferred]\n"))
        && fs::symlink_metadata(path)?.is_file()
    {
        fs::remove_file(path).map_err(Into::into)
    } else {
        write(path, next.as_bytes())
    }
}

pub(super) fn quote(path: &Path) -> crate::PlatformResult<String> {
    let s = path
        .to_str()
        .filter(|s| !s.chars().any(char::is_control) && !s.contains('\''))
        .ok_or_else(|| problem("This executable path cannot be used in a D-Bus service."))?;
    Ok(
        if s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-+".contains(&b))
        {
            s.into()
        } else {
            format!("'{s}'")
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_the_released_show_files_service_keeps_the_displaced_manager() -> io::Result<()> {
        use super::super::show_files::{ShowFilesState, enabled, read, set};
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let temp = tempfile::tempdir()?;
        let paths = Paths {
            profile: temp.path().join("profile"),
            data: temp.path().join("data"),
            config: temp.path().join("config"),
            data_dirs: vec![],
        };
        let service = paths
            .data
            .join("dbus-1/services/org.freedesktop.FileManager1.service");
        let previous =
            b"[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/bin/dolphin\n";
        let released = format!(
            "# Written by AmpleFile for Settings → File Manager → Show Files from Other Apps.\n\
             # Turning that off removes this file and puts back any file it replaced.\n\
             # amplefile-replaced: {}\n\
             [D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/old/amplefile-desktop\n",
            STANDARD.encode(previous),
        );
        write_entry(&service, released.as_bytes())?;
        let launcher = temp.path().join("Current AmpleFile");
        let status = read(&paths, Some(&launcher));
        assert_eq!(
            status.state,
            ShowFilesState::Elsewhere("/old/amplefile-desktop".into())
        );
        assert_eq!(status.replaced.as_deref(), Some("Dolphin"));
        assert!(!set(&paths, &launcher, false)?);
        assert_eq!(fs::read(&service)?, released.as_bytes());
        assert!(set(&paths, &launcher, true)?);
        assert!(enabled(&paths, &launcher));
        assert!(set(&paths, &launcher, false)?);
        assert_eq!(fs::read(&service)?, previous);
        Ok(())
    }

    #[test]
    fn handler_label_falls_back_to_the_id_for_missing_or_invalid_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let paths = Paths {
            profile: temp.path().join("profile"),
            data: temp.path().join("data"),
            config: temp.path().join("config"),
            data_dirs: vec![temp.path().join("system")],
        };
        let app = paths.data.join("applications/org.example.Files.desktop");
        let system = paths.data_dirs[0].join("applications/org.example.Files.desktop");
        fs::create_dir_all(app.parent().unwrap()).unwrap();
        fs::create_dir_all(system.parent().unwrap()).unwrap();
        let name = || paths.handler_name("org.example.Files.desktop");
        assert_eq!(name().as_deref(), Some("org.example.Files"));
        fs::write(&system, "[Desktop Entry]\nName=System Files\n").unwrap();
        assert_eq!(name().as_deref(), Some("System Files"));
        fs::write(&app, "[Desktop Action New]\nName=New Window\n").unwrap();
        assert_eq!(name().as_deref(), Some("org.example.Files"));
        fs::write(&app, vec![b'A'; 256 * 1024 + 1]).unwrap();
        assert_eq!(name().as_deref(), Some("org.example.Files"));
        fs::write(&app, "[Desktop Entry]\nName=Hidden Files\nHidden=true\n").unwrap();
        assert_eq!(name().as_deref(), Some("org.example.Files"));
        assert!(paths.handler_name("../secret.desktop").is_none());
    }
}

#[cfg(test)]
mod mime_tests {
    use super::*;

    #[test]
    fn gio_is_used_when_xdg_is_missing_and_errors_remain_actionable() {
        let missing = || {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "missing executable",
            ))
        };
        assert_eq!(
            mime_with_tools(missing, || Ok(FOLDER_MIME)).unwrap(),
            FOLDER_MIME
        );
        assert_eq!(
            mime_with_tools(missing, missing).unwrap_err().to_string(),
            MISSING_MIME_TOOLS
        );
        let denied = || {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "desktop denied",
            ))
        };
        assert_eq!(
            mime_with_tools(denied, || Ok(FOLDER_MIME))
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
    }
}
