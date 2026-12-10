use super::*;
use serde_json::Value;
use std::{fs, os::unix::ffi::OsStringExt};

mod udisks;

#[derive(Debug, Eq, PartialEq)]
pub(super) struct Disk {
    device: String,
    sequence: Option<String>,
    backing_file: Option<PathBuf>,
    mounts: Vec<MountedFilesystem>,
    shared: bool,
}

#[derive(Debug, Eq, PartialEq)]
struct MountedFilesystem {
    device: String,
    number: Option<u64>,
    mount: DriveMount,
}

impl Disk {
    fn sysfs(&self) -> PathBuf {
        Path::new("/sys/class/block").join(self.device.trim_start_matches("/dev/"))
    }

    fn check_identity(&self) -> crate::PlatformResult<()> {
        let sysfs = self.sysfs();
        if self.sequence != disk_sequence(&sysfs)
            || self
                .backing_file
                .as_ref()
                .is_some_and(|expected| backing_file(&sysfs).as_ref() != Some(expected))
        {
            return Err(changed().into());
        }
        Ok(())
    }

    fn verify_unmounted(&self) -> crate::PlatformResult<()> {
        let rows = block_devices()?;
        for disk in rows
            .iter()
            .filter(|n| device(n) == Some(self.device.as_str()))
        {
            self.check_identity()?;
            if protects_system(disk) {
                return Err(changed().into());
            }
            if descendants(disk)
                .into_iter()
                .any(|n| mounts(n).next().is_some())
            {
                return Err(crate::PlatformError::failure(
                    "The disk still has mounted filesystems.",
                ));
            }
        }
        Ok(())
    }
}

fn disk_sequence(sysfs: &Path) -> Option<String> {
    fs::read_to_string(sysfs.join("diskseq")).ok()
}

fn backing_file(sysfs: &Path) -> Option<PathBuf> {
    let bytes = fs::read(sysfs.join("loop/backing_file")).ok()?;
    let path = PathBuf::from(std::ffi::OsString::from_vec(
        bytes.strip_suffix(b"\n")?.to_vec(),
    ));
    path.is_absolute().then_some(path)
}

fn changed() -> io::Error {
    io::Error::other("The drive changed. Try Eject again.")
}

pub(super) fn eject(volume: &Volume) -> crate::PlatformResult<()> {
    let disk = volume.disk.as_deref().ok_or_else(no_drive)?;
    disk.check_identity()?;
    if disk.shared {
        return Err(crate::PlatformError::failure(format!(
            "“{}” couldn’t be ejected because it shares a filesystem with another disk.",
            volume.drive.name
        )));
    }
    if let Some(udisks) =
        udisks::Client::open().map_err(|error| eject_error(volume, error.into()))?
    {
        return udisks
            .eject(disk, &volume.device)
            .map_err(|error| eject_error(volume, error.into()))
            .map_err(Into::into);
    }
    // Keep the release's GIO fallbacks for a standalone filesystem when the
    // system has no UDisks object manager. A disk with companions needs one plan.
    if disk.backing_file.is_some() || disk.mounts.len() != 1 {
        return Err(crate::PlatformError::failure(format!(
            "“{}” couldn’t be ejected: UDisks is unavailable.",
            volume.drive.name
        )));
    }
    fallback_eject(volume, |program, args| {
        run(program, args).map(|_| ()).map_err(Into::into)
    })?;
    disk.verify_unmounted()
}

fn eject_error(volume: &Volume, error: io::Error) -> io::Error {
    let name = &volume.drive.name;
    let detail = error.to_string();
    let lower = detail.to_ascii_lowercase();
    if error.kind() != io::ErrorKind::WouldBlock
        && ![
            "busy",
            "in use",
            "dissent",
            "could not be unmounted",
            "open files",
        ]
        .iter()
        .any(|word| lower.contains(word))
    {
        return io::Error::new(
            error.kind(),
            format!("“{name}” couldn’t be ejected: {detail}"),
        );
    }
    let mut peers = volume
        .disk_mounts
        .iter()
        .filter(|other| Some(other.path.as_path()) != volume.drive.mount_point.as_deref());
    let mut names: Vec<_> = peers
        .by_ref()
        .take(3)
        .map(|other| format!("“{}”", other.name))
        .collect();
    let extra = peers.count();
    if extra > 0 {
        names.push(format!("{extra} more"));
    }
    let message = match names.as_slice() {
        [] => format!("“{name}” is in use. Close the files and apps using it, then try again."),
        _ => {
            let Some((last, preceding)) = names.split_last() else {
                return error;
            };
            let others = match preceding {
                [] => last.clone(),
                [first] => format!("{first} and {last}"),
                _ => format!("{}, and {last}", preceding.join(", ")),
            };
            format!(
                "“{name}” or another drive on its disk ({others}) is in use. Close the files and apps using them, then try again."
            )
        }
    };
    io::Error::new(io::ErrorKind::WouldBlock, message)
}

