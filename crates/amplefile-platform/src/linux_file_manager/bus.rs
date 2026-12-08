use zbus::blocking::{Connection, fdo::DBusProxy};

pub(super) fn reload() -> zbus::Result<()> {
    Ok(DBusProxy::new(&Connection::session()?)?.reload_config()?)
}
