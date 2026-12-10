//! Resolve a drive's live mounts and hold their Connected Folders through eject.
use super::*;
use amplefile_platform::{DriveMount, EjectPlan};
use std::time::Duration;

impl Server {
    pub(super) fn eject_drive(&self, id: &str, registry: &Registry) -> crate::HostResult<Value> {
        // window_action holds the work fence through the eject.
        let plan = EjectPlan::prepare(id)?;
        let mount = plan.mount_path().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "That drive isn’t connected anymore.",
            )
        })?;
        let affected = affected_folders(plan.disk_mounts(), registry.folders());
        let ids: Vec<_> = affected.iter().map(|f| f.folder.id.clone()).collect();
        self.automations.with_idle_folders(
            &ids,
            |id, removing| {
                let Some(folder) = affected.iter().find(|f| f.folder.id == id) else {
                    return io::Error::other("An affected Connected Folder changed.");
                };
                let reason = if removing { Busy::Changing } else { Busy::Automation };
                folder.refusal(plan.name(), mount, reason)
            },
            || {
                check_work(plan.name(), mount, &affected, |id| {
                    if self.engine.has_running_worker(id) {
                        Some(Busy::Working)
                    } else if self.engine.has_unsettled_work(id) {
                        Some(Busy::Outstanding)
                    } else {
                        None
                    }
                })?;
                let _pause = self.index.pause(&ids, Duration::from_secs(2)).map_err(|id| {
                    let name = affected.iter().find(|f| f.folder.id == id)
                        .map_or(id.as_str(), |f| f.folder.name.as_str());
                    io::Error::new(io::ErrorKind::WouldBlock, format!(
                        "AmpleFile is still reading “{name}” on “{}”. Try again once its drive answers.",
                        plan.name()
                    ))
                })?;
                plan.eject().map_err(Into::into)
            },
        )?;
        Ok(json!({"ejected":true}))
    }
}

#[derive(Clone, Copy)]
enum Busy {
    Changing,
    Working,
    Outstanding,
    Automation,
}

struct Affected<'a> {
    folder: &'a ConnectedFolder,
    mount: &'a DriveMount,
}

impl Affected<'_> {
    fn refusal(&self, drive: &str, selected_mount: &Path, reason: Busy) -> io::Error {
        let name = &self.folder.name;
        let mut reason = match reason {
            Busy::Changing => format!(
                "Wait for the current change to {name} to finish before ejecting “{drive}”."
            ),
            Busy::Working => format!(
                "{name}’s Worker is working. Wait for it to finish, or stop it, before ejecting “{drive}”."
            ),
            Busy::Outstanding => {
                format!("Finish or stop {name}’s outstanding work before ejecting “{drive}”.")
            }
            Busy::Automation => format!(
                "“{drive}” can’t be ejected while {name} has running work. An Automation is using an affected Connected Folder."
            ),
        };
        if self.mount.path != selected_mount {
            let mount = &self.mount.name;
            reason.push_str(&format!(
                " {name} is on “{mount}”, which is on the same disk and is ejected with it."
            ));
        }
        io::Error::new(io::ErrorKind::WouldBlock, reason)
    }
}

fn affected_folders<'a>(
    mounts: &'a [DriveMount],
    folders: &'a [ConnectedFolder],
) -> Vec<Affected<'a>> {
    folders
        .iter()
        .filter_map(|folder| {
            let resolved = resolve_available_ancestor(&folder.root);
            let mount = mounts
                .iter()
                .filter(|mount| {
                    folder.root.starts_with(&mount.path) || resolved.starts_with(&mount.path)
                })
                .max_by_key(|mount| mount.path.components().count())?;
            Some(Affected { folder, mount })
        })
        .collect()
}

fn check_work(
    drive: &str,
    mount: &Path,
    affected: &[Affected<'_>],
    busy: impl Fn(&str) -> Option<Busy>,
) -> crate::HostResult<()> {
    for folder in affected {
        if let Some(reason) = busy(&folder.folder.id) {
            return Err(folder.refusal(drive, mount, reason).into());
        }
    }
    Ok(())
}

fn resolve_available_ancestor(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(base) = std::fs::canonicalize(ancestor)
            && let Ok(suffix) = path.strip_prefix(ancestor)
        {
            return base.join(suffix);
        }
    }
    path.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn linked_folder_protects_the_companion_mount_even_when_the_labels_match() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let path = scratch.path();
        let photos = path.join("Photos");
        let camera = path.join("Camera");
        std::fs::create_dir_all(photos.join("Field Notes"))?;
        std::fs::create_dir(&camera)?;
        symlink(&photos, path.join("linked"))?;
        let mut folder = Registry::connect(&path.join("state"), &photos.join("Field Notes"))?;
        folder.root = path.join("linked/Field Notes");
        let mounts = [
            DriveMount {
                name: "Camera".into(),
                path: camera,
            },
            DriveMount {
                name: "Camera".into(),
                path: photos,
            },
        ];
        let affected = affected_folders(&mounts, std::slice::from_ref(&folder));
        for (reason, expected) in [
            (
                Busy::Changing,
                "Wait for the current change to Field Notes to finish before ejecting “Camera”.",
            ),
            (
                Busy::Working,
                "Field Notes’s Worker is working. Wait for it to finish, or stop it, before ejecting “Camera”.",
            ),
            (
                Busy::Outstanding,
                "Finish or stop Field Notes’s outstanding work before ejecting “Camera”.",
            ),
        ] {
            for mount in &mounts {
                let error = check_work("Camera", &mount.path, &affected, |id| {
                    (id == folder.id).then_some(reason)
                })
                .expect_err("work on either mount must prevent eject");
                assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
                let tail = if mount == &mounts[0] {
                    " Field Notes is on “Camera”, which is on the same disk and is ejected with it."
                } else {
                    ""
                };
                assert_eq!(error.to_string(), format!("{expected}{tail}"));
            }
        }
        check_work("Camera", &mounts[0].path, &affected, |_| None).map_err(Into::into)
    }
}
