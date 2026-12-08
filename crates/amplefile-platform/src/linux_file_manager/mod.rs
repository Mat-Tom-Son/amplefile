//! Per-user XDG preferences. Package installation changes no desktop defaults.
//! Each setting has its own ownership marker and independent restoration path.
mod bus;
mod config;
mod desktop_entry;
mod legacy;
pub mod open_with;
pub mod picker;
pub use crate::OpenTarget;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zbus::blocking::Connection;
pub const DESKTOP_ID: &str = "com.amplefile.desktop.rust-development.desktop";
pub const FILE_REVEAL_BUS: &str = "com.amplefile.desktop.rust-development.FileManager1";
pub const PICKER_BUS: &str = "org.freedesktop.impl.portal.desktop.amplefile_native";
const RELEASE_PICKER_ID: &str = "amplefile";
const PICKER_ID: &str = "amplefile-native";
const RELEASE_DESKTOP_ID: &str = "amplefile-desktop.desktop";
const CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const MARK: &str = "# com.amplefile.desktop.rust-development FileManager1\n";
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
    pub open_folders: bool,
    pub open_folders_available: bool,
    pub folder_handler: Option<String>,
    pub folder_handler_name: Option<String>,
    pub previous_folder_handler_name: Option<String>,
    pub file_picker: bool,
    pub file_picker_available: bool,
    pub file_picker_behind_release: bool,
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
        for cleanup in [
            legacy::file_manager(&this.0.paths.data, &this.0.launcher),
            legacy::picker(&this.0.paths, &this.0.launcher),
        ] {
            match cleanup {
                Ok(true) => {
                    let _ = bus::reload();
                }
                Ok(false) => {}
                Err(error) => {
                    eprintln!("Could not clean up a legacy preview integration entry: {error}")
                }
            }
        }
        if this.show_on()? {
            let _ = this.connect();
        }
        Ok(this)
    }
    fn activation(&self) -> PathBuf {
        self.0
            .paths
            .data
            .join(format!("dbus-1/services/{FILE_REVEAL_BUS}.service"))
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
        } else if activation.is_some() && !owned {
            "Unavailable: another installation owns the preview service.".into()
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
        let picker = self.0.paths.picker_status(&self.0.launcher)?;
        Ok(Status {
            show_files: on,
            show_files_state,
            open_folders,
            open_folders_available: open_folders
                || self.0.paths.can_set_folder_default(handler.as_deref())?,
            folder_handler_name,
            previous_folder_handler_name,
            folder_handler: handler,
            file_picker: picker.enabled,
            file_picker_available: picker.available,
            file_picker_behind_release: picker.behind_release,
        })
    }
    pub fn set(&self, setting: Setting, enabled: bool) -> io::Result<Status> {
        let _guard = self.0.changing.lock().map_err(problem)?;
        let _file = self.0.paths.lock()?;
        match setting {
            Setting::OpenFolders => self.0.paths.folder(enabled)?,
            Setting::FilePicker => {
                if !enabled {
                    legacy::picker(&self.0.paths, &self.0.launcher)?;
                }
                self.0.paths.picker(enabled, &self.0.launcher)?;
            }
            Setting::ShowFiles => {
                let path = self.activation();
                let old = config::read(&path, 128 * 1024)?;
                if enabled {
                    if old.is_some() && !self.show_on()? {
                        return Err(problem(
                            "Another installation owns the preview File Reveal entry.",
                        ));
                    }
                    let body = format!(
                        "{MARK}[D-BUS Service]\nName={FILE_REVEAL_BUS}\nExec={}\n",
                        quote(&self.0.launcher)?
                    );
                    config::write(&path, body.as_bytes())?;
                    let _ = self.connect();
                } else {
                    legacy::file_manager(&self.0.paths.data, &self.0.launcher)?;
                    if self.show_on()? {
                        fs::remove_file(path)?;
                    }
                    if let Some(conn) = self.0.service.lock().map_err(problem)?.take() {
                        let _ = conn.release_name(FILE_REVEAL_BUS);
                    }
                }
                let _ = bus::reload();
            }
        }
        self.status()
    }
}
