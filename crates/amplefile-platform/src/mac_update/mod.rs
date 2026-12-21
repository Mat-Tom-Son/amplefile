//! Only a distribution bundle enrolls. GitHub selects the latest published
//! Mac release. No update URL comes from a remote manifest or app preference.
//! Squirrel.Mac validates the update against the running app's designated
//! requirement before handing replacement and relaunch to ShipIt.

mod archive;
mod installer;
#[cfg(test)]
mod tests;
pub use archive::{Download, verify_packaged_archive};
pub use installer::{Installation, InstallationState};

use amplefile_core::identity::{self, PRODUCT};
use serde::Deserialize;
use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub fn enrolled() -> bool {
    identity::MAC_BUILD == "distribution"
}

#[derive(Debug, PartialEq, Eq)]
pub enum Availability {
    Current,
    ReadOnlyVolume,
    RequiresMac { version: String, minimum: String },
    Available(Release),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    version: String,
    minimum: String,
    archive: Artifact,
    url: String,
    cache: PathBuf,
}

#[derive(Deserialize, Debug, PartialEq, Eq)]
struct Artifact {
    name: String,
    bytes: u64,
    sha256: String,
}

#[derive(Deserialize, Debug, PartialEq, Eq)]
struct Repository {
    owner: String,
    repo: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Config {
    provider: String,
    owner: String,
    repo: String,
    release_type: String,
    updater_cache_dir_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    product_name: String,
    feed: Repository,
    platform: String,
    arch: String,
    version: String,
    unsigned_smoke_build: bool,
    runtime: Option<String>,
    minimum_system_version: Option<String>,
    artifacts: Vec<Artifact>,
}

struct Feed {
    repository: Repository,
    cache: PathBuf,
}

impl Feed {
    fn read(bytes: &[u8], home: PathBuf) -> io::Result<Self> {
        // The packager emits the JSON subset of YAML in the signed app.
        let config: Config = serde_json::from_slice(bytes)?;
        if config.provider != "github"
            || config.release_type != "release"
            || !valid_component(&config.owner)
            || !valid_component(&config.repo)
            || !valid_component(&config.updater_cache_dir_name)
            || !home.is_absolute()
        {
            return Err(invalid("Invalid Mac release configuration."));
        }
        Ok(Self {
            repository: Repository {
                owner: config.owner,
                repo: config.repo,
            },
            cache: home
                .join("Library/Caches")
                .join(config.updater_cache_dir_name),
        })
    }

    fn base(&self) -> String {
        format!(
            "https://github.com/{}/{}/releases",
            self.repository.owner, self.repository.repo
        )
    }

    fn check(&self, current: &str, system: &str) -> io::Result<Availability> {
        let url = format!(
            "{}/latest/download/{PRODUCT}-mac-release-manifest.json",
            self.base()
        );
        let response = fetch(&url, Duration::from_secs(30))?;
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 1024 * 1024 {
            return Err(invalid("The release manifest is too large."));
        }
        self.select(&bytes, current, system)
    }

    fn select(&self, bytes: &[u8], current: &str, system: &str) -> io::Result<Availability> {
        let manifest: Manifest = serde_json::from_slice(bytes)?;
        if manifest.product_name != PRODUCT
            || manifest.feed != self.repository
            || manifest.platform != "darwin"
            || manifest.arch != "arm64"
            || manifest.unsigned_smoke_build
        {
            return Err(invalid(
                "This release is for another app, feed or platform.",
            ));
        }
        let version = manifest.version;
        let latest = version_parts(&version, false)?;
        let name = format!("{PRODUCT}-{version}-mac-arm64.zip");
        let mut archives = manifest
            .artifacts
            .into_iter()
            .filter(|a| a.name.ends_with(".zip"));
        let archive = archives
            .next()
            .filter(|item| {
                item.name == name
                    && item.bytes > 0
                    && item.bytes < u64::MAX
                    && item.sha256.len() == 64
                    && item
                        .sha256
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            })
            .ok_or_else(|| invalid("No matching signed Mac ZIP in the release manifest."))?;
        if archives.next().is_some() {
            return Err(invalid("More than one update archive was declared."));
        }
        // Previous Electron manifests omit the native minimum. They may
        // confirm that this version is current, never trigger a replacement.
        if latest <= version_parts(current, false)? {
            return Ok(Availability::Current);
        }
        if manifest.runtime.as_deref() != Some("rust") {
            return Err(invalid(
                "The new version is missing its native release metadata.",
            ));
        }
        let minimum = manifest
            .minimum_system_version
            .ok_or_else(|| invalid("No minimum macOS version."))?;
        if version_parts(&minimum, true)? > version_parts(system, true)? {
            return Ok(Availability::RequiresMac { version, minimum });
        }
        Ok(Availability::Available(Release {
            url: format!("{}/download/v{version}/{name}", self.base()),
            cache: self.cache.clone(),
            version,
            minimum,
            archive,
        }))
    }
}

impl Release {
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn bytes(&self) -> u64 {
        self.archive.bytes
    }
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn valid_component(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn version_parts(version: &str, os: bool) -> io::Result<[u32; 3]> {
    let mut parts = version.split('.');
    let mut numbers = [0_u32; 3];
    for (i, number) in numbers.iter_mut().enumerate() {
        match parts.next() {
            Some(value) => {
                *number = value
                    .parse::<u32>()
                    .ok()
                    .filter(|v| v.to_string() == value)
                    .ok_or_else(|| invalid("Invalid version component."))?;
            }
            None if os && i == 2 => break,
            None => return Err(invalid("Incomplete version.")),
        }
    }
    if parts.next().is_some() {
        return Err(invalid("Unexpected version suffix."));
    }
    Ok(numbers)
}

fn fetch(url: &str, deadline: Duration) -> io::Result<ureq::Response> {
    let response = ureq::AgentBuilder::new()
        .https_only(true)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .timeout(deadline)
        .redirects(5)
        .user_agent(&format!("{PRODUCT}/{}", identity::VERSION))
        .build()
        .get(url)
        .set("Accept-Encoding", "identity")
        .call()
        .map_err(|_| io::Error::other("Could not reach the Mac release server."))?;
    if response.status() != 200 {
        return Err(invalid(
            "The Mac release server did not return a complete file.",
        ));
    }
    Ok(response)
}

// Our local Squirrel request skips its HTTP-only volume check. Use the
// mount flag so an administrator-owned app can still update on a writable disk.
fn on_read_only_volume(executable: &Path) -> io::Result<bool> {
    use rustix::fs::{StatVfsMountFlags, statvfs};
    Ok(statvfs(executable)?
        .f_flag
        .contains(StatVfsMountFlags::RDONLY))
}

pub fn check() -> io::Result<Availability> {
    if !enrolled() {
        return Err(invalid("This build is not enrolled in automatic updates."));
    }
    let exe = env::current_exe()?;
    if on_read_only_volume(&exe)? {
        return Ok(Availability::ReadOnlyVolume);
    }
    let contents = exe
        .parent()
        .and_then(|p| p.parent())
        .ok_or_else(|| invalid("Open the installed Mac app."))?;
    let config = fs::read(contents.join("Resources/app-update.yml"))?;
    let home = env::var_os("HOME").ok_or_else(|| invalid("Missing home directory."))?;
    let feed = Feed::read(&config, PathBuf::from(home))?;
    archive::reclaim_interrupted(&feed.cache);
    let system = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()?;
    if !system.status.success() {
        return Err(invalid("Missing macOS version."));
    }
    feed.check(
        identity::VERSION,
        String::from_utf8_lossy(&system.stdout).trim(),
    )
}
