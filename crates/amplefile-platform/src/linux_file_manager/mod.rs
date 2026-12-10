//! Per-user XDG preferences. Package installation changes no desktop defaults.
//! Each setting has its own ownership marker and independent restoration path.
mod bus;
mod config;
mod desktop_entry;
mod legacy;
pub mod open_with;
pub mod picker;
mod show_files;
use crate::identity::CLI_COMMAND as PICKER_ID;
pub use crate::identity::DESKTOP_ENTRY as DESKTOP_ID;
pub use crate::identity::PICKER_BUS;
use crate::identity::{
    RELEASE_CLI_COMMAND as RELEASE_PICKER_ID, RELEASE_DESKTOP_ENTRY as RELEASE_DESKTOP_ID,
};
pub use bus::OpenFiles;
use serde::{Deserialize, Serialize};
pub use show_files::{ShowFiles, ShowFilesState};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
const CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Setting {
    OpenFolders,
    FilePicker,
    ShowFiles,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub open_folders: bool,
    pub open_folders_available: bool,
    pub folder_handler: Option<String>,
    pub folder_handler_name: Option<String>,
    pub previous_folder_handler_name: Option<String>,
    pub show_files: ShowFiles,
    pub file_picker: bool,
    pub file_picker_available: bool,
    pub file_picker_behind_release: bool,
}
struct Inner {
    launcher: PathBuf,
    paths: config::Paths,
    changing: Mutex<()>,
    open_files: Option<OpenFiles>,
    file_manager_bus: Mutex<Option<zbus::blocking::Connection>>,
}
#[derive(Clone)]
pub struct LinuxFileManager(Arc<Inner>);
fn problem(v: impl ToString) -> io::Error {
    io::Error::other(v.to_string())
}
impl LinuxFileManager {
    pub fn open(launcher: &Path, profile: &Path) -> crate::PlatformResult<Self> {
        Self::open_with_file_manager(launcher, profile, None)
    }

    pub fn open_with_file_manager(
        launcher: &Path,
        profile: &Path,
        open_files: Option<OpenFiles>,
    ) -> crate::PlatformResult<Self> {
        let resolved = launcher.canonicalize()?;
        let launcher = if launcher == Path::new(crate::identity::INSTALLED_DESKTOP) {
            launcher.to_owned()
        } else {
            resolved
        };
        let this = Self(Arc::new(Inner {
            launcher,
            paths: config::Paths::new(profile)?,
            changing: Mutex::default(),
            open_files: open_files.filter(|_| crate::identity::RELEASED_LINUX),
            file_manager_bus: Mutex::default(),
        }));
        for cleanup in [
            legacy::file_manager(&this.0.paths.data, &this.0.launcher),
            legacy::private_file_reveal(&this.0.paths.data),
            if crate::identity::RELEASED_LINUX {
                this.0
                    .paths
                    .retire_released_picker_overrides(&this.0.launcher)
            } else {
                legacy::picker(&this.0.paths, &this.0.launcher)
            },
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
        if let Err(error) = this.update_file_manager_bus() {
            eprintln!("Could not open the File Manager service: {error}");
        }
        Ok(this)
    }

    fn update_file_manager_bus(&self) -> crate::PlatformResult<()> {
        let Some(open_files) = &self.0.open_files else {
            return Ok(());
        };
        // Construction or the setting writer serializes this change. Keep
        // the cache guard short while D-Bus takes or releases the service name.
        if show_files::enabled(&self.0.paths, &self.0.launcher) {
            if self.0.file_manager_bus.lock().map_err(problem)?.is_none() {
                let connection = bus::answer(open_files.clone()).map_err(problem)?;
                *self.0.file_manager_bus.lock().map_err(problem)? = Some(connection);
            }
        } else {
            let connection = self.0.file_manager_bus.lock().map_err(problem)?.take();
            if let Some(connection) = connection {
                connection
                    .release_name(show_files::FILE_MANAGER_BUS)
                    .map_err(problem)?;
            }
        }
        Ok(())
    }

    pub fn status(&self) -> io::Result<Status> {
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
            open_folders,
            open_folders_available: open_folders
                || self.0.paths.can_set_folder_default(handler.as_deref())?,
            folder_handler_name,
            previous_folder_handler_name,
            folder_handler: handler,
            show_files: show_files::read(
                &self.0.paths,
                self.0
                    .open_files
                    .as_ref()
                    .map(|_| self.0.launcher.as_path()),
            ),
            file_picker: picker.enabled,
            file_picker_available: picker.available,
            file_picker_behind_release: picker.behind_release,
        })
    }
    pub fn set(&self, setting: Setting, enabled: bool) -> crate::PlatformResult<Status> {
        let _guard = self.0.changing.lock().map_err(problem)?;
        let _file = self.0.paths.lock()?;
        match setting {
            Setting::OpenFolders => self.0.paths.folder(enabled)?,
            Setting::FilePicker => {
                if !enabled && !crate::identity::RELEASED_LINUX {
                    legacy::picker(&self.0.paths, &self.0.launcher)?;
                }
                self.0.paths.picker(enabled, &self.0.launcher)?;
            }
            Setting::ShowFiles => {
                if self.0.open_files.is_none() {
                    return Err(problem("Change this setting in the released AmpleFile.").into());
                }
                if show_files::set(&self.0.paths, &self.0.launcher, enabled)? {
                    let _ = bus::reload();
                }
                self.update_file_manager_bus()?;
            }
        }
        self.status().map_err(Into::into)
    }
}
