//! logind emits PrepareForSleep before freezing user processes and again
//! after wake. A private bus connection scopes the listener to this host.
use std::{io, thread};
use zbus::blocking::{Connection, Proxy};

pub struct PowerWatch {
    connection: Connection,
    thread: Option<thread::JoinHandle<()>>,
}

impl PowerWatch {
    pub(crate) fn start(change: impl Fn(bool) + Send + 'static) -> crate::EngineResult<Self> {
        let connection = Connection::system().map_err(io::Error::other)?;
        let listener = connection.clone();
        let thread = thread::Builder::new()
            .name("amplefile-automation-power".into())
            .spawn(move || {
                let Ok(manager) = Proxy::new(
                    &listener,
                    "org.freedesktop.login1",
                    "/org/freedesktop/login1",
                    "org.freedesktop.login1.Manager",
                ) else {
                    return;
                };
                let Ok(events) = manager.receive_signal("PrepareForSleep") else {
                    return;
                };
                for signal in events {
                    if let Ok(sleeping) = signal.body().deserialize::<bool>() {
                        change(sleeping);
                    }
                }
            })?;
        Ok(Self {
            connection,
            thread: Some(thread),
        })
    }
}

impl Drop for PowerWatch {
    fn drop(&mut self) {
        let _ = self.connection.clone().close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
