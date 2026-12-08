use super::{
    CHOOSER, DESKTOP_ID, PICKER_BUS, PICKER_ID, RELEASE_DESKTOP_ID, RELEASE_PICKER_ID, bus, legacy,
    problem,
};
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

pub(super) fn read(path: &Path, max: u64) -> io::Result<Option<Vec<u8>>> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !f.metadata()?.is_file() || f.metadata()?.len() > max {
        return Err(problem(
            "Desktop settings file is too large or is not a regular file.",
        ));
    }
    let mut b = Vec::new();
    f.take(max + 1).read_to_end(&mut b)?;
    if b.len() as u64 > max {
        return Err(problem("Desktop settings file grew while reading it."));
    }
    Ok(Some(b))
}
fn text(path: &Path) -> io::Result<Option<String>> {
    read(path, 1024 * 1024)?
        .map(|b| String::from_utf8(b).map_err(problem))
        .transpose()
}
pub(super) fn regular_text(path: &Path) -> io::Result<Option<String>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => text(path),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn write(path: &Path, b: &[u8]) -> io::Result<()> {
    let dest = match fs::symlink_metadata(path) {
        Ok(m) if m.is_symlink() => path.canonicalize()?,
        _ => path.into(),
    };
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
    f.persist(dest.as_path())?;
    File::open(dir)?.sync_all()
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
fn run(program: &str, args: &[&str]) -> io::Result<String> {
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
                return Err(problem(format!(
                    "{program} could not resolve the default folder handler."
                )));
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
            return Err(problem("Timed out reading desktop preferences."));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
const FOLDER_MIME: &str = "inode/directory";
const MISSING_MIME_TOOLS: &str = "Changing how folders open needs xdg-mime (from xdg-utils) or gio (from GLib), and neither is installed.";

fn mime_with_tools<T>(
    xdg: impl FnOnce() -> io::Result<T>,
    gio: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    match xdg() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => match gio() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(problem(MISSING_MIME_TOOLS))
            }
            result => result,
        },
        result => result,
    }
}

fn set_folder_handler(id: &str) -> io::Result<()> {
    mime_with_tools(
        || run("xdg-mime", &["default", id, FOLDER_MIME]),
        || run("gio", &["mime", FOLDER_MIME, id]),
    )
    .map(drop)
}

fn first_choice(value: Option<&str>) -> Option<&str> {
    value?.split(';').map(str::trim).find(|id| !id.is_empty())
}

