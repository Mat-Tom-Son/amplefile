pub(super) mod capacity;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "drives/mac_monitor.rs")]
mod monitor;
#[cfg(target_os = "macos")]
pub(crate) mod mounts;

use super::*;
use amplefile_platform::Drive;
use async_channel::Sender;
use std::time::Duration;

pub(super) struct DriveInventory {
    rows: Vec<Drive>,
    name_order: places::NameCollation,
    space: HashMap<String, String>,
    refresh: Sender<()>,
    ejecting: bool,
    pending: RefCell<HashMap<(String, PathBuf), bool>>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    _monitors: monitor::Monitors,
}

impl gpui::Global for DriveInventory {}

impl DriveInventory {
    pub(super) fn mount_roots(cx: &App) -> impl Iterator<Item = &Path> {
        cx.try_global::<Self>().into_iter().flat_map(|inventory| {
            inventory
                .rows
                .iter()
                .filter_map(|drive| drive.mount_point.as_deref())
        })
    }

    pub(super) fn observe(cx: &mut Context<FileManager>) {
        if !cx.has_global::<Self>() {
            let (refresh, events) = async_channel::bounded(1);
            let _ = refresh.try_send(());
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            let monitors = monitor::Monitors::start(refresh.clone(), cx);
            cx.set_global(Self {
                rows: Vec::new(),
                name_order: places::collator(),
                space: HashMap::new(),
                refresh: refresh.clone(),
                ejecting: false,
                pending: RefCell::new(HashMap::new()),
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                _monitors: monitors,
            });
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            App::on_app_quit(cx, |cx| {
                drop(cx.remove_global::<DriveInventory>());
                async {}
            })
            .detach();
            #[cfg(target_os = "linux")]
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = listen_for_drive_changes(refresh).await {
                        eprintln!("Could not watch UDisks2 drive changes: {error}");
                    }
                })
                .detach();

