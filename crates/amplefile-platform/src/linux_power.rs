//! Desktop power policy uses logind's file-descriptor lifetime.
use std::{io, time::Duration};
use zbus::{
    blocking::{Proxy, connection::Builder},
    zvariant::OwnedFd,
};

const LOGIN: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";

pub fn inhibit_idle_sleep() -> io::Result<OwnedFd> {
    let connection = Builder::system()
        .map_err(io::Error::other)?
        .method_timeout(Duration::from_secs(2))
        .build()
        .map_err(io::Error::other)?;
    let manager = Proxy::new(&connection, LOGIN, PATH, MANAGER).map_err(io::Error::other)?;
    // Block idle-triggered suspension and keep an explicit Suspend action
    // available to the person via the desktop's usual confirmation.
    manager
        .call(
            "Inhibit",
            &(
                "idle:sleep",
                "AmpleFile",
                "AmpleFile is working on a task",
                "block",
            ),
        )
        .map_err(io::Error::other)
}

pub fn watch_shutdown(notify: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name("AmpleFile System Shutdown".into())
        .spawn(move || {
            let Ok(connection) = zbus::blocking::Connection::system() else {
                return;
            };
            let Ok(manager) = Proxy::new(&connection, LOGIN, PATH, MANAGER) else {
                return;
            };
            let Ok(signals) = manager.receive_signal("PrepareForShutdown") else {
                return;
            };
            for signal in signals {
                if signal.body().deserialize::<bool>().ok() == Some(true) {
                    notify();
                    break;
                }
            }
        })?;
    Ok(())
}
