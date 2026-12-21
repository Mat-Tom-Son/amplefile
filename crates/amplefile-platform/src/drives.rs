//! Discover drives through the operating system. Actions re-resolve the drive
//! immediately before invoking the system utility, then verify the mount.
use crate::error::DriveProblem;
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
    #[cfg(target_os = "linux")]
    disk: Option<Arc<linux::Disk>>,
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
    pub fn prepare(id: &str) -> crate::PlatformResult<Self> {
        let volume = resolve(id)?;
        if !volume.drive.ejectable {
            return Err(DriveProblem::EjectDenied(volume.drive.name).into());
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

    pub fn eject(&self) -> crate::PlatformResult<()> {
        let current = Self::prepare(&self.volume.drive.id)?;
        if current.volume.device != self.volume.device
            || current.volume.disk_mounts != self.volume.disk_mounts
        {
            return Err(DriveProblem::Changed.into());
        }
        #[cfg(target_os = "linux")]
        {
            if current.volume.disk != self.volume.disk {
                return Err(DriveProblem::Changed.into());
            }
            linux::eject(&current.volume)
        }
        #[cfg(target_os = "macos")]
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
        #[cfg(target_os = "linux")]
        disk: None,
    }
}
fn no_drive() -> io::Error {
    DriveProblem::Unavailable.into()
}
fn run(program: &str, args: &[&str]) -> crate::PlatformResult<Vec<u8>> {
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
            return Err(DriveProblem::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(15));
    };
    let output = out.join().map_err(|_| DriveProblem::OutputUnavailable)??;
    let error = err.join().map_err(|_| DriveProblem::OutputUnavailable)??;
    if !status.success() {
        return Err(crate::PlatformError::failure(
            String::from_utf8_lossy(&error).trim().to_owned(),
        ));
    }
    if output.len() > 4 * 1024 * 1024 {
        return Err(DriveProblem::ListingTooLarge.into());
    }
    Ok(output)
}
pub fn drives() -> crate::PlatformResult<Vec<Drive>> {
    Ok(volumes()?.into_iter().map(|v| v.drive).collect())
}
fn resolve(id: &str) -> crate::PlatformResult<Volume> {
    volumes()?
        .into_iter()
        .find(|v| v.drive.id == id)
        .ok_or_else(no_drive)
        .map_err(Into::into)
}
pub fn mount_drive(id: &str) -> crate::PlatformResult<PathBuf> {
    let selected = resolve(id)?;
    if let Some(path) = selected.drive.mount_point {
        return Ok(path);
    }
    if !selected.drive.mountable {
        return Err(DriveProblem::MountDenied.into());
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
        .map_err(Into::into)
}
#[cfg(target_os = "macos")]
fn unmount(selected: Volume) -> crate::PlatformResult<()> {
    run("/usr/sbin/diskutil", &["unmount", &selected.device])?;
    if volumes()?
        .iter()
        .any(|v| v.drive.id == selected.drive.id && v.drive.mount_point.is_some())
    {
        return Err(DriveProblem::StillMounted.into());
    }
    Ok(())
}
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
fn volumes() -> crate::PlatformResult<Vec<Volume>> {
    linux::read()
}
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{MacMounts, MacVolumeBinding, MacVolumeMatch, mac_drives};
#[cfg(target_os = "macos")]
fn volumes() -> crate::PlatformResult<Vec<Volume>> {
    mac_volumes(None)
}
#[cfg(target_os = "macos")]
fn mac_volumes(mut mounts: Option<&mut MacMounts>) -> crate::PlatformResult<Vec<Volume>> {
    use std::fs;
    let mut rows = vec![root()];
    for entry in fs::read_dir("/Volumes")? {
        let entry = entry?;
        let kind = entry.file_type()?;
        // macOS publishes the startup disk's current name as a link to /.
        // Label the existing root row without following links as other drives.
        if kind.is_symlink() && fs::read_link(entry.path()).is_ok_and(|p| p == Path::new("/")) {
            rows[0].drive.name = entry.file_name().to_string_lossy().into_owned();
        }
        if !kind.is_dir() {
            continue;
        }
        let path = entry.path();
        // A failed diskutil probe is not evidence that a mount disappeared.
        if let Some(table) = mounts.as_deref_mut() {
            table.observe(&path, None);
        }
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
        if let Some(table) = mounts.as_deref_mut() {
            table.observe(&path, field("VolumeUUID").map(|uuid| (uuid, device)));
        }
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
