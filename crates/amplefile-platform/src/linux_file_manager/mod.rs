//! Per-user XDG preferences. Package installation changes no desktop defaults.
//! Each setting has its own ownership marker and independent restoration path.
mod bus;
mod config;
mod desktop_entry;
pub mod open_with;
pub mod picker;
use base64::{Engine as _, engine::general_purpose::STANDARD};
pub use bus::OpenTarget;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zbus::blocking::Connection;
pub const DESKTOP_ID: &str = "com.amplefile.desktop.rust-development.desktop";
const NAME: &str = "org.freedesktop.FileManager1";
const PICKER: &str = "org.freedesktop.impl.portal.desktop.amplefile";
const CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const MARK: &str = "# Written by AmpleFile";
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Setting {
    ShowFiles,
    OpenFolders,
    FilePicker,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub show_files: bool,
    pub show_files_state: String,
    pub show_files_other: Option<String>,
    pub open_folders: bool,
    pub open_folders_available: bool,
    pub folder_handler: Option<String>,
    pub folder_handler_name: Option<String>,
    pub previous_folder_handler_name: Option<String>,
    pub file_picker: bool,
}
struct Inner {
    launcher: PathBuf,
    paths: config::Paths,
    on_open: Arc<dyn Fn(Vec<OpenTarget>) + Send + Sync>,
    service: Mutex<Option<Connection>>,
    changing: Mutex<()>,
}
#[derive(Clone)]
pub struct LinuxFileManager(Arc<Inner>);
fn problem(v: impl ToString) -> io::Error {
    io::Error::other(v.to_string())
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
impl LinuxFileManager {
    pub fn open(
        launcher: &Path,
        profile: &Path,
        on_open: impl Fn(Vec<OpenTarget>) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let launcher = launcher.canonicalize()?;
        let this = Self(Arc::new(Inner {
            launcher,
            paths: config::Paths::new(profile)?,
            on_open: Arc::new(on_open),
            service: Mutex::default(),
            changing: Mutex::default(),
        }));
        if this.show_on()? {
            let _ = this.connect();
        }
        Ok(this)
    }
    fn activation(&self) -> PathBuf {
        self.0
            .paths
            .data
            .join("dbus-1/services/org.freedesktop.FileManager1.service")
    }
    fn show_on(&self) -> io::Result<bool> {
        let Some(body) = config::read(&self.activation(), 128 * 1024)? else {
            return Ok(false);
        };
        let text = String::from_utf8_lossy(&body);
        Ok(text.starts_with(MARK)
            && text.lines().any(|l| {
                l.strip_prefix("Exec=").is_some_and(|v| {
                    quote(&self.0.launcher).is_ok_and(|s| v == s)
                        || v.trim_matches('\'') == self.0.launcher.to_string_lossy()
                })
            }))
    }
    fn connect(&self) -> io::Result<()> {
        let mut slot = self.0.service.lock().map_err(problem)?;
        if slot.is_none() {
            *slot = Some(bus::start(self.0.on_open.clone()).map_err(problem)?);
        }
        Ok(())
    }
    pub fn status(&self) -> io::Result<Status> {
        let on = self.show_on()?;
        let activation = config::read(&self.activation(), 128 * 1024)?
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        let owned = activation
            .as_deref()
            .is_some_and(|body| body.starts_with(MARK));
        let other = activation
            .as_deref()
            .and_then(|body| {
                if owned {
                    let encoded = body
                        .lines()
                        .find_map(|line| line.strip_prefix("# amplefile-replaced: "))?;
                    let bytes = STANDARD.decode(encoded.trim()).ok()?;
                    service_program(&String::from_utf8_lossy(&bytes))
                } else {
                    service_program(body)
                }
            })
            .or_else(|| self.0.paths.system_file_manager());
        let show_files_state = if on {
            match self.connect() {
                Err(e) => format!("Unavailable: {e}"),
                Ok(()) => {
                    let s = self.0.service.lock().map_err(problem)?;
                    if s.as_ref().is_some_and(bus::owns_name) {
                        "Ready".into()
                    } else {
                        "Waiting for the current file manager to close".into()
                    }
                }
            }
        } else if owned {
            "Elsewhere".into()
        } else {
            "Off".into()
        };
        let handler = self.0.paths.handler()?;
        let open_folders = handler.as_deref() == Some(DESKTOP_ID);
        let folder_handler_name = handler
            .as_deref()
            .and_then(|id| self.0.paths.handler_name(id));
        let previous_folder_handler_name = if open_folders {
            self.0
                .paths
                .previous_handler()
                .as_deref()
                .and_then(|id| self.0.paths.handler_name(id))
        } else {
            None
        };
        Ok(Status {
            show_files: on,
            show_files_state,
            show_files_other: other,
            open_folders,
            open_folders_available: open_folders || self.0.paths.can_open_folders(),
            folder_handler_name,
            previous_folder_handler_name,
            folder_handler: handler,
            file_picker: self.0.paths.picker_enabled()?,
        })
    }
    pub fn set(&self, setting: Setting, enabled: bool) -> io::Result<Status> {
        let _guard = self.0.changing.lock().map_err(problem)?;
        let _file = self.0.paths.lock()?;
        match setting {
            Setting::OpenFolders => self.0.paths.folder(enabled)?,
            Setting::FilePicker => self.0.paths.picker(enabled, &self.0.launcher)?,
            Setting::ShowFiles => {
                let path = self.activation();
                let old = config::read(&path, 128 * 1024)?;
                let text = old.as_ref().map(|v| String::from_utf8_lossy(v));
                let ours = text.as_ref().is_some_and(|v| v.starts_with(MARK));
                let original = if ours {
                    text.as_deref()
                        .and_then(|v| {
                            v.lines()
                                .find_map(|l| l.strip_prefix("# amplefile-replaced: "))
                        })
                        .map(|v| STANDARD.decode(v.trim()).map_err(problem))
                        .transpose()?
                } else {
                    old
                };
                if enabled {
                    let replaced = original
                        .map(|b| format!("# amplefile-replaced: {}\n", STANDARD.encode(b)))
                        .unwrap_or_default();
                    config::write(&path,format!("{MARK} for Settings → File Manager → Show Files from Other Apps.\n# Turning that off restores the previous service.\n{replaced}[D-BUS Service]\nName={NAME}\nExec={}\n",quote(&self.0.launcher)?).as_bytes())?;
                    let _ = self.connect();
                } else {
                    if ours && self.show_on()? {
                        match original {
                            Some(bytes) => config::write(&path, &bytes)?,
                            None => fs::remove_file(path)?,
                        }
                    }
                    if let Some(conn) = self.0.service.lock().map_err(problem)?.take() {
                        let _ = conn.release_name(NAME);
                    }
                }
                let _ = bus::reload();
            }
        }
        self.status()
    }
}

fn service_program(body: &str) -> Option<String> {
    let exec = config::setting(body, "D-BUS Service", "Exec")?;
    let program = match exec.chars().next() {
        Some(quote @ ('\'' | '"')) => exec[1..].split_once(quote)?.0,
        _ => exec.split_ascii_whitespace().next()?,
    };
    let name = Path::new(program).file_name()?.to_str()?;
    Some(
        match name {
            "nautilus" => "Files",
            "dolphin" => "Dolphin",
            "thunar" => "Thunar",
            "nemo" => "Nemo",
            "pcmanfm" => "PCManFM",
            "caja" => "Caja",
            name => name,
        }
        .to_owned(),
    )
}
