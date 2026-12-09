//! A system package can replace the installed preview while it is running.
use amplefile_core::identity::{APP_ID, INSTALLED_DESKTOP, PACKAGE};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Read,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

type FileIdentity = (u64, u64, i64, i64);

fn executable(path: &Path) -> Option<(FileIdentity, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then_some((
        (meta.dev(), meta.ino(), meta.mtime(), meta.mtime_nsec()),
        meta.len(),
    ))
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
    running_digests: Option<[String; 2]>,
    seen: Option<(FileIdentity, FileIdentity, String)>,
}

impl Monitor {
    pub fn for_running_preview(current: &str) -> Option<Self> {
        let running = fs::read_link("/proc/self/exe").ok()?;
        if running != Path::new(INSTALLED_DESKTOP)
            && running.as_os_str() != format!("{INSTALLED_DESKTOP} (deleted)").as_str()
        {
            return None;
        }
        Self::new(
            Path::new(INSTALLED_DESKTOP),
            Path::new("/proc/self/exe"),
            current,
        )
    }

    fn new(desktop: &Path, process: &Path, current: &str) -> Option<Self> {
        let process = fs::metadata(process).ok()?;
        let running = (
            process.dev(),
            process.ino(),
            process.mtime(),
            process.mtime_nsec(),
        );
        let parent = desktop.parent()?;
        let running_engine =
            executable(&parent.join("amplefile-engine")).map(|(identity, _)| identity);
        let running_digests =
            if executable(desktop).is_some_and(|(identity, _)| identity == running) {
                read_installation(parent)
                    .filter(|record| record["applicationVersion"] == current)
                    .and_then(|record| digests(&record))
            } else {
                None
            };
        Some(Self {
            desktop: desktop.to_owned(),
            running,
            running_engine,
            running_digests,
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
            .then(|| self.seen.as_ref().map(|(_, _, version)| version.clone()))
            .flatten()
    }

    fn candidate(&self) -> Option<(FileIdentity, FileIdentity, String)> {
        let parent = self.desktop.parent()?;
        let (desktop, bytes) = executable(&self.desktop)?;
        let (engine, engine_bytes) = executable(&parent.join("amplefile-engine"))?;
        if desktop == self.running && self.running_engine == Some(engine) {
            return None;
        }
        let record = read_installation(parent)?;
        let installed = record["applicationVersion"].as_str()?;
        let order = version(installed)?.cmp(&self.current);
        let same_version_replacement = order.is_eq()
            && self
                .running_digests
                .as_ref()
                .zip(digests(&record))
                .is_some_and(|(running, installed)| running != &installed);
        (record["files"]["amplefile-desktop"]["bytes"] == bytes
            && record["files"]["amplefile-engine"]["bytes"] == engine_bytes
            && (order.is_gt() || same_version_replacement))
            .then(|| (desktop, engine, installed.to_owned()))
    }
}

fn read_installation(parent: &Path) -> Option<Value> {
    let record: Value = serde_json::from_reader(
        File::open(parent.join("installed-update.json"))
            .ok()?
            .take(8 * 1024),
    )
    .ok()?;
    (record["version"] == 1 && record["packageName"] == PACKAGE && record["appId"] == APP_ID)
        .then_some(record)
}

fn digests(record: &Value) -> Option<[String; 2]> {
    let digest = |name: &str| {
        record["files"][name]["sha256"]
            .as_str()
            .filter(|value| value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_owned)
    };
    Some([digest("amplefile-desktop")?, digest("amplefile-engine")?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn offers_only_a_stable_newer_preview_installation() -> std::io::Result<()> {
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
            (PACKAGE, APP_ID, "0.8.0"),
            (PACKAGE, APP_ID, "0.9.0"),
            ("amplefile", APP_ID, "0.10.0"),
            (PACKAGE, "com.amplefile.desktop", "0.10.0"),
        ] {
            manifest(package, app, version)?;
            assert_eq!(monitor.poll(), None);
            assert_eq!(monitor.poll(), None);
        }
        manifest(PACKAGE, APP_ID, "0.10.0")?;
        assert_eq!(monitor.poll(), None, "wait for a stable observation");
        assert_eq!(monitor.poll().as_deref(), Some("0.10.0"));
        fs::write(&engine, b"unfinished")?;
        assert_eq!(monitor.poll(), None);
        Ok(())
    }

    #[test]
    fn same_version_engine_replacement_has_to_change_its_package_digest() -> std::io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let desktop = scratch.path().join("amplefile-desktop");
        let engine = scratch.path().join("amplefile-engine");
        for binary in [&desktop, &engine] {
            fs::write(binary, b"binary")?;
            fs::set_permissions(binary, fs::Permissions::from_mode(0o755))?;
        }
        let record =
            |engine_digest: &str| {
                fs::write(scratch.path().join("installed-update.json"), json!({
                "version":1,"packageName":PACKAGE,"appId":APP_ID,"applicationVersion":"0.9.0",
                "files":{
                    "amplefile-desktop":{"bytes":6,"sha256":"a".repeat(64)},
                    "amplefile-engine":{"bytes":6,"sha256":engine_digest.repeat(64)}
                }
            }).to_string())
            };
        record("b")?;
        let mut monitor = Monitor::new(&desktop, &desktop, "0.9.0").expect("installed fixture");
        let newer = scratch.path().join("new");
        fs::write(&newer, b"update")?;
        fs::set_permissions(&newer, fs::Permissions::from_mode(0o755))?;
        fs::rename(newer, engine)?;
        assert!(monitor.poll().is_none());
        assert!(monitor.poll().is_none());
        record("c")?;
        assert!(monitor.poll().is_none());
        assert_eq!(monitor.poll().as_deref(), Some("0.9.0"));
        Ok(())
    }
}