fn fallback_eject(
    volume: &Volume,
    mut invoke: impl FnMut(&str, &[&str]) -> io::Result<()>,
) -> crate::PlatformResult<()> {
    let mount = volume
        .drive
        .mount_point
        .as_ref()
        .and_then(|path| path.to_str())
        .ok_or_else(no_drive)?;
    let mut first_failure = None;
    for (program, arguments) in [
        ("/usr/bin/gio", &["mount", "-e", mount][..]),
        ("/usr/bin/gio", &["mount", "-u", mount][..]),
        (
            "/usr/bin/udisksctl",
            &["unmount", "--no-user-interaction", "-b", &volume.device][..],
        ),
    ] {
        let Err(error) = invoke(program, arguments) else {
            return Ok(());
        };
        if error.kind() == io::ErrorKind::NotFound {
            continue;
        }
        if error.kind() == io::ErrorKind::TimedOut {
            return Err(error.into());
        }
        let error = eject_error(volume, error);
        if error.kind() == io::ErrorKind::WouldBlock {
            return Err(error.into());
        }
        first_failure.get_or_insert(error);
    }
    if let Some(error) = first_failure {
        return Err(error.into());
    }
    Err(crate::PlatformError::with_kind(
        io::ErrorKind::NotFound,
        "AmpleFile can’t eject drives here: neither gio nor udisksctl is installed. Eject it from your file manager instead.",
    ))
}
fn children(n: &Value) -> impl Iterator<Item = &Value> {
    n["children"].as_array().into_iter().flatten()
}
fn mounts(n: &Value) -> impl Iterator<Item = &Path> {
    n["mountpoints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| s.starts_with('/'))
        .map(Path::new)
}
fn protects_system(n: &Value) -> bool {
    n["mountpoints"]
        .as_array()
        .is_some_and(|points| points.iter().any(|point| point == "[SWAP]"))
        || mounts(n).any(|p| {
            p == Path::new("/")
                || p == Path::new("/home")
                || ["/boot", "/efi", "/usr", "/var", "/nix", "/sysroot"]
                    .iter()
                    .any(|prefix| p.starts_with(prefix))
        })
        || children(n).any(protects_system)
}
fn descendants(node: &Value) -> Vec<&Value> {
    let mut nodes = vec![node];
    nodes.extend(children(node).flat_map(descendants));
    nodes
}

fn device(node: &Value) -> Option<&str> {
    node["name"].as_str().filter(|path| {
        path.strip_prefix("/dev/").is_some_and(|relative| {
            relative
                .split('/')
                .all(|part| token(part) && !matches!(part, "." | ".."))
        })
    })
}

fn device_number(node: &Value) -> Option<u64> {
    let (major, minor) = node["maj:min"].as_str()?.split_once(':')?;
    Some(rustix::fs::makedev(
        major.parse().ok()?,
        minor.parse().ok()?,
    ))
}

fn volume_name(node: &Value, mount: Option<&Path>, device: &str) -> String {
    let label: String = node["label"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect();
    if !label.trim().is_empty() {
        return label.trim().to_owned();
    }
    mount.and_then(Path::file_name).map_or_else(
        || device.trim_start_matches("/dev/").to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}
fn token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
}
fn external_fs(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    token(&s)
        && !s.starts_with("crypto")
        && !s.ends_with("_member")
        && !matches!(s.as_str(), "swap" | "bcache" | "bitlocker" | "swsuspend")
}
fn parse_blocks(data: &[u8]) -> crate::PlatformResult<Vec<Value>> {
    let mut value: Value = serde_json::from_slice(data)?;
    match value["blockdevices"].take() {
        Value::Array(rows) => Ok(rows),
        _ => Err(crate::PlatformError::failure("Invalid drive listing.")),
    }
}

fn parse(rows: &[Value]) -> Vec<Volume> {
    let mut volumes = vec![root()];
    for disk in rows
        .iter()
        .filter(|d| matches!(d["type"].as_str(), Some("disk" | "loop")))
    {
        let Some(disk_device) = device(disk) else {
            continue;
        };
        let sysfs = Path::new("/sys/class/block").join(disk_device.trim_start_matches("/dev/"));
        let is_loop = disk["type"] == "loop";
        let backing_file = is_loop.then(|| backing_file(&sysfs)).flatten();
        let mut mounted = Vec::new();
        let mut incomplete = false;
        for node in descendants(disk) {
            for mount in mounts(node) {
                let Some(device) = device(node) else {
                    incomplete = true;
                    continue;
                };
                mounted.push(MountedFilesystem {
                    device: device.to_owned(),
                    number: device_number(node),
                    mount: DriveMount {
                        path: mount.to_owned(),
                        name: volume_name(node, Some(mount), device),
                    },
                });
            }
        }
        mounted.sort_by(|a, b| a.mount.path.cmp(&b.mount.path));
        let disk_mounts: Arc<[DriveMount]> =
            mounted.iter().map(|item| item.mount.clone()).collect();
        let shared = rows
            .iter()
            .filter(|other| !std::ptr::eq(*other, disk))
            .any(|other| {
                descendants(other).into_iter().any(|node| {
                    mounted.iter().any(|item| {
                        device(node) == Some(item.device.as_str())
                            || mounts(node).any(|path| path == item.mount.path)
                    })
                })
            });
        let target = Arc::new(Disk {
            device: disk_device.to_owned(),
            sequence: disk_sequence(&sysfs),
            backing_file,
            mounts: mounted,
            shared,
        });
        let protected = protects_system(disk) || incomplete;
        let external = disk["rm"] == true || disk["hotplug"] == true || disk["tran"] == "usb";
        for n in std::iter::once(disk).chain(children(disk).filter(|n| n["type"] == "part")) {
            if volumes.len() >= 129 {
                break;
            }
            let Some(device) = device(n) else {
                continue;
            };
            let Some(fs) = n["fstype"].as_str().filter(|s| external_fs(s)) else {
                continue;
            };
            let visible = mounts(n)
                .find(|p| {
                    ["/run/media", "/media", "/mnt", "/run/mount"]
                        .iter()
                        .any(|r| p.starts_with(r) && p != &Path::new(r))
                })
                .map(Path::to_owned);
            let available = (external || target.backing_file.is_some())
                && !protected
                && children(n).next().is_none();
            if is_loop && visible.is_none() {
                continue;
            }
            if visible.is_none() && (!available || mounts(n).next().is_some()) {
                continue;
            }
            let name = volume_name(n, visible.as_deref(), device);
            let id = stable(&[
                device,
                n["uuid"].as_str().unwrap_or(""),
                n["maj:min"].as_str().unwrap_or(""),
                fs,
                target.sequence.as_deref().unwrap_or(""),
            ]);
            volumes.push(Volume {
                drive: Drive {
                    id,
                    name,
                    mountable: available && visible.is_none(),
                    ejectable: available && visible.is_some(),
                    mount_point: visible,
                },
                device: device.to_owned(),
                disk_mounts: disk_mounts.clone(),
                disk: Some(target.clone()),
            });
        }
    }
    volumes
}

fn block_devices() -> crate::PlatformResult<Vec<Value>> {
    let data = run(
        "/usr/bin/lsblk",
        &[
            "--json",
            "--paths",
            "--output",
            "NAME,TYPE,RM,HOTPLUG,TRAN,FSTYPE,LABEL,UUID,MAJ:MIN,MOUNTPOINTS",
        ],
    )?;
    parse_blocks(&data)
}

pub(super) fn read() -> crate::PlatformResult<Vec<Volume>> {
    Ok(parse(&block_devices()?))
}
#[test]
fn removable_identity_survives_mount_and_system_disks_are_protected() {
    use serde_json::json;
    let disk = |mount: Value, system: bool| {
        json!({
                    "name": "/dev/sdz",
                    "type": "disk",
                    "rm": true,
                    "children": [
                        {
                            "name": "/dev/sdz1",
                            "type": "part",
                            "fstype": "ext4",
                            "uuid": "u",
                            "maj:min": "8:2",
                            "label": "Backup",
                            "mountpoints": [mount]
                        },
                        {
                            "name": "/dev/sdz2",
                            "type": "part",
                            "fstype": "ext4",
                            "mountpoints": [if system {"/"}else{"/media/archive"}]
                        }
                    ]
        })
    };
    let before = parse(&[disk(Value::Null, false)]);
    let after = parse(&[disk(json!("/run/media/mat/Backup"), false)]);
    assert!(before[1].drive.mountable && after[1].drive.ejectable);
    assert_eq!(before[1].drive.id, after[1].drive.id);
    let protected = parse(&[disk(json!("/media/Backup"), true)]);
    assert!(!protected[1].drive.ejectable);
}

#[test]
fn eject_inventory_includes_mounts_that_the_sidebar_omits() -> io::Result<()> {
    let volumes = parse(&parse_blocks(br#"{"blockdevices":[
        {"type":"disk","name":"/dev/sdz","hotplug":true,"children":[
            {"type":"part","name":"/dev/sdz1","fstype":"ext4","label":"Camera","mountpoints":["/media/camera"]},
            {"type":"part","name":"/dev/sdz2","fstype":"ext4","label":"Photos","mountpoints":["/exports/photos"]},
            {"type":"part","name":"/dev/sdz3","children":[
                    {"type":"crypt","name":"/dev/mapper/private","label":"Work","mountpoints":["/exports/work"]}
            ]}
        ]},
        {"type":"disk","name":"/dev/sdy","hotplug":true,"children":[
            {"type":"part","name":"/dev/sdy1","fstype":"ext4","label":"Other","mountpoints":["/media/other"]}
        ]}
    ]}"#)?);
    let listed: Vec<_> = volumes
        .iter()
        .map(|volume| volume.drive.name.as_str())
        .collect();
    assert_eq!(listed, ["File System", "Camera", "Other"]);
    let protected: Vec<_> = volumes[1]
        .disk_mounts
        .iter()
        .map(|mount| (mount.name.as_str(), mount.path.as_path()))
        .collect();
    assert_eq!(
        protected,
        [
            ("Photos", Path::new("/exports/photos")),
            ("Work", Path::new("/exports/work")),
            ("Camera", Path::new("/media/camera")),
        ]
    );
    Ok(())
}

#[test]
fn linux_eject_tries_the_system_eject_then_unmount_and_stops_on_busy() -> io::Result<()> {
    let volumes = parse(&parse_blocks(br#"{"blockdevices":[{"type":"disk","name":"/dev/sdz","hotplug":true,"children":[
        {"type":"part","name":"/dev/sdz1","fstype":"ext4","label":"Camera","mountpoints":["/media/Camera Disk"]}
    ]}]}"#)?);
    let mut calls = Vec::new();
    fallback_eject(&volumes[1], |program, args| {
        calls.push((program.to_owned(), args.join("|")));
        if calls.len() <= 2 {
            Err(io::Error::new(io::ErrorKind::NotFound, "gio unavailable"))
        } else {
            Ok(())
        }
    })?;
    assert_eq!(
        calls,
        [
            ("/usr/bin/gio".into(), "mount|-e|/media/Camera Disk".into()),
            ("/usr/bin/gio".into(), "mount|-u|/media/Camera Disk".into()),
            (
                "/usr/bin/udisksctl".into(),
                "unmount|--no-user-interaction|-b|/dev/sdz1".into()
            ),
        ],
    );
    let mut calls = 0;
    let error = fallback_eject(&volumes[1], |_, _| {
        calls += 1;
        Err(io::Error::other("Device or resource busy"))
    })
    .expect_err("busy drive must stay mounted");
    assert_eq!(calls, 1);
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert!(error.to_string().contains("“Camera” is in use."));
    Ok(())
}
