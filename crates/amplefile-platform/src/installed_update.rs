//! A system package can replace the installed preview while it is running.
use amplefile_core::{
    identity::{APP_ID, INSTALLED_DESKTOP, PACKAGE, RPM_REPO_ID, RPM_REPO_PATH, VERSION},
    rpm_installation,
};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Read,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

type FileIdentity = (u64, u64, i64, i64);

fn identity(meta: &fs::Metadata) -> FileIdentity {
    (meta.dev(), meta.ino(), meta.mtime(), meta.mtime_nsec())
}

fn executable(path: &Path) -> Option<(FileIdentity, u64)> {
    let meta = fs::metadata(path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .then_some((identity(&meta), meta.len()))
}

fn version(value: &str) -> Option<[u64; 3]> {
    let mut parts = value.split('.');
    let components = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(components)
}

pub struct Monitor {
    desktop: PathBuf,
    running: FileIdentity,
    current: [u64; 3],
    running_engine: Option<FileIdentity>,
    running_installation: Option<FileIdentity>,
    seen: Option<(FileIdentity, FileIdentity, FileIdentity, String)>,
}

fn repository_enabled(text: &str, id: &str) -> bool {
    let mut section = None;
    let mut found = false;
    let mut enabled = true;
    for line in text.lines().map(str::trim) {
        if let Some(header) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = Some(header.trim());
            found |= section == Some(id);
        } else if section == Some(id)
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("enabled")
        {
            enabled = !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "0" | "no" | "false" | "off"
            );
        }
    }
    found && enabled
}

impl Monitor {
    pub fn for_running_installation() -> Option<Self> {
        rpm_installation::running()?;
        if !fs::read_to_string(RPM_REPO_PATH)
            .is_ok_and(|repo| repository_enabled(&repo, RPM_REPO_ID))
        {
            return None;
        }
        Self::new(
            Path::new(INSTALLED_DESKTOP),
            Path::new("/proc/self/exe"),
            VERSION,
        )
    }

    fn new(desktop: &Path, process: &Path, current: &str) -> Option<Self> {
        let running = identity(&fs::metadata(process).ok()?);
        let parent = desktop.parent()?;
        let running_engine =
            executable(&parent.join("amplefile-engine")).map(|(identity, _)| identity);
        let running_installation =
            if executable(desktop).is_some_and(|(identity, _)| identity == running) {
                read_installation(parent)
                    .filter(|(_, record)| record["applicationVersion"] == current)
                    .map(|(identity, _)| identity)
            } else {
                None
            };
        Some(Self {
            desktop: desktop.to_owned(),
            running,
            running_engine,
            running_installation,
            current: version(current)?,
            seen: None,
        })
    }

    pub fn poll(&mut self) -> Option<String> {
        let next = self.candidate();
        let stable = next
            .as_ref()
            .is_some_and(|candidate| self.seen.as_ref() == Some(candidate));
        self.seen = next;
        stable
            .then(|| self.seen.as_ref().map(|(_, _, _, version)| version.clone()))
            .flatten()
    }

    fn candidate(&self) -> Option<(FileIdentity, FileIdentity, FileIdentity, String)> {
        let parent = self.desktop.parent()?;
        let installed_desktop = self.desktop.canonicalize().ok()?;
        let installed_engine = parent.join("amplefile-engine").canonicalize().ok()?;
        if installed_desktop.parent() != installed_engine.parent() {
            return None;
        }
        let (desktop, bytes) = executable(&installed_desktop)?;
        let (engine, engine_bytes) = executable(&installed_engine)?;
        if desktop == self.running && self.running_engine == Some(engine) {
            return None;
        }
        let (install, record) = read_installation(parent)?;
        let installed = record["applicationVersion"].as_str()?;
        // A same-version package can replace a binary with one of the same size.
        // Wait for the package record to change as well as the installed binaries.
        let replacement =
            version(installed)? != self.current || self.running_installation != Some(install);
        (record["files"]["amplefile-desktop"]["bytes"] == bytes
            && record["files"]["amplefile-engine"]["bytes"] == engine_bytes
            && replacement)
            .then(|| (desktop, engine, install, installed.to_owned()))
    }
}

