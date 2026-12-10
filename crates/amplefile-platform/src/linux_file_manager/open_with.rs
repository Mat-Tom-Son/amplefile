//! File-handler discovery is read-only. Launch accepts only an entry returned by
//! discovery or a path selected in the application's file picker.
mod children;
mod exec;
mod icons;

use super::{config::setting, desktop_entry};
use std::{
    collections::{HashSet, VecDeque},
    env, fs, io,
    io::Read,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const ENTRY: &str = "Desktop Entry";

#[derive(Clone)]
pub struct Application {
    pub label: String,
    pub icon: Option<PathBuf>,
    entry: PathBuf,
    pending_icon: Option<String>,
}

struct Handler {
    id: String,
    path: PathBuf,
    name: String,
    text: String,
}

struct Desktop {
    home: PathBuf,
    data: Vec<PathBuf>,
    config: Vec<PathBuf>,
    names: Vec<String>,
}

fn dirs(key: &str, fallback: &str) -> Vec<PathBuf> {
    env::split_paths(
        &env::var_os(key)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| fallback.into()),
    )
    .filter(|p| p.is_absolute())
    .collect()
}

impl Desktop {
    fn current() -> Self {
        let home = env::home_dir().unwrap_or_else(|| "/".into());
        let mut data = dirs("XDG_DATA_HOME", "");
        if data.is_empty() {
            data.push(home.join(".local/share"));
        }
        data.extend(dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share"));
        data.push(home.join(".local/share/flatpak/exports/share"));
        if data.iter().any(|dir| dir == Path::new("/usr/share")) {
            data.extend([
                "/var/lib/flatpak/exports/share".into(),
                "/var/lib/snapd/desktop".into(),
            ]);
        }
        let mut config = dirs("XDG_CONFIG_HOME", "");
        if config.is_empty() {
            config.push(home.join(".config"));
        }
        config.extend(dirs("XDG_CONFIG_DIRS", "/etc/xdg"));
        let names = env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .filter(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
            .map(str::to_owned)
            .collect();
        Self {
            home,
            data,
            config,
            names,
        }
    }

    fn associations(&self) -> Vec<String> {
        self.config
            .iter()
            .cloned()
            .chain(self.data.iter().map(|p| p.join("applications")))
            .flat_map(|dir| {
                self.names
                    .iter()
                    .map(|s| dir.join(format!("{}-mimeapps.list", s.to_ascii_lowercase())))
                    .chain([dir.join("mimeapps.list")])
                    .chain(
                        self.data
                            .iter()
                            .any(|base| base.join("applications") == dir)
                            .then(|| dir.join("defaults.list")),
                    )
                    .filter_map(|path| read_text(&path, 1024 * 1024))
                    .collect::<Vec<_>>()
            })
            .collect()
    }
}

fn read_text(path: &Path, limit: usize) -> Option<String> {
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(path)
        .ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    f.take(limit as u64 + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= limit)
        .then(|| String::from_utf8(bytes).ok())
        .flatten()
}

fn list(value: Option<&str>) -> impl Iterator<Item = &str> {
    value
        .unwrap_or_default()
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn find_executable(program: &Path) -> Option<PathBuf> {
    if program.is_absolute() {
        return executable(program).then(|| program.to_owned());
    }
    if program.components().count() != 1 {
        return None;
    }
    env::split_paths(&env::var_os("PATH")?)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(program))
        .find(|p| executable(p))
}

fn read_handler(id: String, path: PathBuf) -> Option<Handler> {
    let text = read_text(&path, 256 * 1024)?;
    let get = |key| setting(&text, ENTRY, key);
    if get("Hidden") == Some("true") {
        return None;
    }
    let name = desktop_entry::name(&text, desktop_entry::locale().as_deref())?;
    if get("Type") != Some("Application")
        || (get("Exec").is_none() && get("DBusActivatable") != Some("true"))
        || get("TryExec").is_some_and(|s| find_executable(Path::new(s)).is_none())
    {
        return None;
    }
    Some(Handler {
        id,
        path,
        name,
        text,
    })
}

fn entries(
    root: &Path,
    dir: &Path,
    depth: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<Handler>,
) {
    let mut children: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
    children.sort_by_key(|e| e.file_name());
    for child in children {
        let path = child.path();
        if child.file_type().is_ok_and(|t| t.is_dir()) && depth < 4 {
            entries(root, &path, depth + 1, seen, out);
        } else if let Some(relative) = path.strip_prefix(root).ok().and_then(Path::to_str) {
            let id = relative.replace('/', "-");
            if desktop_entry::valid_id(&id)
                && seen.insert(id.clone())
                && let Some(handler) = read_handler(id, path)
            {
                out.push(handler);
            }
        }
    }
}

fn read_only(mut command: Command) -> Option<String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(120);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                let mut text = String::new();
                child
                    .stdout
                    .take()?
                    .take(4096)
                    .read_to_string(&mut text)
                    .ok()?;
                return Some(text);
            }
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn mime_type(path: &Path, desktop: &Desktop) -> String {
    let mut command = Command::new("gio");
    command
        .args(["info", "-a", "standard::content-type"])
        .arg(path)
        .env("LC_ALL", "C");
    if let Some(info) = read_only(command)
        && let Some(mime) = info
            .lines()
            .find_map(|line| line.trim().strip_prefix("standard::content-type: "))
        && mime != "application/octet-stream"
    {
        return mime.into();
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    desktop
        .data
        .iter()
        .filter_map(|dir| read_text(&dir.join("mime/globs2"), 1024 * 1024))
        .flat_map(|db| {
            db.lines()
                .filter_map(|line| {
                    let mut fields = line.splitn(4, ':');
                    let weight: u32 = fields.next()?.parse().ok()?;
                    let mime = fields.next()?;
                    let pattern = fields.next()?;
                    let options = glob::MatchOptions {
                        case_sensitive: fields.next() == Some("cs"),
                        ..Default::default()
                    };
                    glob::Pattern::new(pattern)
                        .ok()?
                        .matches_with(name, options)
                        .then(|| ((weight, pattern.len()), mime.to_owned()))
                })
                .collect::<Vec<_>>()
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, mime)| mime)
        .unwrap_or_else(|| {
            mime_guess::from_path(path)
                .first_or_octet_stream()
                .essence_str()
                .into()
        })
}

fn lineage(mime: String, desktop: &Desktop) -> Vec<String> {
    let records = |name: &str| {
        desktop
            .data
            .iter()
            .filter_map(|d| read_text(&d.join("mime").join(name), 1024 * 1024))
            .flat_map(|db| {
                db.lines()
                    .filter_map(|line| {
                        let (from, to) = line.split_once(' ')?;
                        Some((from.to_owned(), to.trim().to_owned()))
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let aliases = records("aliases");
    let canonical = |name: &str| {
        aliases
            .iter()
            .find(|(from, _)| from == name)
            .map(|(_, to)| to.clone())
            .unwrap_or_else(|| name.to_owned())
    };
    let parents = records("subclasses");
    let canonical_mime = canonical(&mime);
    let mut pending = VecDeque::from([canonical_mime.clone()]);
    let mut ordered = Vec::new();
    if mime != canonical_mime {
        ordered.push(mime);
    }
    while let Some(kind) = pending.pop_front() {
        if ordered.len() >= 32 {
            break;
        }
        if !ordered.contains(&kind) {
            pending.extend(
                parents
                    .iter()
                    .filter(|(from, _)| *from == kind)
                    .map(|(_, to)| canonical(to)),
            );
            if kind.starts_with("text/") && kind != "text/plain" {
                pending.push_back("text/plain".into());
            }
            ordered.push(kind);
        }
    }
    if canonical_mime != "application/octet-stream" {
        ordered.retain(|mime| mime != "application/octet-stream");
    }
    ordered
}

fn shown_on_desktop(entry: &str, desktops: &[String]) -> bool {
    let only = setting(entry, ENTRY, "OnlyShowIn");
    let excluded = setting(entry, ENTRY, "NotShowIn");
    for desktop in desktops {
        if list(only).any(|s| s == desktop) {
            return true;
        }
        if list(excluded).any(|s| s == desktop) {
            return false;
        }
    }
    only.is_none()
}

fn associated(desktop: &Desktop, mime: String) -> (Option<String>, Vec<Handler>) {
    let mut handlers = Vec::new();
    let mut seen = HashSet::new();
    for base in &desktop.data {
        let dir = base.join("applications");
        entries(&dir, &dir, 0, &mut seen, &mut handlers);
    }
    let lists = desktop.associations();
    let shown = |app: &Handler| {
        setting(&app.text, ENTRY, "NoDisplay") != Some("true")
            && shown_on_desktop(&app.text, &desktop.names)
    };
    let mut default = None;
    let mut ids = Vec::new();
    for kind in lineage(mime, desktop) {
        let mut removed = HashSet::new();
        let mut add = |id: &str| {
            if !ids.iter().any(|v| v == id) {
                ids.push(id.to_owned());
            }
        };
        for list_text in &lists {
            let group = |group| list(setting(list_text, group, &kind));
            if default.is_none() {
                default = group("Default Applications")
                    .find(|id| {
                        !removed.contains(id)
                            && handlers.iter().any(|app| {
                                app.id == *id && shown_on_desktop(&app.text, &desktop.names)
                            })
                    })
                    .map(str::to_owned);
            }
            for id in group("Added Associations").filter(|id| !removed.contains(id)) {
                add(id);
            }
            removed.extend(group("Removed Associations"));
        }
        for app in &handlers {
            if !removed.contains(app.id.as_str())
                && list(setting(&app.text, ENTRY, "MimeType")).any(|m| m == kind)
            {
                add(&app.id);
            }
        }
    }
    ids.retain(|id| handlers.iter().any(|app| app.id == *id && shown(app)));
    let default = default.or_else(|| ids.first().cloned());
    if let Some(id) = &default {
        ids.retain(|v| v != id);
        ids.insert(0, id.clone());
    }
    let apps = ids
        .into_iter()
        .filter_map(|id| {
            let index = handlers.iter().position(|app| app.id == id)?;
            Some(handlers.remove(index))
        })
        .collect();
    (default, apps)
}

pub fn applications(path: &Path) -> Vec<Application> {
    applications_for_mime(&file_mime_type(path))
}

pub fn file_mime_type(path: &Path) -> String {
    mime_type(path, &Desktop::current())
}

/// XDG locations whose changes can affect the chooser. The flag denotes
/// application directories, which may contain nested desktop entries.
pub fn discovery_locations() -> Vec<(PathBuf, bool)> {
    let desktop = Desktop::current();
    desktop
        .data
        .iter()
        .flat_map(|base| {
            [
                (base.join("applications"), true),
                (base.join("mime"), false),
            ]
        })
        .chain(desktop.config.into_iter().map(|base| (base, false)))
        .collect()
}

pub fn applications_for_mime(mime: &str) -> Vec<Application> {
    let desktop = Desktop::current();
    let mut apps = application_entries(&desktop, mime);
    resolve_icons(&desktop, &mut apps);
    apps
}

pub fn application_entries_for_mime(mime: &str) -> Vec<Application> {
    application_entries(&Desktop::current(), mime)
}

fn application_entries(desktop: &Desktop, mime: &str) -> Vec<Application> {
    let (default, apps) = associated(desktop, mime.to_owned());
    apps.iter()
        .map(|app| {
            let mut label = app.name.clone();
            if apps.iter().filter(|other| other.name == app.name).count() > 1 {
                let qualifier = if app.path.starts_with("/var/lib/snapd/desktop") {
                    "Snap"
                } else if app.path.starts_with("/var/lib/flatpak")
                    || app
                        .path
                        .starts_with(desktop.home.join(".local/share/flatpak"))
                {
                    "Flatpak"
                } else {
                    app.id.trim_end_matches(".desktop")
                };
                label.push_str(&format!(" ({qualifier})"));
            }
            if default.as_ref() == Some(&app.id) {
                label.push_str(" (Default)");
            }
            Application {
                label,
                icon: None,
                pending_icon: setting(&app.text, ENTRY, "Icon").map(str::to_owned),
                entry: app.path.clone(),
            }
        })
        .collect()
}

pub fn resume_icon_resolution(apps: &mut std::sync::Arc<[Application]>) {
    if apps.iter().any(|app| app.pending_icon.is_some()) {
        resolve_icons(&Desktop::current(), std::sync::Arc::make_mut(apps));
    }
}

fn resolve_icons(desktop: &Desktop, apps: &mut [Application]) {
    if !apps.iter().any(|app| app.pending_icon.is_some()) {
        return;
    }
    let theme = icons::Theme::current(desktop);
    let started = Instant::now();
    fill_icons(
        apps,
        || started.elapsed() < Duration::from_millis(400),
        |icon| theme.icon(icon),
    );
}

fn fill_icons(
    apps: &mut [Application],
    mut within_budget: impl FnMut() -> bool,
    lookup: impl Fn(&str) -> Option<PathBuf>,
) {
    for app in apps.iter_mut().filter(|app| app.pending_icon.is_some()) {
        if !within_budget() {
            break;
        }
        app.icon = app.pending_icon.take().as_deref().and_then(&lookup);
    }
}

pub fn launch(app: &Application, file: &Path) -> crate::PlatformResult<()> {
    launch_entry(&app.entry, file)
}

pub fn launch_picked(path: &Path, file: &Path) -> crate::PlatformResult<()> {
    if path.extension().is_some_and(|ext| ext == "desktop") {
        return launch_entry(path, file);
    }
    let label = path
        .file_stem()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    check_file(file)?;
    if !path.is_absolute() || !executable(path) {
        return Err(open_error(&label, None).into());
    }
    spawn_picked(launch_command(path).arg(file), &label)
}

fn spawn_picked(command: &mut Command, name: &str) -> crate::PlatformResult<()> {
    let reaper = children::reaper().map_err(|e| open_error(name, Some(e.into())))?;
    let child = command.spawn().map_err(|e| open_error(name, Some(e)))?;
    if let Err(mut failed) = reaper.send(child) {
        let _ = failed.0.wait();
    }
    Ok(())
}

fn check_file(file: &Path) -> crate::PlatformResult<()> {
    if !file.is_absolute() || !file.is_file() {
        return Err(crate::PlatformError::failure(
            "Choose a file that is still available.",
        ));
    }
    Ok(())
}

fn open_error(name: &str, error: Option<io::Error>) -> io::Error {
    let mut message = format!("Couldn't open with {name}.");
    if let Some(error) = error {
        message.push(' ');
        message.push_str(&error.to_string());
    }
    io::Error::other(message)
}

fn launch_entry(path: &Path, file: &Path) -> crate::PlatformResult<()> {
    check_file(file)?;
    let app = path
        .is_absolute()
        .then(|| read_handler(String::new(), path.into()))
        .flatten()
        .ok_or_else(|| io::Error::other("That file isn't an app AmpleFile can start."))?;
    if let Some(gio) = find_executable(Path::new("gio")) {
        let status = launch_command(&gio)
            .arg("launch")
            .arg(&app.path)
            .arg(file)
            .status()
            .map_err(|e| open_error(&app.name, Some(e)))?;
        return if status.success() {
            Ok(())
        } else {
            Err(open_error(&app.name, None).into())
        };
    }
    let args = exec::arguments(&app, file).map_err(|e| open_error(&app.name, Some(e.into())))?;
    let Some((program, rest)) = args.split_first() else {
        return Err(open_error(&app.name, None).into());
    };
    let mut command = if setting(&app.text, ENTRY, "Terminal") == Some("true") {
        let terminal = find_executable(Path::new("xdg-terminal-exec")).ok_or_else(|| {
            open_error(&app.name, Some(io::Error::other(format!(
                "{} runs in a terminal, and no terminal launcher (gio or xdg-terminal-exec) is available.", app.name
            ))))
        })?;
        let mut command = launch_command(&terminal);
        command.args(args);
        command
    } else {
        let mut command = launch_command(Path::new(program));
        command.args(rest);
        command
    };
    if let Some(directory) = setting(&app.text, ENTRY, "Path")
        .map(Path::new)
        .filter(|p| p.is_absolute())
    {
        command.current_dir(directory);
    }
    spawn_picked(&mut command, &app.name)
}

pub(crate) fn launch_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(home) = env::home_dir() {
        command.current_dir(home);
    }
    if let Some(desktop) = env::var_os("ORIGINAL_XDG_CURRENT_DESKTOP") {
        command.env("XDG_CURRENT_DESKTOP", desktop);
    }
    for key in [
        "ORIGINAL_XDG_CURRENT_DESKTOP",
        "CHROME_DESKTOP",
        "NO_AT_BRIDGE",
        "GDK_BACKEND",
        "ELECTRON_RUN_AS_NODE",
        "ELECTRON_NO_ATTACH_CONSOLE",
        "GIO_LAUNCHED_DESKTOP_FILE",
        "GIO_LAUNCHED_DESKTOP_FILE_PID",
    ] {
        command.env_remove(key);
    }
    command
}

#[cfg(test)]
mod icon_budget_tests {
    use super::*;

    #[test]
    fn a_later_discovery_pass_resolves_icons_skipped_by_the_first() {
        let mut apps = ["absent", "vector"].map(|name| Application {
            label: name.into(),
            icon: None,
            entry: PathBuf::default(),
            pending_icon: Some(name.into()),
        });
        let mut budget = [true, false].into_iter();
        fill_icons(
            &mut apps,
            || budget.next().unwrap(),
            |name| {
                assert_eq!(name, "absent");
                None
            },
        );
        assert!(apps.iter().all(|app| app.icon.is_none()));
        fill_icons(
            &mut apps,
            || true,
            |name| {
                assert_eq!(name, "vector");
                Some(PathBuf::from("vector.svg"))
            },
        );
        assert_eq!(apps[1].icon.as_deref(), Some(Path::new("vector.svg")));
    }
}
