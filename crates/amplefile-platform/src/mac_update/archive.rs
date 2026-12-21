//! The downloaded ZIP stays inert in a private directory until the person
//! confirms a restart. Only Squirrel.Mac performs extraction and installation.
use super::{PRODUCT, Release, fetch, invalid, version_parts};
use amplefile_core::identity;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;
use url::Url;
use zip::ZipArchive;

#[derive(Debug)]
pub struct Download {
    storage: TempDir,
    _lease: File,
    path: PathBuf,
    verified: fs::Metadata,
    version: String,
}

impl Download {
    pub fn version(&self) -> &str {
        &self.version
    }

    // The ZIP can sit ready for hours. Bind the restart to the file verified
    // during download. Recheck the version here independently of feed selection
    // and create the single-use local request only at the point of handoff.
    pub(super) fn prepare_request(&self, current: &str) -> io::Result<PathBuf> {
        if version_parts(&self.version, false)? <= version_parts(current, false)? {
            return Err(invalid("The update must be newer than the running app."));
        }
        let now = fs::symlink_metadata(&self.path)?;
        let saved = &self.verified;
        if !now.is_file()
            || now.dev() != saved.dev()
            || now.ino() != saved.ino()
            || now.len() != saved.len()
            || now.ctime() != saved.ctime()
            || now.ctime_nsec() != saved.ctime_nsec()
            || now.modified()? != saved.modified()?
            || now.mode() != saved.mode()
        {
            return Err(invalid("The verified update ZIP changed."));
        }
        let url =
            Url::from_file_path(&self.path).map_err(|_| invalid("Invalid update ZIP path."))?;
        let request = self.storage.path().join("update.json");
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o400)
            .open(&request)?;
        serde_json::to_writer(
            &mut output,
            &serde_json::json!({
                "url": url.as_str(), "name": self.version
            }),
        )?;
        Ok(request)
    }
}

const TEMP_PREFIX: &str = "native-download-";
const LEASE: &str = ".amplefile-download-v1";

// The process can disappear in the middle of a large download. Only reclaim
// our own cache entries, never a simultaneous second copy's open download
// or one of the older updater's cache files.
pub(super) fn reclaim_interrupted(cache: &Path) {
    let Ok(entries) = fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir())
            || !entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(TEMP_PREFIX))
        {
            continue;
        }
        let dir = entry.path();
        let lease = dir.join(LEASE);
        if !fs::symlink_metadata(&lease).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(guard) = OpenOptions::new().read(true).write(true).open(&lease) else {
            continue;
        };
        if guard.try_lock().is_err() {
            continue;
        }
        let Ok(mut items) = fs::read_dir(&dir) else {
            continue;
        };
        if items.all(|item| {
            item.is_ok_and(|item| {
                item.file_type().is_ok_and(|kind| kind.is_file())
                    && item.file_name().to_str().is_some_and(|name| {
                        name == LEASE
                            || name == "update.json"
                            || (name.starts_with(&format!("{PRODUCT}-"))
                                && name.ends_with("-mac-arm64.zip"))
                    })
            })
        }) {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

impl Release {
    pub fn download(self, progress: impl FnMut(u64)) -> io::Result<Download> {
        let response = fetch(&self.url, Duration::from_secs(30 * 60))?;
        if let Some(length) = response.header("Content-Length")
            && length.parse::<u64>().ok() != Some(self.bytes())
        {
            return Err(invalid("The update server reported a different ZIP size."));
        }
        self.receive(response.into_reader(), progress)
    }

    pub(super) fn receive(
        self,
        mut source: impl Read,
        mut progress: impl FnMut(u64),
    ) -> io::Result<Download> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.cache)?;
        let dir = tempfile::Builder::new()
            .prefix(TEMP_PREFIX)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(self.cache.canonicalize()?)?;
        let lease = File::create_new(dir.path().join(LEASE))?;
        lease.try_lock().map_err(io::Error::other)?;
        let path = dir.path().join(&self.archive.name);
        let mut output = File::create_new(&path)?;
        let mut hash = Sha256::new();
        let mut bytes = 0_u64;
        let mut buffer = vec![0; 128 * 1024];
        loop {
            let n = source.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            bytes = bytes
                .checked_add(n as u64)
                .filter(|b| *b <= self.bytes())
                .ok_or_else(|| invalid("The update ZIP is larger than declared."))?;
            output.write_all(&buffer[..n])?;
            hash.update(&buffer[..n]);
            progress(bytes);
        }
        if bytes != self.bytes() || format!("{:x}", hash.finalize()) != self.archive.sha256 {
            return Err(invalid(
                "The update ZIP did not match its release manifest.",
            ));
        }
        output.set_permissions(fs::Permissions::from_mode(0o400))?;
        let verified = output.metadata()?;
        drop(output);
        check_layout(
            &path,
            &Expected {
                name: PRODUCT,
                id: identity::PRODUCTION_APP_ID,
                version: &self.version,
                minimum: &self.minimum,
                channel: "distribution",
                command: identity::RELEASE_CLI_COMMAND,
            },
        )?;
        Ok(Download {
            storage: dir,
            _lease: lease,
            path,
            verified,
            version: self.version,
        })
    }
}

