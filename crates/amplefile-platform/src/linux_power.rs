//! Desktop power policy uses logind's file-descriptor lifetime.
use futures_lite::{StreamExt, future};
use std::{io, sync::mpsc, time::Duration};
use zbus::{
    blocking::{Proxy, connection::Builder},
    proxy::MethodFlags,
    zvariant::{OwnedFd, OwnedObjectPath},
};

const LOGIN: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";

/// Query Power Profiles Daemon and each discharging supply on Linux. The
/// bounded D-Bus call also works when powerprofilesctl is absent.
pub fn pause_background_indexing() -> bool {
    if low_battery(std::path::Path::new("/sys/class/power_supply")) {
        return true;
    }
    let Ok(connection) = Builder::system()
        .and_then(|builder| builder.method_timeout(Duration::from_secs(2)).build())
    else {
        return false;
    };
    get_power_profile(&connection).as_deref() == Some("power-saver")
}

fn get_power_profile(connection: &zbus::blocking::Connection) -> Option<String> {
    for (service, path) in [
        (
            "org.freedesktop.UPower.PowerProfiles",
            "/org/freedesktop/UPower/PowerProfiles",
        ),
        ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
    ] {
        if let Ok(profile) = Proxy::new(connection, service, path, service)
            .and_then(|proxy| proxy.get_property("ActiveProfile"))
        {
            return Some(profile);
        }
    }
    None
}

fn low_battery(supplies: &std::path::Path) -> bool {
    let Ok(entries) = supplies.read_dir() else {
        return false;
    };
    entries.filter_map(Result::ok).any(|entry| {
        let path = entry.path();
        std::fs::read_to_string(path.join("status"))
            .is_ok_and(|status| status.trim() == "Discharging")
            && std::fs::read_to_string(path.join("capacity"))
                .is_ok_and(|value| value.trim().parse::<u8>().is_ok_and(|percent| percent < 20))
    })
}

#[derive(Default)]
pub struct SleepInhibitor {
    running: bool,
    descriptor: Option<OwnedFd>,
}

impl SleepInhibitor {
    pub fn update(&mut self, running_turns: usize) {
        let running = running_turns > 0;
        if running != self.running {
            self.descriptor = if running { inhibit_sleep().ok() } else { None };
            self.running = running;
        }
    }
}

fn inhibit_sleep() -> crate::PlatformResult<OwnedFd> {
    let connection = Builder::system()
        .map_err(io::Error::other)?
        .method_timeout(Duration::from_secs(2))
        .build()
        .map_err(io::Error::other)?;
    let manager = Proxy::new(&connection, LOGIN, PATH, MANAGER).map_err(io::Error::other)?;
    // logind's sleep block can affect explicit Suspend as well. A desktop
    // may give the person a way to override it.
    manager
        .call(
            "Inhibit",
            &(
                "sleep",
                crate::identity::PROFILE,
                "AmpleFile is working on a task",
                "block",
            ),
        )
        .map_err(crate::PlatformError::failure)
}

