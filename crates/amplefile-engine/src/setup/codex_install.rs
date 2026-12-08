//! The managed Codex package contract shared with the released desktop. A
//! first installation uses its platform pin. Updates require a supported
//! stable version and a checksum on OpenAI's matching GitHub release.
use super::{Operation, SetupAction};
use crate::{Engine, invalid, store};
use flate2::read::GzDecoder;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const BASE: &str = "https://github.com/openai/codex/releases/download";
const LATEST: &str = "https://registry.npmjs.org/@openai/codex/latest";
const MAX_ARCHIVE: u64 = 1024 * 1024 * 1024;
const MAX_EXPANDED: u64 = 4 * MAX_ARCHIVE;
#[derive(Clone)]
struct Asset {
    version: Version,
    target: &'static str,
    sha256: String,
    bytes: Option<u64>,
}
impl Asset {
    fn name(&self) -> String {
        format!("codex-package-{}.tar.gz", self.target)
    }
    fn url(&self) -> String {
        format!("{BASE}/rust-v{}/{}", self.version, self.name())
    }
}
fn pinned() -> io::Result<Asset> {
    let (target, sha, bytes) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => (
            "x86_64-unknown-linux-musl",
            "1d44b28bc4ac9937d7d3532264baa68a507ce364956a0d4ebb856f331cdee254",
            199_694_962,
        ),
        ("linux", "aarch64") => (
            "aarch64-unknown-linux-musl",
            "7821b77dda2e6283fb1f63f3165177a271da8833e857cf673c6ca1c9db3bfcc6",
            187_370_368,
        ),
        ("macos", "aarch64") => (
            "aarch64-apple-darwin",
            "55a440cb579f970abe7c79ab181e54b0ea4c419be99f333bbd868eebac9c21f0",
            165_951_869,
        ),
        _ => return Err(invalid("No managed Codex package for this platform.")),
    };
    Ok(Asset {
        version: Version::new(0, 166, 0),
        target,
        sha256: sha.into(),
        bytes: Some(bytes),
    })
}
#[derive(Deserialize, Serialize)]
struct Active {
    version: String,
}
#[derive(Deserialize, Serialize)]
struct Completed {
    version: String,
    target: String,
    sha256: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    layout_version: u64,
    version: String,
    target: String,
    entrypoint: String,
}
fn read_bounded(mut r: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut b = vec![];
    r.by_ref().take(limit as u64 + 1).read_to_end(&mut b)?;
    if b.len() > limit {
        return Err(invalid("Codex metadata exceeds the size limit."));
    }
    Ok(b)
}
fn json<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Invalid managed Codex metadata."));
    }
    Ok(serde_json::from_slice(&read_bounded(file, 64 * 1024)?)?)
}
fn sha_text(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn client() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .https_only(true)
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(15))
        .build()
}
fn fetch(http: &ureq::Agent, url: &str) -> io::Result<ureq::Response> {
    http.get(url)
        .call()
        .map_err(|e| io::Error::other(format!("Codex download failed: {e}")))
}
pub(super) fn latest_version() -> io::Result<Version> {
    Ok(newest(&client(), &pinned()?)?.version)
}

