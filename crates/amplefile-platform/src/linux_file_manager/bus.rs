use super::show_files::FILE_MANAGER_BUS;
use crate::OpenTarget;
use std::{path::PathBuf, sync::Arc};
use zbus::{
    blocking::{Connection, fdo::DBusProxy},
    fdo,
};

pub type OpenFiles = Arc<dyn Fn(Vec<OpenTarget>) + Send + Sync>;

struct FileManager(OpenFiles);

fn file_uri(uri: &str) -> Option<PathBuf> {
    if uri.len() > 4096 || uri.chars().any(char::is_control) {
        return None;
    }
    let url = url::Url::parse(uri).ok()?;
    if url.query().is_some() || url.fragment().is_some() {
        return None;
    }
    url.to_file_path().ok()
}

impl FileManager {
    fn open(&self, uris: Vec<String>, reveal: bool) {
        let targets =
            OpenTarget::grouped(uris.iter().take(64).filter_map(|uri| file_uri(uri)), reveal);
        if !targets.is_empty() {
            (self.0)(targets);
        }
    }
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl FileManager {
    fn show_folders(&self, uris: Vec<String>, _startup_id: &str) {
        self.open(uris, false);
    }

    fn show_items(&self, uris: Vec<String>, _startup_id: &str) {
        self.open(uris, true);
    }

    fn show_item_properties(&self, uris: Vec<String>, _startup_id: &str) {
        self.open(uris, true);
    }
}

pub(super) fn answer(open: OpenFiles) -> zbus::Result<Connection> {
    let connection = Connection::session()?;
    connection
        .object_server()
        .at("/org/freedesktop/FileManager1", FileManager(open))?;
    // Queue behind the current file manager without replacing its bus name.
    connection.request_name_with_flags(FILE_MANAGER_BUS, Default::default())?;
    Ok(connection)
}

pub(super) fn reload() -> zbus::Result<()> {
    Ok(DBusProxy::new(&Connection::session()?)?.reload_config()?)
}

pub(super) fn owner_pid() -> zbus::Result<Option<u32>> {
    let connection = Connection::session()?;
    let bus = DBusProxy::new(&connection)?;
    let owner = match bus.get_name_owner(FILE_MANAGER_BUS.try_into()?) {
        Ok(owner) => owner,
        Err(zbus::fdo::Error::NameHasNoOwner(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    match bus.get_connection_unix_process_id(owner.into()) {
        Ok(pid) => Ok(Some(pid)),
        Err(zbus::fdo::Error::NameHasNoOwner(_)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}
