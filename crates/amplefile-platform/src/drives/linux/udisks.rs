use super::{Disk, backing_file, changed};
use std::{
    collections::{HashMap, HashSet},
    io,
    os::unix::ffi::OsStrExt,
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, connection::Builder},
    fdo::ManagedObjects,
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const SERVICE: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const LOOP: &str = "org.freedesktop.UDisks2.Loop";

pub(super) struct Client {
    connection: Connection,
    owner: String,
    objects: ManagedObjects,
}

struct Removal<'a> {
    path: &'a OwnedObjectPath,
    interface: &'static str,
    method: &'static str,
}

impl Client {
    pub(super) fn open() -> crate::PlatformResult<Option<Self>> {
        let connection = match Builder::system()
            .and_then(|builder| builder.method_timeout(Duration::from_secs(20)).build())
        {
            Ok(connection) => connection,
            Err(zbus::Error::InputOutput(error)) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(None);
            }
            Err(error) => return Err(bus_error(error).into()),
        };
        let reply = match connection.call_method(
            Some(SERVICE),
            ROOT,
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        ) {
            Ok(reply) => reply,
            Err(zbus::Error::MethodError(name, _, _))
                if matches!(
                    name.as_str(),
                    "org.freedesktop.DBus.Error.ServiceUnknown"
                        | "org.freedesktop.DBus.Error.NameHasNoOwner"
                        | "org.freedesktop.DBus.Error.UnknownObject"
                        | "org.freedesktop.DBus.Error.UnknownMethod"
                        | "org.freedesktop.DBus.Error.UnknownInterface"
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(bus_error(error).into()),
        };
        let owner = reply.header().sender().ok_or_else(changed)?.to_string();
        let objects = reply.body().deserialize().map_err(bus_error)?;
        Ok(Some(Self {
            connection,
            owner,
            objects,
        }))
    }