struct Expected<'a> {
    name: &'a str,
    id: &'a str,
    version: &'a str,
    minimum: &'a str,
    channel: &'a str,
    command: &'a str,
}

/// Read-only preflight for the packager. The updater always supplies the
/// distribution identity above, even when verifying a different version.
pub fn verify_packaged_archive(path: &Path, minimum: &str) -> io::Result<()> {
    if !identity::MAC_PACKAGED {
        return Err(invalid("The Mac archive check requires a packaged Engine."));
    }
    check_layout(
        path,
        &Expected {
            name: identity::MAC_EXECUTABLE,
            id: identity::APP_ID,
            version: identity::VERSION,
            minimum,
            channel: identity::MAC_BUILD,
            command: identity::CLI_COMMAND,
        },
    )
}

fn check_layout(path: &Path, expected: &Expected<'_>) -> io::Result<()> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    let app = format!("{}.app", expected.name);
    let mut names = HashSet::new();
    let mut links = HashSet::new();
    let executable = format!("{app}/Contents/MacOS/{}", expected.name);
    let mut has_executable = false;
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        let name = file.name()?;
        let relative = Path::new(name.as_ref());
        let normalized = name.strip_suffix('/').unwrap_or(&name);
        let key = normalized.to_lowercase();
        if file.enclosed_name().is_none()
            || name.contains(['\\', '\0'])
            || normalized.split('/').any(|s| s.is_empty() || s == ".")
            || !relative
                .components()
                .all(|p| matches!(p, Component::Normal(_)))
            || !(relative.starts_with(&app) || relative.starts_with("__MACOSX"))
            || !names.insert(key.clone())
        {
            return Err(invalid("Unexpected path in the update ZIP."));
        }
        if name == executable && file.is_file() && file.size() > 0 {
            has_executable = true;
        }
        if file.is_symlink() {
            let link = relative
                .strip_prefix(&app)
                .map_err(|_| invalid("Invalid update link location."))?
                .to_owned();
            let mut target = String::new();
            file.take(4097).read_to_string(&mut target)?;
            validate_link(&link, &target, expected.command)?;
            links.insert(key);
        }
    }
    if names.iter().any(|name| {
        Path::new(name)
            .ancestors()
            .skip(1)
            .any(|p| p.to_str().is_some_and(|part| links.contains(part)))
    }) {
        return Err(invalid("The update ZIP writes through a link."));
    }
    let mut info = Vec::new();
    zip.by_name(&format!("{app}/Contents/Info.plist"))?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut info)?;
    if info.len() > 1024 * 1024 {
        return Err(invalid("Unexpected update property list."));
    }
    #[derive(Deserialize)]
    struct Bundle {
        #[serde(rename = "CFBundleIdentifier")]
        id: String,
        #[serde(rename = "CFBundleExecutable")]
        executable: String,
        #[serde(rename = "CFBundleVersion")]
        build: String,
        #[serde(rename = "CFBundleShortVersionString")]
        version: String,
        #[serde(rename = "LSMinimumSystemVersion")]
        minimum: String,
        #[serde(rename = "AmpleFileBuildChannel")]
        channel: String,
    }
    let info: Bundle =
        plist::from_bytes(&info).map_err(|_| invalid("Invalid update property list."))?;
    if info.id != expected.id
        || info.channel != expected.channel
        || info.executable != expected.name
        || info.version != expected.version
        || info.build != expected.version
        || info.minimum != expected.minimum
        || !has_executable
    {
        return Err(invalid(
            "The update application does not match the offered release.",
        ));
    }
    Ok(())
}

// These are the only links created by the Mac packager. In particular the
// CLI link is the sole one that needs to traverse a parent directory.
fn validate_link(path: &Path, target: &str, command: &str) -> io::Result<()> {
    if path == Path::new("Contents/bin").join(command) && target == "../MacOS/amplefile-cli" {
        return Ok(());
    }
    for name in ["Mantle", "ReactiveObjC", "Squirrel"] {
        let base = format!("Contents/Frameworks/{name}.framework");
        if let Ok(link) = path.strip_prefix(&base)
            && ((link == Path::new("Versions/Current") && target == "A")
                || (link == Path::new("Resources") && target == "Versions/Current/Resources")
                || (link == Path::new(name) && target == format!("Versions/Current/{name}")))
        {
            return Ok(());
        }
    }
    Err(invalid("Unexpected link in the update ZIP."))
}