fn read_installation(parent: &Path) -> Option<(FileIdentity, Value)> {
    let file = File::open(parent.join("installed-update.json")).ok()?;
    let install = identity(&file.metadata().ok()?);
    let record: Value = serde_json::from_reader(file.take(8 * 1024)).ok()?;
    (record["version"] == 1 && record["packageName"] == PACKAGE && record["appId"] == APP_ID)
        .then_some((install, record))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::symlink;

    #[test]
    fn enrollment_requires_amplefiles_enabled_repository_section() {
        for (entry, enabled) in [
            ("", false),
            ("[another]\nenabled=1\n", false),
            ("[amplefile]\n# enabled=0\n", true),
            ("[amplefile]\nenabled = 0\n[another]\nenabled=1\n", false),
            ("[another]\nenabled=0\n[ amplefile ]\nEnabled=1\n", true),
            (
                "[amplefile]\nenabled=yes\n[amplefile]\nEnabled=Off\n",
                false,
            ),
            ("[amplefile]\nENABLED=FALSE\n", false),
            ("[amplefile]\nenabled=No\n", false),
        ] {
            assert_eq!(repository_enabled(entry, "amplefile"), enabled, "{entry}");
        }
    }

    #[test]
    fn replaced_desktop_waits_for_the_engine_link_to_select_the_same_release() -> std::io::Result<()>
    {
        let scratch = tempfile::tempdir()?;
        let root = scratch.path();
        let previous = root.join("releases/0.4.2-1");
        let next = root.join("releases/0.4.3-1");
        let names = ["amplefile-desktop", "amplefile-engine"];
        for folder in [&previous, &next] {
            fs::create_dir_all(folder)?;
            for name in names {
                let binary = folder.join(name);
                fs::write(&binary, b"executable")?;
                fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
            }
        }
        for name in names {
            symlink(previous.join(name), root.join(name))?;
        }
        let desktop = root.join(names[0]);
        let mut monitor =
            Monitor::new(&desktop, &previous.join(names[0]), "0.4.2").expect("running package");
        fs::write(
            root.join("installed-update.json"),
            json!({
                "version":1, "packageName":PACKAGE, "appId":APP_ID, "applicationVersion":"0.4.3",
                "files":{"amplefile-desktop":{"bytes":10}, "amplefile-engine":{"bytes":10}}
            })
            .to_string(),
        )?;
        let switch = |name| -> std::io::Result<()> {
            let path = root.join(name);
            fs::remove_file(&path)?;
            symlink(next.join(name), path)
        };
        switch(names[0])?;
        assert!(monitor.poll().is_none());
        assert!(monitor.poll().is_none());
        switch(names[1])?;
        assert!(monitor.poll().is_none());
        assert_eq!(monitor.poll().as_deref(), Some("0.4.3"));
        Ok(())
    }

    #[test]
    fn offers_stable_preview_installations_on_either_side_of_current_version() -> std::io::Result<()>
    {
        let fixture = tempfile::tempdir()?;
        let desktop = fixture.path().join("amplefile-desktop");
        let engine = fixture.path().join("amplefile-engine");
        let running = fixture.path().join("running");
        fs::write(&desktop, b"desktop")?;
        fs::write(&engine, b"engine")?;
        fs::set_permissions(&desktop, fs::Permissions::from_mode(0o755))?;
        fs::set_permissions(&engine, fs::Permissions::from_mode(0o755))?;
        fs::hard_link(&desktop, &running)?;
        let mut monitor = Monitor::new(&desktop, &running, "0.9.0").expect("running fixture");
        let manifest =
            |package, app, version| {
                fs::write(fixture.path().join("installed-update.json"), json!({
                "version":1, "packageName":package, "appId":app, "applicationVersion":version,
                "files":{"amplefile-desktop":{"bytes":7}, "amplefile-engine":{"bytes":6}}
            }).to_string())
            };
        manifest(PACKAGE, APP_ID, "0.10.0")?;
        assert_eq!(monitor.poll(), None, "same executable");
        fs::remove_file(&desktop)?;
        fs::write(&desktop, b"updated")?;
        fs::set_permissions(&desktop, fs::Permissions::from_mode(0o755))?;
        for (package, app, version) in [
            (PACKAGE, APP_ID, "invalid"),
            ("amplefile", APP_ID, "0.10.0"),
            (PACKAGE, "org.other.App", "0.10.0"),
        ] {
            manifest(package, app, version)?;
            assert_eq!(monitor.poll(), None);
            assert_eq!(monitor.poll(), None);
        }
        for installed in ["0.8.0", "0.10.0"] {
            manifest(PACKAGE, APP_ID, installed)?;
            assert_eq!(monitor.poll(), None, "wait for a stable observation");
            assert_eq!(monitor.poll().as_deref(), Some(installed));
        }
        fs::write(&engine, b"unfinished")?;
        assert_eq!(monitor.poll(), None);
        Ok(())
    }

    #[test]
    fn same_version_engine_replacement_waits_for_republished_package_record() -> std::io::Result<()>
    {
        let scratch = tempfile::tempdir()?;
        let desktop = scratch.path().join("amplefile-desktop");
        let engine = scratch.path().join("amplefile-engine");
        for binary in [&desktop, &engine] {
            fs::write(binary, b"binary")?;
            fs::set_permissions(binary, fs::Permissions::from_mode(0o755))?;
        }
        let publish =
            || -> std::io::Result<()> {
                let staged = scratch.path().join("new-record.json");
                fs::write(&staged, json!({
                "version":1,"packageName":PACKAGE,"appId":APP_ID,"applicationVersion":"0.9.0",
                "files":{
                    "amplefile-desktop":{"bytes":6,"sha256":"a".repeat(64)},
                    "amplefile-engine":{"bytes":6,"sha256":"b".repeat(64)}
                }
            }).to_string())?;
                fs::rename(staged, scratch.path().join("installed-update.json"))
            };
        publish()?;
        let mut monitor = Monitor::new(&desktop, &desktop, "0.9.0").expect("installed fixture");
        let newer = scratch.path().join("new");
        fs::write(&newer, b"binary")?;
        fs::set_permissions(&newer, fs::Permissions::from_mode(0o755))?;
        fs::rename(newer, engine)?;
        assert!(monitor.poll().is_none());
        assert!(monitor.poll().is_none());
        publish()?;
        assert!(monitor.poll().is_none());
        assert_eq!(monitor.poll().as_deref(), Some("0.9.0"));
        Ok(())
    }
}