    pub(super) fn eject(&self, disk: &Disk, selected: &str) -> crate::PlatformResult<()> {
        let removal = removal(&self.objects, disk)?;
        let mut mounts: Vec<_> = disk.mounts.iter().collect();
        // Children of a mount leave first. In the usual sibling case, keep
        // the selected row mounted if a companion refuses to go.
        mounts.sort_by_key(|item| {
            (
                std::cmp::Reverse(item.mount.path.components().count()),
                item.device == selected,
            )
        });
        let mut seen = HashSet::new();
        let mut filesystems = Vec::new();
        for mount in mounts {
            let number = mount.number.ok_or_else(changed)?;
            if seen.insert(number) {
                // The kernel device number also identifies an unlocked volume
                // when lsblk names it under /dev/mapper.
                let path = self
                    .objects
                    .iter()
                    .find_map(|(path, interfaces)| {
                        let props = interfaces.get(BLOCK)?;
                        (interfaces.contains_key(FILESYSTEM)
                            && property::<u64>(props, "DeviceNumber") == Some(number))
                        .then_some(path)
                    })
                    .ok_or_else(changed)?;
                filesystems.push(path);
            }
        }
        for path in filesystems {
            disk.check_identity()?;
            self.call(path, FILESYSTEM, "Unmount")?;
        }
        disk.verify_unmounted()?;
        if let Some(removal) = removal
            && disk.sysfs().exists()
        {
            disk.check_identity()?;
            self.call(removal.path, removal.interface, removal.method)?;
            if let Some(file) = &disk.backing_file {
                let sysfs = disk.sysfs();
                let deadline = Instant::now() + Duration::from_secs(2);
                while backing_file(&sysfs).as_ref() == Some(file) {
                    if Instant::now() >= deadline {
                        return Err(crate::PlatformError::failure(
                            "The disk image is still attached.",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
        Ok(())
    }

    fn call(
        &self,
        path: &OwnedObjectPath,
        interface: &str,
        method: &str,
    ) -> crate::PlatformResult<()> {
        let options = HashMap::from([("auth.no_user_interaction", Value::from(true))]);
        self.connection
            .call_method(
                Some(self.owner.as_str()),
                path.as_str(),
                Some(interface),
                method,
                &(options,),
            )
            .map_err(bus_error)?;
        Ok(())
    }
}

fn removal<'a>(
    objects: &'a ManagedObjects,
    disk: &Disk,
) -> crate::PlatformResult<Option<Removal<'a>>> {
    let (path, properties) = block(objects, &disk.device).ok_or_else(changed)?;
    if let Some(backing_file) = &disk.backing_file {
        let props = objects[path].get(LOOP).ok_or_else(changed)?;
        let recorded = bytes(props, "BackingFile").ok_or_else(changed)?;
        if recorded != backing_file.as_os_str().as_bytes() {
            return Err(changed().into());
        }
        if property::<u32>(props, "SetupByUID") != Some(rustix::process::getuid().as_raw()) {
            return Err(crate::PlatformError::with_kind(
                io::ErrorKind::PermissionDenied,
                "The disk image was attached by another user.",
            ));
        }
        return Ok(Some(Removal {
            path,
            interface: LOOP,
            method: "Delete",
        }));
    }
    let drive =
        property::<&zbus::zvariant::ObjectPath<'_>>(properties, "Drive").ok_or_else(changed)?;
    if drive.as_str() == "/" {
        return Ok(None);
    }
    let (path, interfaces) = objects.get_key_value(drive).ok_or_else(changed)?;
    let properties = interfaces.get(DRIVE).ok_or_else(changed)?;
    let method = if property::<bool>(properties, "Ejectable") == Some(true) {
        "Eject"
    } else if property::<bool>(properties, "CanPowerOff") == Some(true) {
        // PowerOff can remove all drives in an enclosure. The host's work
        // reservation covers this disk, so require a single drive.
        if let Some(sibling) = property::<&str>(properties, "SiblingId").filter(|id| !id.is_empty())
            && objects.iter().any(|(other, interfaces)| {
                other != path
                    && interfaces
                        .get(DRIVE)
                        .is_some_and(|props| property::<&str>(props, "SiblingId") == Some(sibling))
            })
        {
            return Err(crate::PlatformError::failure(
                "Powering off this disk would also remove another drive.",
            ));
        }
        "PowerOff"
    } else {
        return Ok(None);
    };
    Ok(Some(Removal {
        path,
        interface: DRIVE,
        method,
    }))
}

fn block<'a>(
    objects: &'a ManagedObjects,
    device: &str,
) -> Option<(&'a OwnedObjectPath, &'a HashMap<String, OwnedValue>)> {
    objects.iter().find_map(|(path, interfaces)| {
        let props = interfaces.get(BLOCK)?;
        (bytes(props, "Device")? == device.as_bytes()).then_some((path, props))
    })
}

fn bytes(properties: &HashMap<String, OwnedValue>, key: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::<u8>::try_from(properties.get(key)?.try_clone().ok()?).ok()?;
    if bytes.pop() != Some(0) {
        return None;
    }
    Some(bytes)
}

fn property<'a, T: TryFrom<&'a OwnedValue>>(
    properties: &'a HashMap<String, OwnedValue>,
    key: &str,
) -> Option<T> {
    properties.get(key)?.try_into().ok()
}

fn bus_error(error: zbus::Error) -> io::Error {
    let kind = match &error {
        zbus::Error::MethodError(name, _, _)
            if name.as_str() == "org.freedesktop.UDisks2.Error.DeviceBusy" =>
        {
            io::ErrorKind::WouldBlock
        }
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::ObjectPath;

    #[test]
    fn hardware_removal_targets_the_drive_and_preserves_other_disks()
    -> Result<(), Box<dyn std::error::Error>> {
        let disk = Disk {
            device: "/dev/sdz".into(),
            sequence: None,
            backing_file: None,
            mounts: Vec::new(),
            shared: false,
        };
        let block = OwnedObjectPath::try_from("/org/freedesktop/UDisks2/block_devices/sdz")?;
        let drive = OwnedObjectPath::try_from("/org/freedesktop/UDisks2/drives/fixture_disk")?;
        let sibling = OwnedObjectPath::try_from("/org/freedesktop/UDisks2/drives/another_disk")?;
        let path = ObjectPath::try_from(drive.as_str())?;
        let enclosure = OwnedValue::try_from(Value::from("Fixture enclosure"))?;
        for (ejectable, can_power_off, another_in_enclosure, expected) in [
            (false, true, false, Ok(Some("PowerOff"))),
            (true, false, false, Ok(Some("Eject"))),
            (false, false, false, Ok(None)),
            (
                false,
                true,
                true,
                Err("Powering off this disk would also remove another drive."),
            ),
        ] {
            let mut objects = ManagedObjects::from([
                (
                    block.clone(),
                    HashMap::from([(
                        BLOCK.try_into()?,
                        HashMap::from([
                            (
                                "Device".into(),
                                OwnedValue::try_from(Value::from(b"/dev/sdz\0".to_vec()))?,
                            ),
                            ("Drive".into(), OwnedValue::from(path.clone())),
                        ]),
                    )]),
                ),
                (
                    drive.clone(),
                    HashMap::from([(
                        DRIVE.try_into()?,
                        HashMap::from([
                            ("Ejectable".into(), OwnedValue::from(ejectable)),
                            ("CanPowerOff".into(), OwnedValue::from(can_power_off)),
                            ("SiblingId".into(), enclosure.try_clone()?),
                        ]),
                    )]),
                ),
            ]);
            if another_in_enclosure {
                objects.insert(
                    sibling.clone(),
                    HashMap::from([(
                        DRIVE.try_into()?,
                        HashMap::from([("SiblingId".into(), enclosure.try_clone()?)]),
                    )]),
                );
            }
            let result = removal(&objects, &disk).map(|action| {
                action.map(|action| {
                    assert_eq!(action.path, &drive);
                    assert_eq!(action.interface, DRIVE);
                    action.method
                })
            });
            assert_eq!(
                result.as_ref().map_err(ToString::to_string),
                expected.as_ref().map_err(|s| s.to_string())
            );
        }
        Ok(())
    }
}
