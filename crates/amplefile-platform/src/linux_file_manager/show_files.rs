//! Read and update the released application's XDG FileManager1 registration.
use super::{bus, config};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

pub(super) const FILE_MANAGER_BUS: &str = "org.freedesktop.FileManager1";
pub(super) const REPLACED_MARK: &str = "# amplefile-replaced: ";
const SERVICE: &str = "org.freedesktop.FileManager1.service";
const MAX_SERVICE: u64 = 128 * 1024;
const MARK: &str = "# Written by AmpleFile";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShowFilesState {
    Off,
    Answering,
    Starting,
    Waiting(Option<String>),
    Elsewhere(PathBuf),
    Unavailable,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowFiles {
    pub state: ShowFilesState,
    pub system: Option<String>,
    pub replaced: Option<String>,
    pub custom: Option<String>,
}

fn service_text(path: &Path) -> Option<String> {
    String::from_utf8(config::read(path, MAX_SERVICE).ok()??).ok()
}

fn command(body: &str) -> Option<(PathBuf, bool)> {
    let command = config::setting(body, "D-BUS Service", "Exec")?;
    let mut quote = None;
    let mut chars = command.chars();
    let mut word = String::new();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some(delimiter), ch) if ch == delimiter => quote = None,
            (None, '\'' | '"') => quote = Some(ch),
            (None, ch) if ch.is_whitespace() => break,
            (None | Some('"'), '\\') => word.push(chars.next()?),
            _ => word.push(ch),
        }
    }
    (quote.is_none() && !word.is_empty())
        .then(|| (PathBuf::from(word), chars.as_str().trim().is_empty()))
}

fn executable(body: &str) -> Option<PathBuf> {
    command(body).map(|(program, _)| program)
}

fn is_file_manager(body: &str) -> bool {
    config::setting(body, "D-BUS Service", "Name") == Some(FILE_MANAGER_BUS)
}

fn name(program: &Path) -> Option<String> {
    let file = program.file_name()?.to_str()?;
    Some(
        match file {
            "nautilus" => "Files",
            "dolphin" => "Dolphin",
            "nemo" => "Nemo",
            "thunar" => "Thunar",
            "caja" => "Caja",
            "pcmanfm-qt" => "PCManFM-Qt",
            "pcmanfm" => "PCManFM",
            "cosmic-files" => "COSMIC Files",
            file => file,
        }
        .into(),
    )
}

fn system_program(data_dirs: &[PathBuf]) -> Option<String> {
    data_dirs.iter().find_map(|data| {
        let services = data.join("dbus-1/services");
        let canonical = services.join(SERVICE);
        if let Some(body) = service_text(&canonical).filter(|body| is_file_manager(body)) {
            return executable(&body).and_then(|path| name(&path));
        }
        let mut candidates: Vec<_> = fs::read_dir(services)
            .ok()?
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "service"))
            .take(2_000)
            .map(|entry| entry.path())
            .collect();
        candidates.sort_unstable();
        let body = candidates
            .into_iter()
            .find_map(|path| service_text(&path).filter(|body| is_file_manager(body)))?;
        executable(&body).and_then(|path| name(&path))
    })
}

fn replaced_bytes(service: &str) -> Option<io::Result<Vec<u8>>> {
    let original = service
        .lines()
        .find_map(|line| line.strip_prefix(REPLACED_MARK))?;
    Some(STANDARD.decode(original.trim()).map_err(io::Error::other))
}

fn replaced_program(service: &str) -> Option<String> {
    let original = String::from_utf8(replaced_bytes(service)?.ok()?).ok()?;
    name(&executable(&original)?)
}

fn activation(paths: &config::Paths) -> PathBuf {
    paths.data.join("dbus-1/services").join(SERVICE)
}

fn ours(body: &str) -> bool {
    is_file_manager(body) && body.lines().any(|line| line.starts_with(MARK))
}

fn points_here(body: &str, launcher: &Path) -> bool {
    command(body).is_some_and(|(program, no_arguments)| no_arguments && program == launcher)
}

pub(super) fn enabled(paths: &config::Paths, launcher: &Path) -> bool {
    config::regular_text(&activation(paths))
        .is_ok_and(|body| body.is_some_and(|body| ours(&body) && points_here(&body, launcher)))
}