pub fn watch_shutdown(notify: impl FnOnce() + Send + 'static) -> crate::PlatformResult<()> {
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

pub type LogoutAcknowledgment = Box<dyn FnOnce() + Send>;

pub struct LogoutWatch {
    quit: async_channel::Sender<()>,
    finished: mpsc::Receiver<()>,
}

impl LogoutWatch {
    pub fn unregister(self) {
        self.quit.close();
        let _ = self.finished.recv_timeout(Duration::from_secs(2));
    }
}

/// GNOME asks first, then sends EndSession once logout is committed.
/// Keep the registered connection alive until the desktop has saved its session.
pub fn watch_logout(
    notify: impl FnOnce(LogoutAcknowledgment) + Send + 'static,
) -> crate::PlatformResult<LogoutWatch> {
    let (quit, quitting) = async_channel::bounded(1);
    let (done, finished) = mpsc::channel();
    std::thread::Builder::new()
        .name("AmpleFile Session End".into())
        .spawn(move || {
            let _ = future::block_on(session_end(notify, quitting));
            let _ = done.send(());
        })?;
    Ok(LogoutWatch { quit, finished })
}

async fn session_end(
    notify: impl FnOnce(LogoutAcknowledgment),
    quitting: async_channel::Receiver<()>,
) -> zbus::Result<()> {
    const SERVICE: &str = "org.gnome.SessionManager";
    const CLIENT: &str = "org.gnome.SessionManager.ClientPrivate";
    let connection = zbus::connection::Builder::session()?
        .method_timeout(Duration::from_secs(2))
        .build()
        .await?;
    let manager =
        zbus::Proxy::new(&connection, SERVICE, "/org/gnome/SessionManager", SERVICE).await?;
    let Some(path): Option<OwnedObjectPath> = manager
        .call_with_flags(
            "RegisterClient",
            MethodFlags::NoAutoStart.into(),
            &(crate::linux_file_manager::DESKTOP_ID, ""),
        )
        .await?
    else {
        return Ok(());
    };
    let client = zbus::Proxy::new_owned(connection, SERVICE, path.clone(), CLIENT).await?;
    let mut signals = client.receive_all_signals().await?;
    while let Some(signal) = future::or(
        async {
            let _ = quitting.recv().await;
            None
        },
        signals.next(),
    )
    .await
    {
        let header = signal.header();
        match header.member().map(|member| member.as_str()) {
            Some("QueryEndSession") => {
                client
                    .call::<_, _, ()>("EndSessionResponse", &(true, ""))
                    .await?
            }
            Some("EndSession") => {
                notify(Box::new(move || {
                    let _ = future::block_on(
                        client.call::<_, _, ()>("EndSessionResponse", &(true, "")),
                    );
                }));
                return Ok(());
            }
            Some("Stop") => {
                notify(Box::new(|| {}));
                return Ok(());
            }
            _ => {}
        }
    }
    manager.call("UnregisterClient", &(path,)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, io::Read, os::unix::net::UnixStream, process::Command, sync::mpsc};

    struct LoginManager(mpsc::Sender<UnixStream>);

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl LoginManager {
        fn inhibit(
            &self,
            what: &str,
            who: &str,
            why: &str,
            mode: &str,
        ) -> zbus::fdo::Result<OwnedFd> {
            assert_eq!(
                (what, who, why, mode),
                (
                    "sleep",
                    crate::identity::PROFILE,
                    "AmpleFile is working on a task",
                    "block",
                )
            );
            let (held, observed) =
                UnixStream::pair().map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
            self.0
                .send(observed)
                .map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
            Ok(OwnedFd::from(std::os::fd::OwnedFd::from(held)))
        }
    }

    #[test]
    fn first_running_turn_holds_logind_sleep_until_zero_turns() -> io::Result<()> {
        const CHILD: &str = "AMPLEFILE_TEST_PRIVATE_LOGIND";
        const TEST: &str =
            "linux_power::tests::first_running_turn_holds_logind_sleep_until_zero_turns";
        if env::var_os(CHILD).is_none() {
            let output = Command::new("dbus-run-session")
                .args([
                    "--",
                    "/bin/sh",
                    "-c",
                    "export DBUS_SYSTEM_BUS_ADDRESS=\"$DBUS_SESSION_BUS_ADDRESS\"; exec \"$@\"",
                    "private-logind",
                ])
                .arg(env::current_exe()?)
                .args(["--exact", TEST, "--nocapture"])
                .env(CHILD, "1")
                .output()?;
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return Ok(());
        }

        assert_eq!(
            env::var_os("DBUS_SESSION_BUS_ADDRESS"),
            env::var_os("DBUS_SYSTEM_BUS_ADDRESS")
        );
        let (send, receive) = mpsc::channel();
        let _manager = Builder::session()
            .unwrap()
            .name(LOGIN)
            .unwrap()
            .serve_at(PATH, LoginManager(send))
            .unwrap()
            .build()
            .unwrap();
        let mut inhibitor = SleepInhibitor::default();
        inhibitor.update(0);
        assert!(receive.try_recv().is_err());

        for _ in 0..2 {
            inhibitor.update(1);
            let mut observed = receive
                .recv_timeout(Duration::from_secs(2))
                .expect("first running turn takes a sleep inhibitor");
            observed.set_nonblocking(true)?;
            for count in [1, 2, 1] {
                inhibitor.update(count);
                assert!(
                    receive.try_recv().is_err(),
                    "active turns share one descriptor"
                );
                assert_eq!(
                    observed.read(&mut [0]).unwrap_err().kind(),
                    io::ErrorKind::WouldBlock
                );
            }
            inhibitor.update(0);
            observed.set_nonblocking(false)?;
            observed.set_read_timeout(Some(Duration::from_secs(2)))?;
            assert_eq!(
                observed.read(&mut [0])?,
                0,
                "last turn releases the sleep inhibitor"
            );
        }
        Ok(())
    }
}
