//! Discover drives through the operating system. Actions re-resolve the drive
//! immediately before invoking the system utility, then verify the mount.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub id: String,
    pub name: String,
    pub mount_point: Option<PathBuf>,
    pub ejectable: bool,
    pub mountable: bool,
}
struct Volume {
    drive: Drive,
    device: String,
    disk_mounts: Arc<[DriveMount]>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DriveMount {
    pub name: String,
    pub path: PathBuf,
}

pub struct EjectPlan {
    volume: Volume,
}

impl EjectPlan {
    pub fn prepare(id: &str) -> io::Result<Self> {
        let volume = resolve(id)?;
        if !volume.drive.ejectable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("“{}” can’t be ejected.", volume.drive.name),
            ));
        }
        Ok(Self { volume })
    }

    pub fn name(&self) -> &str {
        &self.volume.drive.name
    }

    pub fn mount_path(&self) -> Option<&Path> {
        self.volume.drive.mount_point.as_deref()
    }

    pub fn disk_mounts(&self) -> &[DriveMount] {
        &self.volume.disk_mounts
    }

    pub fn eject(&self) -> io::Result<()> {
        let current = Self::prepare(&self.volume.drive.id)?;
        if current.volume.device != self.volume.device
            || current.volume.disk_mounts != self.volume.disk_mounts
        {
            return Err(io::Error::other("The drive changed. Try Eject again."));
        }
        unmount(current.volume)
    }
}
fn stable(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p);
    }
    format!("drive-{:x}", h.finalize())
}
fn root() -> Volume {
    Volume {
        drive: Drive {
            id: "filesystem".into(),
            name: "File System".into(),
            mount_point: Some("/".into()),
            ejectable: false,
            mountable: false,
        },
        device: String::new(),
        disk_mounts: Arc::from([]),
    }
}
fn no_drive() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "The selected drive is no longer available.",
    )
}
fn run(program: &str, args: &[&str]) -> io::Result<Vec<u8>> {
    use std::{
        io::Read,
        thread,
        time::{Duration, Instant},
    };
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .expect("The drive command is spawned with piped stdout");
    let stderr = child
        .stderr
        .take()
        .expect("The drive command is spawned with piped stderr");
    let read = |input: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            input.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
            Ok::<_, io::Error>(bytes)
        })
    };
    let out = read(Box::new(stdout));
    let err = read(Box::new(stderr));
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Drive operation timed out.",
            ));
        }
        thread::sleep(Duration::from_millis(15));
    };
    let output = out
        .join()
        .map_err(|_| io::Error::other("Drive output unavailable."))??;
    let error = err
        .join()
        .map_err(|_| io::Error::other("Drive output unavailable."))??;
    if !status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&error).trim().to_owned(),
        ));
    }
    if output.len() > 4 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Drive list is too large.",
        ));
    }
    Ok(output)
}
pub fn drives() -> io::Result<Vec<Drive>> {
    Ok(volumes()?.into_iter().map(|v| v.drive).collect())
}
fn resolve(id: &str) -> io::Result<Volume> {
    volumes()?
        .into_iter()
        .find(|v| v.drive.id == id)
        .ok_or_else(no_drive)
}
pub fn mount_drive(id: &str) -> io::Result<PathBuf> {
    let selected = resolve(id)?;
    if let Some(path) = selected.drive.mount_point {
        return Ok(path);
    }
    if !selected.drive.mountable {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "This drive cannot be mounted.",
        ));
    }
    #[cfg(target_os = "linux")]
    run(
        "/usr/bin/udisksctl",
        &[
            "mount",
            "--no-user-interaction",
            "--block-device",
            &selected.device,
        ],
    )?;
    #[cfg(target_os = "macos")]
    run("/usr/sbin/diskutil", &["mount", &selected.device])?;
    resolve(id)?
        .drive
        .mount_point
        .ok_or_else(|| io::Error::other("The drive did not report a mount point."))
}
fn unmount(selected: Volume) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    linux::eject(&selected, |program, args| run(program, args).map(|_| ()))?;
    #[cfg(target_os = "macos")]
    run("/usr/sbin/diskutil", &["unmount", &selected.device])?;
    if volumes()?
        .iter()
        .any(|v| v.drive.id == selected.drive.id && v.drive.mount_point.is_some())
    {
        return Err(io::Error::other("The drive is still mounted."));
    }
    Ok(())
}
#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use serde_json::Value;
    use std::path::Path;

    pub(super) fn eject(
        volume: &Volume,
        mut invoke: impl FnMut(&str, &[&str]) -> io::Result<()>,
    ) -> io::Result<()> {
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
                return Err(error);
            }
            let detail = error.to_string().to_ascii_lowercase();
            if detail.contains("busy") || detail.contains("in use") || detail.contains("open files")
            {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    format!(
                        "“{}” is in use. Close the files and apps using it, then try again.",
                        volume.drive.name
                    ),
                ));
            }
            first_failure.get_or_insert(error);
        }
        if let Some(error) = first_failure {
            return Err(io::Error::other(format!(
                "“{}” couldn’t be ejected: {error}",
                volume.drive.name
            )));
        }
        Err(io::Error::new(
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
        mounts(n).any(|p| {
            p == Path::new("/")
                || p == Path::new("/home")
                || ["/boot", "/efi", "/usr", "/var", "/nix", "/sysroot"]
                    .iter()
                    .any(|prefix| p.starts_with(prefix))
        }) || children(n).any(protects_system)
    }
    fn disk_mounts(node: &Value, out: &mut Vec<DriveMount>) {
        for path in mounts(node) {
            out.push(DriveMount {
                path: path.to_owned(),
                name: volume_name(node, Some(path), ""),
            });
        }
        for child in children(node) {
            disk_mounts(child, out);
        }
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
    pub(super) fn parse(data: &[u8]) -> io::Result<Vec<Volume>> {
        let value: Value = serde_json::from_slice(data)?;
        let rows = value["blockdevices"]
            .as_array()
            .ok_or_else(|| io::Error::other("Invalid drive listing."))?;
        let mut volumes = vec![root()];
        for disk in rows.iter().filter(|d| d["type"] == "disk") {
            let mut mounted = Vec::new();
            disk_mounts(disk, &mut mounted);
            mounted.sort_by(|a, b| a.path.cmp(&b.path));
            let disk_mounts: Arc<[DriveMount]> = mounted.into();
            let protected = protects_system(disk);
            let external = disk["rm"] == true || disk["hotplug"] == true || disk["tran"] == "usb";
            for n in std::iter::once(disk).chain(children(disk).filter(|n| n["type"] == "part")) {
                if volumes.len() >= 129 {
                    break;
                }
                let Some(device) = n["name"]
                    .as_str()
                    .filter(|n| n.strip_prefix("/dev/").is_some_and(token))
                else {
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
                let available = external && !protected && children(n).next().is_none();
                if visible.is_none() && (!available || mounts(n).next().is_some()) {
                    continue;
                }
                let name = volume_name(n, visible.as_deref(), device);
                let id = stable(&[
                    device,
                    n["uuid"].as_str().unwrap_or(""),
                    n["maj:min"].as_str().unwrap_or(""),
                    fs,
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
                });
            }
        }
        Ok(volumes)
    }
    pub(super) fn read() -> io::Result<Vec<Volume>> {
        let data = run(
            "/usr/bin/lsblk",
            &[
                "--json",
                "--paths",
                "--output",
                "NAME,TYPE,RM,HOTPLUG,TRAN,FSTYPE,LABEL,UUID,MAJ:MIN,MOUNTPOINTS",
            ],
        )?;
        parse(&data)
    }
    #[test]
    fn removable_identity_survives_mount_and_system_disks_are_protected() {
        use serde_json::json;
        let disk = |mount: Value, system: bool| {
            json!({
                "blockdevices": [
                    {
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
                    }
                ]
            })
        };
        let before = parse(&serde_json::to_vec(&disk(Value::Null, false)).unwrap()).unwrap();
        let after =
            parse(&serde_json::to_vec(&disk(json!("/run/media/mat/Backup"), false)).unwrap())
                .unwrap();
        assert!(before[1].drive.mountable && after[1].drive.ejectable);
        assert_eq!(before[1].drive.id, after[1].drive.id);
        let protected =
            parse(&serde_json::to_vec(&disk(json!("/media/Backup"), true)).unwrap()).unwrap();
        assert!(!protected[1].drive.ejectable);
    }

    #[test]
    fn eject_inventory_includes_mounts_that_the_sidebar_omits() -> io::Result<()> {
        let volumes = parse(br#"{"blockdevices":[
            {"type":"disk","name":"/dev/sdz","hotplug":true,"children":[
                {"type":"part","name":"/dev/sdz1","fstype":"ext4","label":"Camera","mountpoints":["/media/camera"]},
                {"type":"part","name":"/dev/sdz2","fstype":"ext4","label":"Photos","mountpoints":["/exports/photos"]},
                {"type":"part","name":"/dev/sdz3","children":[
                    {"type":"crypt","name":"/dev/private","label":"Work","mountpoints":["/exports/work"]}
                ]}
            ]},
            {"type":"disk","name":"/dev/sdy","hotplug":true,"children":[
                {"type":"part","name":"/dev/sdy1","fstype":"ext4","label":"Other","mountpoints":["/media/other"]}
            ]}
        ]}"#)?;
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
        let volumes = parse(br#"{"blockdevices":[{"type":"disk","name":"/dev/sdz","hotplug":true,"children":[
            {"type":"part","name":"/dev/sdz1","fstype":"ext4","label":"Camera","mountpoints":["/media/Camera Disk"]}
        ]}]}"#)?;
        let mut calls = Vec::new();
        eject(&volumes[1], |program, args| {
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
        let error = eject(&volumes[1], |_, _| {
            calls += 1;
            Err(io::Error::other("Device or resource busy"))
        })
        .expect_err("busy drive must stay mounted");
        assert_eq!(calls, 1);
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(error.to_string().contains("“Camera” is in use."));
        Ok(())
    }
}
#[cfg(target_os = "linux")]
fn volumes() -> io::Result<Vec<Volume>> {
    linux::read()
}
#[cfg(target_os = "macos")]
fn volumes() -> io::Result<Vec<Volume>> {
    use std::fs;
    let mut rows = vec![root()];
    for entry in fs::read_dir("/Volumes")? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path();
        let Some(p) = path.to_str() else { continue };
        let Ok(bytes) = run("/usr/sbin/diskutil", &["info", "-plist", p]) else {
            continue;
        };
        let Ok(info) = plist::Value::from_reader(std::io::Cursor::new(bytes)) else {
            continue;
        };
        let Some(info) = info.as_dictionary() else {
            continue;
        };
        let field = |k: &str| info.get(k).and_then(plist::Value::as_string);
        if field("MountPoint") != Some(p) {
            continue;
        }
        let Some(device) = field("DeviceIdentifier")
            .filter(|s| s.starts_with("disk") && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        else {
            continue;
        };
        let name = field("VolumeName").unwrap_or(p).to_owned();
        let external = info.get("Internal").and_then(plist::Value::as_boolean) == Some(false);
        rows.push(Volume {
            disk_mounts: Arc::from([DriveMount {
                name: name.clone(),
                path: path.clone(),
            }]),
            drive: Drive {
                id: stable(&[device, field("VolumeUUID").unwrap_or(""), p]),
                name,
                mount_point: Some(path),
                ejectable: external,
                mountable: false,
            },
            device: device.to_owned(),
        });
    }
    Ok(rows)
}
