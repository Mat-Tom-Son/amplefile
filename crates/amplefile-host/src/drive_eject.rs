//! Eject only while every Connected Folder on the disk is idle. The window
//! supplies a drive ID and the platform resolves the disk's live mounts.
use super::*;
use amplefile_platform::{DriveMount, EjectPlan};

impl Server {
    pub(super) fn eject_drive(&self, id: &str, registry: &Registry) -> io::Result<Value> {
        // window_operation holds the work fence while this plan is checked
        // and applied, so a request cannot be admitted between the two.
        let plan = EjectPlan::prepare(id)?;
        guard_eject(
            plan.name(),
            plan.disk_mounts(),
            registry.folders(),
            |id| self.engine.has_unsettled_work(id) || self.automations.has_unsettled_work(id),
            |ids, effect| self.automations.while_folders_idle(ids, effect),
            || plan.eject(),
        )?;
        Ok(json!({"ejected":true}))
    }
}

fn guard_eject(
    drive: &str,
    mounts: &[DriveMount],
    folders: &[ConnectedFolder],
    busy: impl Fn(&str) -> bool,
    while_idle: impl FnOnce(&[String], &mut dyn FnMut() -> io::Result<()>) -> io::Result<()>,
    mut eject: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    let mut affected = Vec::new();
    for folder in folders {
        let resolved = resolve_available_ancestor(&folder.root);
        let Some(mount) = mounts
            .iter()
            .filter(|mount| {
                folder.root.starts_with(&mount.path) || resolved.starts_with(&mount.path)
            })
            .max_by_key(|mount| mount.path.components().count())
        else {
            continue;
        };
        if busy(&folder.id) {
            let reason = format!(
                "Finish or stop {}’s outstanding work before ejecting “{drive}”.",
                folder.name
            );
            let reason = if mount.name == drive {
                reason
            } else {
                format!(
                    "{reason} {} is on “{}”, which is on the same disk.",
                    folder.name, mount.name
                )
            };
            return Err(io::Error::new(io::ErrorKind::WouldBlock, reason));
        }
        affected.push(folder.id.clone());
    }
    while_idle(&affected, &mut eject)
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
    fn blocks_eject_before_any_effect_when_a_linked_folder_on_another_partition_is_busy()
    -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let path = scratch.path();
        let photos = path.join("Photos");
        let camera = path.join("Camera");
        std::fs::create_dir_all(photos.join("Field Notes"))?;
        std::fs::create_dir(&camera)?;
        symlink(&photos, path.join("linked"))?;
        let state = path.join("state");
        let mut folder = Registry::connect(&state, &photos.join("Field Notes"))?;
        folder.root = path.join("linked/Field Notes");
        let id = folder.id.clone();

        let mounts = [
            DriveMount {
                name: "Camera".into(),
                path: camera,
            },
            DriveMount {
                name: "Photos".into(),
                path: photos,
            },
        ];
        let mut ejected = false;
        let error = guard_eject(
            "Camera",
            &mounts,
            std::slice::from_ref(&folder),
            |folder| folder == id,
            |_, effect| effect(),
            || {
                ejected = true;
                Ok(())
            },
        )
        .expect_err("busy folder must protect the companion drive");
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            error.to_string(),
            "Finish or stop Field Notes’s outstanding work before ejecting “Camera”. Field Notes is on “Photos”, which is on the same disk."
        );
        assert!(!ejected);

        guard_eject(
            "Camera",
            &mounts,
            &[folder],
            |_| false,
            |ids, effect| {
                assert_eq!(ids, [id]);
                effect()
            },
            || {
                ejected = true;
                Ok(())
            },
        )?;
        assert!(ejected);
        Ok(())
    }
}