            cx.spawn(async move |_, cx| {
                let background = cx.background_executor().clone();
                while events.recv().await.is_ok() {
                    // A single disk can bring several block and filesystem signals.
                    background.timer(Duration::from_millis(65)).await;
                    let _ = events.try_recv();
                    #[cfg(target_os = "macos")]
                    let result = background
                        .spawn(async { amplefile_platform::mac_drives() })
                        .await;
                    #[cfg(not(target_os = "macos"))]
                    let result = background
                        .spawn(async { amplefile_platform::drives() })
                        .await;
                    if cx
                        .update(|cx| match result {
                            #[cfg(target_os = "macos")]
                            Ok((rows, mounts)) => {
                                Self::refresh_rows(rows, cx);
                                mounts::Inventory::publish(mounts, cx);
                            }
                            #[cfg(not(target_os = "macos"))]
                            Ok(rows) => Self::refresh_rows(rows, cx),
                            Err(error) => {
                                #[cfg(target_os = "macos")]
                                if mounts::Inventory::current(cx).is_none() {
                                    mounts::Inventory::publish(Default::default(), cx);
                                }
                                eprintln!("Could not read drives: {error}");
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.observe_global::<Self>(|_, cx| cx.notify()).detach();
    }

    fn refresh_rows(mut rows: Vec<Drive>, cx: &mut App) {
        let Some(inventory) = cx.try_global::<Self>() else {
            return;
        };
        rows.sort_by(|a, b| {
            (a.id != "filesystem", a.mount_point.is_none())
                .cmp(&(b.id != "filesystem", b.mount_point.is_none()))
                .then_with(|| inventory.name_order.compare(&a.name, &b.name))
                .then_with(|| a.mount_point.cmp(&b.mount_point))
        });
        // Capacity changes independently. Repaint the inventory only for changed rows.
        if rows.len() != inventory.rows.len()
            || rows.iter().zip(&inventory.rows).any(|(next, previous)| {
                next.id != previous.id
                    || next.name != previous.name
                    || next.mount_point != previous.mount_point
                    || next.mountable != previous.mountable
                    || next.ejectable != previous.ejectable
            })
        {
            cx.update_global::<Self, _>(|inventory, _| {
                inventory.space.retain(|id, _| {
                    let old = inventory.rows.iter().find(|row| &row.id == id);
                    rows.iter().find(|row| &row.id == id).is_some_and(|row| {
                        old.is_some_and(|old| old.mount_point == row.mount_point)
                    })
                });
                inventory.rows = rows.clone();
            });
        }
        for drive in rows {
            if let Some(path) = drive.mount_point {
                Self::probe((drive.id, path), false, cx);
            }
        }
    }

    fn probe(key: (String, PathBuf), retry: bool, cx: &mut App) {
        use std::collections::hash_map::Entry;
        match cx.global::<Self>().pending.borrow_mut().entry(key.clone()) {
            Entry::Occupied(mut pending) => {
                // A mount notification arriving during a probe deserves a
                // fresh result even if the current call times out.
                *pending.get_mut() = true;
                return;
            }
            Entry::Vacant(pending) => {
                pending.insert(false);
            }
        }
        let executor = cx.background_executor().clone();
        let probe = cx.background_executor().spawn(async move {
            if retry {
                // Give a killed stat process a turn to release its slot.
                executor.timer(Duration::from_millis(30)).await;
            }
            let result = capacity::read(&key.1, &executor)
                .await
                .map(|(free, total)| places::drive_capacity(free, total));
            (key, result)
        });
        cx.spawn(async move |cx| {
            let (key, result) = probe.await;
            let _ = cx.update(|cx| {
                let Some(inventory) = cx.try_global::<Self>() else {
                    return;
                };
                let current = inventory
                    .rows
                    .iter()
                    .any(|row| row.id == key.0 && row.mount_point.as_ref() == Some(&key.1));
                let retry = inventory.pending.borrow_mut().remove(&key).unwrap_or(false);
                if current && inventory.space.get(&key.0) != result.as_ref() {
                    cx.update_global::<Self, _>(|inventory, _| {
                        if let Some(detail) = result {
                            inventory.space.insert(key.0.clone(), detail);
                        } else {
                            inventory.space.remove(&key.0);
                        }
                    });
                }
                if current && retry {
                    Self::probe(key, true, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn rows(cx: &App) -> &[Drive] {
        cx.try_global::<Self>()
            .map_or(&[], |inventory| &inventory.rows)
    }

    pub(super) fn space<'a>(id: &str, cx: &'a App) -> Option<&'a str> {
        cx.try_global::<Self>()?.space.get(id).map(String::as_str)
    }

    pub(super) fn refresh(cx: &App) {
        if let Some(inventory) = cx.try_global::<Self>() {
            let _ = inventory.refresh.try_send(());
        }
    }

    pub(super) fn ejecting(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|drives| drives.ejecting)
    }
}

#[cfg(target_os = "linux")]
async fn listen_for_drive_changes(refresh: Sender<()>) -> zbus::Result<()> {
    use std::{future::poll_fn, pin::Pin};
    use zbus::{Connection, MatchRule, MessageStream, export::futures_core::Stream, message::Type};

    let system = Connection::system().await?;
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.UDisks2")?
        .path_namespace("/org/freedesktop/UDisks2")?
        .build();
    let mut messages = MessageStream::for_match_rule(rule, &system, Some(64)).await?;
    // Cover device changes between the initial inventory read and subscription.
    let _ = refresh.try_send(());
    while let Some(message) = poll_fn(|cx| Pin::new(&mut messages).poll_next(cx)).await {
        if drive_change(&message?) {
            let _ = refresh.try_send(());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn drive_change(message: &zbus::Message) -> bool {
    let header = message.header();
    match (
        header.interface().map(|part| part.as_str()),
        header.member().map(|part| part.as_str()),
    ) {
        (
            Some("org.freedesktop.DBus.ObjectManager"),
            Some("InterfacesAdded" | "InterfacesRemoved"),
        ) => true,
        (Some("org.freedesktop.DBus.Properties"), Some("PropertiesChanged")) => message
            .body()
            .deserialize::<(&str, HashMap<&str, zbus::zvariant::Value<'_>>, Vec<&str>)>()
            .is_ok_and(|(interface, changed, invalidated)| {
                interface == "org.freedesktop.UDisks2.Filesystem"
                    && (changed.contains_key("MountPoints") || invalidated.contains(&"MountPoints"))
            }),
        _ => false,
    }
}

enum DriveAction {
    Mounted(PathBuf),
    Ejected(Vec<PathBuf>),
}

impl FileManager {
    pub fn drive_action(&mut self, drive: Drive, eject: bool, w: &Window, cx: &mut Context<Self>) {
        if eject {
            if DriveInventory::ejecting(cx) {
                return;
            }
            cx.update_global::<DriveInventory, _>(|drives, _| drives.ejecting = true);
        } else if !self.sidebar.pending_drives.insert(drive.id.clone()) {
            return;
        }
        let id = drive.id.clone();
        let state = self.state.clone();
        let work = cx.background_executor().spawn(async move {
            if eject {
                let plan = amplefile_platform::EjectPlan::prepare(&id)?;
                let mounts = plan
                    .disk_mounts()
                    .iter()
                    .map(|mount| mount.path.clone())
                    .collect();
                amplefile_host::HostClient::launch(&state)?
                    .window_action(amplefile_host::WindowAction::EjectDrive { id })?;
                Ok(DriveAction::Ejected(mounts))
            } else {
                amplefile_platform::mount_drive(&id).map(DriveAction::Mounted)
            }
        });
        let app = cx.to_async();
        cx.spawn_in(w, async move |this, w| {
            let result = work.await;
            let _ = app.update(|cx| {
                if eject && cx.has_global::<DriveInventory>() {
                    cx.update_global::<DriveInventory, _>(|drives, _| drives.ejecting = false);
                }
                DriveInventory::refresh(cx);
            });
            let _ = this.update_in(w, |this, w, cx| {
                if !eject {
                    this.sidebar.pending_drives.remove(&drive.id);
                }
                match result {
                    Ok(DriveAction::Mounted(path)) => this.go(path, w, cx),
                    Ok(DriveAction::Ejected(mounts)) => {
                        let active = this.nav.active_connected_folder.borrow();
                        let fallback = this
                            .sidebar
                            .folders
                            .iter()
                            .find(|folder| {
                                Some(&folder.id) == active.as_ref()
                                    && !mounts.iter().any(|mount| folder.root.starts_with(mount))
                            })
                            .map(|folder| folder.root.clone())
                            .unwrap_or_else(home_folder);
                        cx.emit(tabs::TabEvent::DriveEjected {
                            mounts,
                            fallback,
                            name: drive.name,
                        });
                    }
                    Err(e) => this.chrome.error = Some(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}

fn home_folder() -> PathBuf {
    env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn udisks_signals_refresh_on_device_and_mount_changes() -> zbus::Result<()> {
        use zbus::{Message, zvariant::Value};

        let path = "/org/freedesktop/UDisks2/block_devices/fixture";
        for member in ["InterfacesAdded", "InterfacesRemoved"] {
            let event =
                Message::signal(path, "org.freedesktop.DBus.ObjectManager", member)?.build(&())?;
            assert!(drive_change(&event));
        }
        let interface = "org.freedesktop.UDisks2.Filesystem";
        let changes = |interface: &str, key: &str| {
            Message::signal(path, "org.freedesktop.DBus.Properties", "PropertiesChanged")?.build(&(
                interface,
                HashMap::from([(key, Value::from(0_u64))]),
                Vec::<&str>::new(),
            ))
        };
        assert!(drive_change(&changes(interface, "MountPoints")?));
        assert!(!drive_change(&changes(interface, "Size")?));
        assert!(!drive_change(&changes(
            "org.freedesktop.UDisks2.Drive.Ata",
            "SmartUpdated"
        )?));
        Ok(())
    }
}
