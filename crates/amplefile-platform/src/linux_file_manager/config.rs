use super::{CHOOSER, DESKTOP_ID, PICKER_BUS, PICKER_ID, RELEASE_DESKTOP_ID, bus, problem, quote};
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
                .unwrap()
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
fn first_choice(value: Option<&str>) -> Option<&str> {
    value?.split(';').map(str::trim).find(|id| !id.is_empty())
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
        self.profile.join("native-platform").join(format!("{DESKTOP_ID}.json"))
    }
    fn saved_folder_state(&self) -> io::Result<Option<String>> {
        Ok(text(&self.folder_state())?.or(text(&self.profile.join("file-manager-integration.json"))?))
    }
    pub fn system_file_manager(&self) -> Option<String> {
        self.data_dirs.iter().find_map(|dir| {
            let services = dir.join("dbus-1/services");
            if let Ok(Some(service)) = text(&services.join("org.freedesktop.FileManager1.service"))
                && let Some(name) = super::service_program(&service)
            {
                return Some(name);
            }
            let paths = fs::read_dir(services).ok()?;
            paths
                .flatten()
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "service"))
                .find_map(|entry| {
                    let service = text(&entry.path()).ok()??;
                    (setting(&service, "D-BUS Service", "Name") == Some(super::NAME))
                        .then(|| super::service_program(&service))
                        .flatten()
                })
        })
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
        match run("xdg-mime", &["query", "default", "inode/directory"]) {
            Ok(ref v) if !v.is_empty() => Ok(Some(v.to_string())),
            _ => Ok(setting(
                &text(&self.user_mime())?.unwrap_or_default(),
                "Default Applications",
                "inode/directory",
            )
            .and_then(|v| v.split(';').find(|v| !v.is_empty()))
            .map(str::to_owned)),
        }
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
                return Err(problem("The preview cannot become the folder default while the released AmpleFile owns it or the preview entry is unavailable."));
            }
            write(
                &state,
                &serde_json::to_vec(
                    &json!({"version":1,"folderHandler":{"userEntry":old,"effective":effective}}),
                )?,
            )?;
            write(
                &path,
                replace(
                    &body,
                    "Default Applications",
                    "inode/directory",
                    Some(DESKTOP_ID),
                )
                .as_bytes(),
            )?;
            if self.handler()?.as_deref() != Some(DESKTOP_ID) {
                write(&path, body.as_bytes())?;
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
            let saved = self.saved_folder_state()?.and_then(|s| serde_json::from_str::<Value>(&s).ok());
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
    fn picker_choice(&self) -> io::Result<Option<String>> {
        let (path, inherit) = self.portal_config();
        let body = text(&path)?
            .or(inherit.map(|p| text(&p)).transpose()?.flatten())
            .unwrap_or_default();
        Ok(first_choice(setting(&body, "preferred", CHOOSER)).map(str::to_owned))
    }
    pub fn picker_enabled(&self) -> io::Result<bool> {
        Ok(self.picker_choice()?.as_deref() == Some(PICKER_ID))
    }
    pub fn can_set_picker(&self) -> io::Result<bool> {
        Ok(self.picker_choice()?.as_deref() != Some("amplefile"))
    }
    pub fn picker(&self, on: bool, launcher: &Path) -> io::Result<()> {
        const OWN: &str = "# Installed by com.amplefile.desktop.rust-development\n";
        const COPY: &str = "# Copied by com.amplefile.desktop.rust-development\n";
        let (path, inherited) = self.portal_config();
        let base = inherited
            .map(|p| text(&p))
            .transpose()?
            .flatten()
            .unwrap_or_default();
        let existing = text(&path)?;
        let body = existing.as_deref().unwrap_or(&base);
        let before = setting(body, "preferred", CHOOSER);
        let first = first_choice(before);
        if on && first == Some("amplefile") {
            return Err(problem("The released AmpleFile is the desktop file picker."));
        }
        let resources = [
            (
                self.data
                    .join("dbus-1/services")
                    .join(format!("{PICKER_BUS}.service")),
                format!(
                    "{OWN}[D-BUS Service]\nName={PICKER_BUS}\nExec={} --file-picker-portal\n",
                    quote(launcher)?
                ),
            ),
            (
                self.data
                    .join(format!("xdg-desktop-portal/portals/{PICKER_ID}.portal")),
                format!("{OWN}[portal]\nDBusName={PICKER_BUS}\nInterfaces={CHOOSER};\n"),
            ),
        ];
        for (p, _) in &resources {
            if on && text(p)?.is_some_and(|b| !b.starts_with(OWN)) {
                return Err(problem(format!(
                    "Another installation owns {}.",
                    p.display()
                )));
            }
        }
        if on {
            for (p, content) in &resources {
                write(p, content.as_bytes())?;
            }
            if first != Some(PICKER_ID) {
                let value = format!("{PICKER_ID};{}", before.unwrap_or_default());
                let mut next = replace(body, "preferred", CHOOSER, Some(&value));
                if before.is_none() {
                    next=next.replace(&format!("{CHOOSER}={PICKER_ID};"),&format!("# AmpleFile preview added the following FileChooser preference.\n{CHOOSER}={PICKER_ID};"));
                }
                if existing.is_none() {
                    next = format!("{COPY}{next}");
                }
                write(&path, next.as_bytes())?;
            }
            let _ = bus::reload();
        } else {
            if first == Some(PICKER_ID) {
                let old = before
                    .unwrap_or_default()
                    .split_once(';')
                    .map(|(_, v)| v)
                    .unwrap_or_default();
                let mut next =
                    replace(body, "preferred", CHOOSER, (!old.is_empty()).then_some(old));
                next = next.replace(
                    "# AmpleFile preview added the following FileChooser preference.\n",
                    "",
                );
                if next
                    .strip_prefix(COPY)
                    .is_some_and(|s| s == base || (base.is_empty() && s == "[preferred]\n"))
                    && path.try_exists()?
                {
                    fs::remove_file(path)?;
                } else {
                    write(&path, next.as_bytes())?;
                }
            }
            for (p, _) in resources {
                if text(&p)?.is_some_and(|s| s.starts_with(OWN)) {
                    fs::remove_file(p)?;
                }
            }
            let _ = bus::reload();
        }
        Ok(())
    }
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