fn newest(http: &ureq::Agent, pin: &Asset) -> io::Result<Asset> {
    let version: Active = serde_json::from_slice(&read_bounded(
        fetch(http, LATEST)?.into_reader(),
        2 * 1024 * 1024,
    )?)?;
    let version = Version::parse(&version.version).map_err(io::Error::other)?;
    if !version.pre.is_empty() || !version.build.is_empty() || version < Version::new(0, 156, 0) {
        return Err(invalid(
            "The upstream version is outside the supported stable Codex range.",
        ));
    }
    if version <= pin.version {
        return Ok(pin.clone());
    }
    let url = format!("{BASE}/rust-v{version}/codex-package_SHA256SUMS");
    let checks = String::from_utf8(read_bounded(fetch(http, &url)?.into_reader(), 1024 * 1024)?)
        .map_err(io::Error::other)?;
    let name = pin.name();
    let mut matching = checks.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let filename = parts.next()?.trim_start_matches('*');
        (filename == name && sha_text(hash) && parts.next().is_none()).then_some(hash)
    });
    let sha = matching
        .next()
        .ok_or_else(|| invalid("The release omitted the package checksum."))?;
    if matching.next().is_some() {
        return Err(invalid("Duplicate Codex package checksums."));
    }
    Ok(Asset {
        version,
        sha256: sha.into(),
        bytes: None,
        ..pin.clone()
    })
}
fn private_child(root: &Path, name: &str) -> io::Result<PathBuf> {
    let child = root.join(name);
    match fs::DirBuilder::new().mode(0o700).create(&child) {
        Ok(()) => File::open(root)?.sync_all()?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(e) => return Err(e),
    }
    if !child.symlink_metadata()?.is_dir() {
        return Err(invalid("Invalid managed Codex directory."));
    }
    Ok(child)
}
fn verify_layout(runtime: &Path, asset: &Asset) -> io::Result<()> {
    if !runtime.symlink_metadata()?.is_dir() {
        return Err(invalid("Expected a managed package directory."));
    }
    let m: Manifest = json(&runtime.join("codex-package.json"))?;
    if m.layout_version != 1
        || m.version != asset.version.to_string()
        || m.target != asset.target
        || m.entrypoint != "bin/codex"
    {
        return Err(invalid(
            "The downloaded Codex package has the wrong version, platform or entrypoint.",
        ));
    }
    for name in ["bin/codex", "bin/codex-code-mode-host", "codex-path/rg"] {
        let p = runtime.join(name);
        let m = p.symlink_metadata()?;
        if !m.is_file()
            || m.permissions().mode() & 0o111 == 0
            || m.len() == 0
            || p.canonicalize()? != p
        {
            return Err(invalid(
                "The managed Codex package is missing a required executable.",
            ));
        }
    }
    Ok(())
}
/// Resolve the published runtime without executing it or changing the installation.
pub(crate) fn registered_program(profile: &Path) -> io::Result<PathBuf> {
    let root = profile.join("engine/tools/codex");
    let active: Active = json(&root.join("active.json"))?;
    let version = Version::parse(&active.version).map_err(io::Error::other)?;
    let runtime = root.join(version.to_string());
    let complete: Completed = json(&runtime.join(".install-complete.json"))?;
    let pin = pinned()?;
    if complete.version != active.version
        || complete.target != pin.target
        || !sha_text(&complete.sha256)
    {
        return Err(invalid("The managed Codex installation record is invalid."));
    }
    verify_layout(
        &runtime,
        &Asset {
            version,
            sha256: complete.sha256,
            ..pin
        },
    )?;
    Ok(runtime.join("bin/codex"))
}
fn verify_executable(
    runtime: &Path,
    version: &Version,
    check: &impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    let mut output = tempfile::tempfile()?;
    let mut child = Command::new(runtime.join("bin/codex"))
        .arg("--version")
        .current_dir(runtime)
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let started = Instant::now();
    loop {
        if let Err(e) = check().and_then(|_| {
            if started.elapsed() > Duration::from_secs(15) {
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Codex version check timed out.",
                ))
            } else {
                Ok(())
            }
        }) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        if let Some(s) = child.try_wait()? {
            use std::io::Seek;
            output.rewind()?;
            if s.success()
                && std::str::from_utf8(&read_bounded(&output, 4096)?)
                    .ok()
                    .map(str::trim)
                    == Some(format!("codex-cli {version}").as_str())
            {
                return Ok(());
            }
            return Err(invalid(
                "The managed Codex executable reported the wrong version.",
            ));
        }
        std::thread::sleep(Duration::from_millis(35));
    }
}
fn extract(archive: File, runtime: &Path, check: &impl Fn() -> io::Result<()>) -> io::Result<()> {
    let mut package = tar::Archive::new(GzDecoder::new(archive));
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for entry in package.entries()? {
        check()?;
        let mut entry = entry?;
        let raw = entry.path_bytes();
        let raw = std::str::from_utf8(&raw)
            .map_err(io::Error::other)?
            .trim_end_matches('/');
        if raw.len() > 4096
            || raw.contains(['\\', ':'])
            || raw
                .split('/')
                .any(|s| s.is_empty() || matches!(s, "." | ".."))
            || raw == ".install-complete.json"
            || seen.len() >= 10_000
            || !seen.insert(raw.to_owned())
        {
            return Err(invalid("Unsafe or repeated path in Codex archive."));
        }
        let dst = runtime.join(raw);
        let ty = entry.header().entry_type();
        if ty.is_dir() {
            fs::create_dir_all(dst)?;
            continue;
        }
        if !ty.is_file() {
            return Err(invalid("Unexpected entry type in Codex archive."));
        }
        total = total
            .checked_add(entry.size())
            .filter(|v| *v <= MAX_EXPANDED)
            .ok_or_else(|| invalid("Codex package is too large."))?;
        let executable = entry.header().mode()? & 0o111 != 0;
        fs::create_dir_all(dst.parent().unwrap())?;
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if executable { 0o755 } else { 0o644 })
            .open(dst)?;
        let mut written = 0;
        let mut buf = [0; 65536];
        loop {
            check()?;
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            written += n as u64;
        }
        if written != entry.size() {
            return Err(invalid("Incomplete Codex package member."));
        }
        out.sync_data()?;
    }
    Ok(())
}
fn publish(
    root: &Path,
    asset: &Asset,
    mut body: impl Read,
    check: &impl Fn() -> io::Result<()>,
    progress: &impl Fn(u8),
) -> io::Result<()> {
    let stage = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(root)?;
    let archive = stage.path().join("download");
    let mut f = File::create_new(&archive)?;
    let mut sha = Sha256::new();
    let mut bytes = 0;
    let mut buf = [0; 65536];
    let mut percent = 0;
    loop {
        check()?;
        let n = body.read(&mut buf)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > asset.bytes.unwrap_or(MAX_ARCHIVE) {
            return Err(invalid("Codex archive exceeded its declared size."));
        }
        f.write_all(&buf[..n])?;
        sha.update(&buf[..n]);
        if let Some(size) = asset.bytes {
            let p = (bytes.saturating_mul(88) / size.max(1)).min(88) as u8;
            if p > percent {
                progress(p);
                percent = p;
            }
        }
    }
    if asset.bytes.is_some_and(|n| n != bytes) || format!("{:x}", sha.finalize()) != asset.sha256 {
        return Err(invalid("Codex failed its size or SHA-256 check."));
    }
    drop(f);
    progress(90);
    let runtime = private_child(stage.path(), "runtime")?;
    extract(File::open(&archive)?, &runtime, check)?;
    check()?;
    progress(97);
    verify_layout(&runtime, asset)?;
    verify_executable(&runtime, &asset.version, check)?;
    let complete = Completed {
        version: asset.version.to_string(),
        target: asset.target.into(),
        sha256: asset.sha256.clone(),
    };
    store::atomic(
        &runtime.join(".install-complete.json"),
        &serde_json::to_vec(&complete)?,
    )?;
    check()?;
    let dest = root.join(asset.version.to_string());
    match rustix::fs::renameat_with(
        rustix::fs::CWD,
        &runtime,
        rustix::fs::CWD,
        &dest,
        rustix::fs::RenameFlags::NOREPLACE,
    ) {
        Ok(()) => File::open(root)?.sync_all()?,
        Err(rustix::io::Errno::EXIST) => validate_complete(&dest, asset, check)?,
        Err(e) => return Err(e.into()),
    }
    check()?;
    store::atomic(
        &root.join("active.json"),
        &serde_json::to_vec(&Active {
            version: asset.version.to_string(),
        })?,
    )?;
    progress(100);
    Ok(())
}
fn validate_complete(
    dest: &Path,
    asset: &Asset,
    check: &impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    let installed: Completed = json(&dest.join(".install-complete.json"))?;
    if installed.version != asset.version.to_string()
        || installed.target != asset.target
        || installed.sha256 != asset.sha256
    {
        return Err(invalid(
            "Existing managed Codex package does not match its verified release.",
        ));
    }
    verify_layout(dest, asset)?;
    verify_executable(dest, &asset.version, check)
}
pub(super) fn install(engine: &Engine, op: &Operation) -> io::Result<()> {
    let root = private_child(
        &private_child(&private_child(&engine.inner.store.base, "engine")?, "tools")?,
        "codex",
    )?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(root.join(".native-install.lock"))?;
    lock.try_lock()
        .map_err(|_| io::Error::other("Another Codex installation is in progress."))?;
    let pin = pinned()?;
    let current = match json::<Active>(&root.join("active.json")) {
        Ok(record) => Some(Version::parse(&record.version).map_err(io::Error::other)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    op.check()?;
    let http = client();
    let asset = if matches!(op.action, SetupAction::Update) && current.is_some() {
        newest(&http, &pin)?
    } else {
        pin
    };
    op.verify_version(&asset.version.to_string())?;
    if let Some(version) = current
        && version >= asset.version
    {
        let dir = root.join(version.to_string());
        let record: Completed = json(&dir.join(".install-complete.json"))?;
        if !sha_text(&record.sha256) {
            return Err(invalid("Invalid installed Codex checksum."));
        }
        let installed = if version == asset.version {
            asset
        } else {
            Asset {
                version,
                sha256: record.sha256,
                ..asset
            }
        };
        validate_complete(&dir, &installed, &|| op.check())?;
        return Ok(());
    }
    let response = fetch(&http, &asset.url())?;
    publish(
        &root,
        &asset,
        response.into_reader(),
        &|| op.check(),
        &|p| op.progress(p),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    fn package(assets: &Asset, version: &str) -> io::Result<Vec<u8>> {
        let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        let manifest=serde_json::json!({"layoutVersion":1,"version":assets.version.to_string(),"target":assets.target,"entrypoint":"bin/codex"}).to_string();
        let script = format!("#!/bin/sh\nprintf '%s\\n' 'codex-cli {version}'\n");
        for (name, bytes, mode) in [
            ("codex-package.json", manifest.as_bytes(), 0o644),
            ("bin/codex", script.as_bytes(), 0o755),
            ("bin/codex-code-mode-host", b"helper", 0o755),
            ("codex-path/rg", b"rg", 0o755),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(mode);
            header.set_cksum();
            archive.append_data(&mut header, name, bytes)?;
        }
        archive.into_inner()?.finish()
    }
    #[test]
    fn install_verifies_every_layer_before_switching_the_active_runtime() -> io::Result<()> {
        let base = tempfile::tempdir()?;
        let mut asset = pinned()?;
        let bytes = package(&asset, &asset.version.to_string())?;
        asset.sha256 = format!("{:x}", Sha256::digest(&bytes));
        asset.bytes = Some(bytes.len() as u64);
        publish(base.path(), &asset, &bytes[..], &|| Ok(()), &|_| {})?;
        let active = base.path().join("active.json");
        let initial = fs::read(&active)?;
        assert_eq!(json::<Active>(&active)?.version, "0.166.0");
        let mut update = Asset {
            version: Version::new(0, 167, 0),
            ..asset.clone()
        };
        let invalid_version = package(&update, "0.166.0")?;
        assert!(
            publish(
                base.path(),
                &update,
                &invalid_version[..],
                &|| Ok(()),
                &|_| {}
            )
            .is_err()
        );
        update.sha256 = format!("{:x}", Sha256::digest(&invalid_version));
        update.bytes = None;
        assert!(
            publish(
                base.path(),
                &update,
                &invalid_version[..],
                &|| Ok(()),
                &|_| {}
            )
            .unwrap_err()
            .to_string()
            .contains("wrong version")
        );
        let bytes = package(&update, "0.167.0")?;
        update.sha256 = format!("{:x}", Sha256::digest(&bytes));
        assert!(
            publish(
                base.path(),
                &update,
                &bytes[..],
                &|| Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled")),
                &|_| {}
            )
            .is_err()
        );
        assert_eq!(initial, fs::read(&active)?);
        publish(base.path(), &update, &bytes[..], &|| Ok(()), &|_| {})?;
        assert_eq!(json::<Active>(&active)?.version, "0.167.0");
        assert!(base.path().join("0.166.0/bin/codex").is_file());
        Ok(())
    }
    #[test]
    #[ignore = "Downloads official release artifacts and runs their version checks in a disposable installation."]
    fn official_codex_packages_install_and_update_in_a_disposable_profile() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let http = client();
        let pin = pinned()?;
        let updated = newest(&http, &pin)?;
        let mut results = vec![];
        for asset in
            std::iter::once(&pin).chain((updated.version > pin.version).then_some(&updated))
        {
            let response = fetch(&http, &asset.url())?;
            publish(
                root.path(),
                asset,
                response.into_reader(),
                &|| Ok(()),
                &|_| {},
            )?;
            let v = json::<Active>(&root.path().join("active.json"))?.version;
            assert_eq!(v, asset.version.to_string());
            let path = root.path().join(&v).join("bin/codex");
            let version = Command::new(&path).arg("--version").output()?;
            let help = Command::new(&path)
                .args(["app-server", "--help"])
                .output()?;
            assert!(version.status.success() && help.status.success());
            assert!(String::from_utf8_lossy(&help.stdout).contains("app-server"));
            results.push(serde_json::json!({"version":v,"target":asset.target,"archiveSha256":asset.sha256,"versionProbe":String::from_utf8_lossy(&version.stdout).trim(),"appServerHelp":true}));
        }
        if let Some(path) = std::env::var_os("AMPLEFILE_CODEX_INSTALL_PROOF") {
            serde_json::to_writer_pretty(
                File::create_new(path)?,
                &serde_json::json!({"scenario":"native Codex fresh install and managed update","packages":results,"profile":"temporary, removed after verification","performedSignIn":false}),
            )?;
        }
        Ok(())
    }
}