pub(super) fn set(paths: &config::Paths, launcher: &Path, enable: bool) -> io::Result<bool> {
    let path = activation(paths);
    match fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => {
            return Err(io::Error::other(
                "AmpleFile can't keep the existing File Manager service. Move it away and try again.",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let current = config::read(&path, MAX_SERVICE)?;
    let owned = current
        .as_deref()
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .filter(|body| ours(body));
    if !enable && !owned.is_some_and(|body| points_here(body, launcher)) {
        return Ok(false);
    }
    let previous = match owned {
        Some(body) => replaced_bytes(body).transpose()?,
        None => current,
    };
    if enable {
        let launcher = launcher
            .to_str()
            .filter(|path| !path.chars().any(char::is_control))
            .ok_or_else(|| {
                io::Error::other("AmpleFile can't use this path for its File Manager service.")
            })?;
        let quoted = launcher.replace('\\', "\\\\").replace('"', "\\\"");
        let mut body = format!(
            "{MARK} for Settings → File Manager → Show Files from Other Apps.\n\
             # Turning that off removes this file and puts back any file it replaced.\n"
        );
        if let Some(previous) = previous {
            body.push_str(&format!("{REPLACED_MARK}{}\n", STANDARD.encode(previous)));
        }
        body.push_str(&format!(
            "[D-BUS Service]\nName={FILE_MANAGER_BUS}\nExec=\"{quoted}\"\n"
        ));
        if body.len() as u64 > MAX_SERVICE {
            return Err(io::Error::other(
                "The existing File Manager service is too large to keep.",
            ));
        }
        config::write_entry(&path, body.as_bytes())?;
    } else if let Some(previous) = previous {
        config::write_entry(&path, &previous)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(true)
}

fn owner_image(proc: &Path, exe: &Path) -> Option<PathBuf> {
    if exe.file_name()? != "amplefile-desktop"
        || !exe
            .components()
            .any(|part| part.as_os_str().as_bytes().starts_with(b".mount_"))
    {
        return None;
    }
    let mut data = Vec::new();
    fs::File::open(proc.join("environ"))
        .ok()?
        .take(MAX_SERVICE)
        .read_to_end(&mut data)
        .ok()?;
    let image = data
        .split(|byte| *byte == 0)
        .find_map(|entry| entry.strip_prefix(b"APPIMAGE="))?;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(image)))
}

fn live_state(program: &Path, installed: &Path) -> ShowFilesState {
    let pid = match bus::owner_pid() {
        Ok(Some(pid)) => pid,
        Ok(None) => return ShowFilesState::Starting,
        Err(_) => return ShowFilesState::Unavailable,
    };
    let proc = PathBuf::from(format!("/proc/{pid}"));
    let Ok(exe) = fs::read_link(proc.join("exe")) else {
        return ShowFilesState::Waiting(None);
    };
    let image = owner_image(&proc, &exe);
    let owner = image.as_deref().unwrap_or(&exe);
    if owner == installed || owner.canonicalize().is_ok_and(|path| path == installed) {
        ShowFilesState::Answering
    } else if image.is_some()
        || exe
            .file_name()
            .is_some_and(|name| name == "amplefile-desktop")
    {
        ShowFilesState::Elsewhere(program.to_owned())
    } else {
        ShowFilesState::Waiting(name(&exe))
    }
}

pub(super) fn read(paths: &config::Paths, launcher: Option<&Path>) -> ShowFiles {
    let system = system_program(&paths.data_dirs);
    let mut status = ShowFiles {
        state: ShowFilesState::Off,
        system,
        replaced: None,
        custom: None,
    };
    let Some(body) = service_text(&activation(paths)) else {
        return status;
    };
    let Some(program) = executable(&body).filter(|_| is_file_manager(&body)) else {
        return status;
    };
    if !ours(&body) {
        status.custom = name(&program);
        return status;
    }
    status.replaced = replaced_program(&body);
    if launcher.is_some_and(|launcher| !points_here(&body, launcher)) {
        status.state = ShowFilesState::Elsewhere(program);
        return status;
    }
    status.state = match program.canonicalize() {
        Ok(installed) if installed.is_file() => live_state(&program, &installed),
        _ => ShowFilesState::Elsewhere(program),
    };
    status
}
