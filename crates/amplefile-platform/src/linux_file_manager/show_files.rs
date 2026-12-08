//! Observe the user's existing FileManager1 service without activating it.
use super::{bus, config};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

pub(super) const FILE_MANAGER_BUS: &str = "org.freedesktop.FileManager1";
pub(super) const REPLACED_MARK: &str = "# amplefile-replaced: ";
const SERVICE: &str = "org.freedesktop.FileManager1.service";
const MAX_SERVICE: u64 = 64 * 1024;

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

fn executable(body: &str) -> Option<PathBuf> {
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
    (quote.is_none() && !word.is_empty()).then(|| PathBuf::from(word))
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

fn replaced_program(service: &str) -> Option<String> {
    let original = service
        .lines()
        .find_map(|line| line.strip_prefix(REPLACED_MARK))?;
    let original = String::from_utf8(STANDARD.decode(original.trim()).ok()?).ok()?;
    name(&executable(&original)?)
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

pub(super) fn read(paths: &config::Paths) -> ShowFiles {
    let system = system_program(&paths.data_dirs);
    let mut status = ShowFiles {
        state: ShowFilesState::Off,
        system,
        replaced: None,
        custom: None,
    };
    let Some(body) = service_text(&paths.data.join("dbus-1/services").join(SERVICE)) else {
        return status;
    };
    let Some(program) = executable(&body).filter(|_| is_file_manager(&body)) else {
        return status;
    };
    if !body
        .lines()
        .any(|line| line.starts_with("# Written by AmpleFile"))
    {
        status.custom = name(&program);
        return status;
    }
    status.replaced = replaced_program(&body);
    status.state = match program.canonicalize() {
        Ok(installed) if installed.is_file() => live_state(&program, &installed),
        _ => ShowFilesState::Elsewhere(program),
    };
    status
}
