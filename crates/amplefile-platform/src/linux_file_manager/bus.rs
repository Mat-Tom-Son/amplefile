use zbus::blocking::{Connection, fdo::DBusProxy};

pub(super) fn reload() -> zbus::Result<()> {
    Ok(DBusProxy::new(&Connection::session()?)?.reload_config()?)
}

pub(super) fn owner_pid() -> zbus::Result<Option<u32>> {
    let connection = Connection::session()?;
    let bus = DBusProxy::new(&connection)?;
    let owner = match bus.get_name_owner(super::show_files::FILE_MANAGER_BUS.try_into()?) {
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