const PICKER_OWN: &str = "# Installed by com.amplefile.desktop.rust-development\n";
const PICKER_COPIED: &str = "# Copied by com.amplefile.desktop.rust-development\n";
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
    data_dirs: Vec<PathBuf>,
}
impl Paths {
    pub fn new(profile: &Path) -> io::Result<Self> {
        let home =
            PathBuf::from(env::var_os("HOME").ok_or_else(|| problem("HOME is unavailable."))?);
        Ok(Self {
            profile: profile.into(),
            data: xdg("XDG_DATA_HOME", home.join(".local/share")),
            config: xdg("XDG_CONFIG_HOME", home.join(".config")),
            data_dirs: dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
        })
    }
    pub fn lock(&self) -> io::Result<File> {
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
    pub fn can_set_folder_default(&self, effective: Option<&str>) -> io::Result<bool> {
        let mime = text(&self.user_mime())?.unwrap_or_default();
        Ok(self.entry_path(DESKTOP_ID).is_some()
            && effective != Some(RELEASE_DESKTOP_ID)
            && first_choice(setting(&mime, "Default Applications", "inode/directory"))
                != Some(RELEASE_DESKTOP_ID))
    }
    fn folder_state(&self) -> PathBuf {
        self.profile
            .join("native-platform")
            .join(format!("{DESKTOP_ID}.json"))
    }
    fn saved_folder_state(&self) -> io::Result<Option<String>> {
        Ok(text(&self.folder_state())?
            .or(text(&self.profile.join("file-manager-integration.json"))?))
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
    pub fn handler(&self) -> io::Result<Option<String>> {
        mime_with_tools(
            || {
                let result = run("xdg-mime", &["query", "default", FOLDER_MIME])?;
                Ok(result.lines().next().unwrap_or("").trim().to_owned())
            },
            || {
                let result = run("gio", &["mime", FOLDER_MIME])?;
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
    pub fn folder(&self, on: bool) -> io::Result<()> {
        let path = self.user_mime();
        let body = text(&path)?.unwrap_or_default();
        let old = setting(&body, "Default Applications", "inode/directory");
        let state = self.folder_state();
        let effective = self.handler()?;
        if on {
            if effective.as_deref() == Some(DESKTOP_ID) {
                return Ok(());
            }
            if !self.can_set_folder_default(effective.as_deref())? {
                return Err(problem(
                    "The preview cannot become the folder default while the released AmpleFile owns it or the preview entry is unavailable.",
                ));
            }
            write(
                &state,
                &serde_json::to_vec(
                    &json!({"version":1,"folderHandler":{"userEntry":old,"effective":effective}}),
                )?,
            )?;
            if let Err(error) = set_folder_handler(DESKTOP_ID) {
                let _ = fs::remove_file(state);
                return Err(error);
            }
            if self.handler().as_ref().ok().and_then(|id| id.as_deref()) != Some(DESKTOP_ID) {
                // Only restore the folder line. The tools can also add the
                // preview to Open With, and other settings may change meanwhile.
                let updated = text(&path)?.unwrap_or_default();
                write(
                    &path,
                    replace(&updated, "Default Applications", FOLDER_MIME, old).as_bytes(),
                )?;
                let _ = fs::remove_file(state);
                return Err(problem(
                    "A higher priority desktop setting still owns the folder default.",
                ));
            }
        } else {
            if effective.as_deref() != Some(DESKTOP_ID) {
                return Ok(());
            }
            if old.and_then(|v| v.split(';').next()) != Some(DESKTOP_ID) {
                return Err(problem("The desktop owns this folder default."));
            }
            let saved = self
                .saved_folder_state()?
                .and_then(|s| serde_json::from_str::<Value>(&s).ok());
            let prior = saved
                .as_ref()
                .and_then(|r| r["folderHandler"]["userEntry"].as_str())
                .filter(|v| !v.contains(['\n', '\r']) && v.split(';').next() != Some(DESKTOP_ID));
            write(
                &path,
                replace(&body, "Default Applications", "inode/directory", prior).as_bytes(),
            )?;
            if state.try_exists()? {
                fs::remove_file(state)?;
            }
            if self.handler()?.as_deref() == Some(DESKTOP_ID) {
                return Err(problem(
                    "Folders still open with AmpleFile: the desktop's own default names it. Choose another app in your desktop's settings.",
                ));
            }
        }
        Ok(())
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
    pub fn picker_lock(&self) -> io::Result<File> {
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
    fn picker_resources(&self) -> [PathBuf; 2] {
        [
            self.data
                .join(format!("dbus-1/services/{PICKER_BUS}.service")),
            self.data
                .join(format!("xdg-desktop-portal/portals/{PICKER_ID}.portal")),
        ]
    }
    pub fn picker_status(&self, launcher: &Path) -> io::Result<PickerStatus> {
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
        let enabled = available
            && service
                .as_deref()
                .is_some_and(|body| body.lines().any(|line| Some(line) == command.as_deref()))
            && portal.as_deref().is_some_and(|body| {
                body.lines()
                    .any(|line| line.strip_prefix("DBusName=") == Some(PICKER_BUS))
            })
            && chooser.is_some_and(|value| value.split(';').any(|id| id.trim() == PICKER_ID));
        Ok(PickerStatus {
            enabled,
            available,
            behind_release: enabled && first_choice(chooser) == Some(RELEASE_PICKER_ID),
        })
    }
    pub fn remove_legacy_picker_preference(&self) -> io::Result<()> {
        let (path, inherited) = self.portal_config();
        if let Some(body) = regular_text(&path)? {
            let base = inherited_portal(inherited)?;
            remove_picker_choice(&path, &body, &base, RELEASE_PICKER_ID)?;
        }
        Ok(())
    }
    pub fn picker(&self, on: bool, launcher: &Path) -> io::Result<()> {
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
                    return Err(problem(format!(
                        "Another installation owns {}.",
                        path.display()
                    )));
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
                return Err(restore_picker_files(changed, error));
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
            None => fs::remove_file(target),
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

fn inherited_portal(path: Option<PathBuf>) -> io::Result<String> {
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

fn remove_picker_choice(path: &Path, body: &str, base: &str, remove: &str) -> io::Result<()> {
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
        fs::remove_file(path)
    } else {
        write(path, next.as_bytes())
    }
}

fn quote(path: &Path) -> io::Result<String> {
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
            mime_with_tools::<()>(missing, missing)
                .unwrap_err()
                .to_string(),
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
