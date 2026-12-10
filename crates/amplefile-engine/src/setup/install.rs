//! Verify the vendor artifact in an unpublished directory. Its active pointer
//! changes only after its pinned bytes and entry point pass validation.
use super::{Operation, SetupAction, await_child, private_dir};
use crate::{Engine, Harness, invalid};
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};
use std::{
    ffi::OsStr,
    fs,
    io::{self, Read, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

const REGISTRY: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const GOOGLE: &str =
    "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";
const MAX_BYTES: u64 = 512 * 1024 * 1024;
pub(super) fn fetch(url: &str) -> crate::EngineResult<ureq::Response> {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(12))
        .try_proxy_from_env(true)
        .build()
        .get(url)
        .set("User-Agent", "AmpleFile Setup")
        .set("Accept", "application/json, application/octet-stream")
        .call()
        .map_err(|_| io::Error::other("The vendor download service could not be reached."))
        .map_err(Into::into)
}
pub(super) fn metadata(url: &str, max: u64) -> crate::EngineResult<Value> {
    let data = fetch(url)?;
    let mut bytes = vec![];
    data.into_reader().take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(invalid("The vendor manifest is too large.").into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}
fn verified_url(v: &Value) -> crate::EngineResult<(String, String, String, String)> {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => {
            return Err(invalid("No compatible Antigravity download for this processor.").into());
        }
    };
    let os = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        return Err(
            invalid("No compatible Antigravity download for this operating system.").into(),
        );
    };
    let version = v["version"]
        .as_str()
        .and_then(|s| semver::Version::parse(s).ok())
        .filter(|v| v.major == 1 && v.minor >= 5 && v.pre.is_empty() && v.build.is_empty())
        .ok_or_else(|| {
            invalid("The vendor manifest does not offer a supported Antigravity version.")
        })?
        .to_string();
    let url = v["url"].as_str().unwrap_or("");
    let digits = url
        .strip_prefix(&format!(
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/{version}-"
        ))
        .and_then(|s| s.split_once('/'));
    let ext = if cfg!(target_env = "musl") {
        "_musl"
    } else {
        ""
    };
    let target = format!("{os}-{}", if arch == "arm64" { "arm" } else { "x64" });
    let expected = format!(
        "{target}{}/cli_{}_{arch}{ext}.tar.gz",
        ext.replace('_', "-"),
        if os == "darwin" { "mac" } else { "linux" }
    );
    if !digits.is_some_and(|(number, file)| {
        !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()) && file == expected
    }) {
        return Err(invalid("Antigravity returned an unexpected download address.").into());
    }
    let sha = v["sha512"]
        .as_str()
        .filter(|s| s.len() == 128 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| invalid("Antigravity did not provide a valid SHA-512 digest."))?;
    Ok((
        version,
        url.to_owned(),
        sha.to_lowercase(),
        format!("{os}-{arch}"),
    ))
}
pub(super) fn antigravity_source() -> crate::EngineResult<(String, String, String, String)> {
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "amd64"
    };
    let ext = if cfg!(target_env = "musl") {
        "_musl"
    } else {
        ""
    };
    let manifest = metadata(&format!("{GOOGLE}/{os}_{arch}{ext}.json"), 16384)?;
    verified_url(&manifest)
}
pub(super) fn antigravity(engine: &Engine, op: &Operation) -> crate::EngineResult<()> {
    let (version, url, sha, target) = antigravity_source()?;
    op.verify_version(&version)?;
    let managed = engine
        .inner
        .store
        .base
        .join("engine/tools/antigravity-acp")
        .join(target);
    let versions = managed.join("versions");
    private_dir(&versions)?;
    let stage = tempfile::Builder::new()
        .prefix(".download-")
        .tempdir_in(&managed)?;
    let archive = stage.path().join("archive");
    let data = fetch(&url)?;
    let size = data
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok());
    if size.is_some_and(|n| n > MAX_BYTES) {
        return Err(invalid("The Antigravity download exceeds 512 MiB.").into());
    }
    let mut source = data.into_reader();
    let mut output = fs::File::create_new(&archive)?;
    let mut digest = Sha512::new();
    let mut total = 0;
    let mut buf = [0; 65536];
    loop {
        op.check()?;
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_BYTES {
            return Err(invalid("The Antigravity download exceeds 512 MiB.").into());
        }
        output.write_all(&buf[..n])?;
        digest.update(&buf[..n]);
        if let Some(size) = size.filter(|n| *n > 0) {
            op.progress(((total * 90 / size).min(90)) as u8);
        }
    }
    if size.is_some_and(|n| n != total) || format!("{:x}", digest.finalize()) != sha {
        return Err(invalid("Antigravity failed its vendor size or SHA-512 check.").into());
    }
    drop(output);
    let pair = stage.path().join("release");
    fs::create_dir(&pair)?;
    let bytes = unpack_antigravity(&archive, &pair, op)?;
    op.check()?;
    let bin = pair.join("antigravity");
    validate(
        engine,
        Harness::Antigravity,
        &bin,
        &version,
        op,
        &engine.runtime_path()?,
    )?;
    let release = &sha[..64];
    let record = json!({"releaseId":release,"version":version,"executable":{"name":"antigravity","bytes":bytes}});
    let complete = pair.join(".install-complete.json");
    crate::store::atomic(&complete, &serde_json::to_vec(&record)?)?;
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o555))?;
    fs::set_permissions(&complete, fs::Permissions::from_mode(0o400))?;
    fs::File::open(&pair)?.sync_all()?;
    op.check()?;
    let destination = versions.join(release);
    if destination.exists() {
        if destination.canonicalize()? != destination
            || !files_equal(&bin, &destination.join("antigravity"))?
            || serde_json::from_slice::<Value>(&fs::read(
                destination.join(".install-complete.json"),
            )?)? != record
        {
            return Err(invalid(
                "The existing managed Antigravity installation failed verification.",
            )
            .into());
        }
    } else {
        fs::rename(&pair, &destination)?;
        fs::File::open(&versions)?.sync_all()?;
    }
    crate::store::atomic(
        &managed.join("active.json"),
        &serde_json::to_vec(&json!({"releaseId":release}))?,
    )?;
    op.progress(100);
    Ok(())
}
fn files_equal(a: &Path, b: &Path) -> crate::EngineResult<bool> {
    if b.symlink_metadata()?.file_type().is_symlink() {
        return Ok(false);
    }
    fn digest(p: &Path) -> crate::EngineResult<[u8; 32]> {
        let mut h = Sha256::new();
        io::copy(&mut fs::File::open(p)?, &mut h)?;
        Ok(h.finalize().into())
    }
    Ok(digest(a)? == digest(b)?)
}
fn unpack_antigravity(archive: &Path, to: &Path, op: &Operation) -> crate::EngineResult<u64> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(fs::File::open(archive)?));
    let mut bytes = None;
    for entry in archive.entries()? {
        let mut e = entry?;
        if bytes.is_some()
            || !e.header().entry_type().is_file()
            || e.path()?.as_ref() != Path::new("antigravity")
            || e.size() == 0
            || e.size() > MAX_BYTES
        {
            return Err(invalid("The Antigravity archive has an unexpected member.").into());
        }
        let bin = to.join("antigravity");
        let mut f = fs::File::create_new(&bin)?;
        let size = e.size();
        let mut buf = [0; 65536];
        let mut count = 0;
        loop {
            op.check()?;
            let n = e.read(&mut buf)?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n])?;
            count += n as u64;
        }
        if count != size {
            return Err(invalid("The downloaded Antigravity executable is incomplete.").into());
        }
        f.sync_all()?;
        fs::set_permissions(bin, fs::Permissions::from_mode(0o700))?;
        bytes = Some(size);
    }
    bytes
        .ok_or_else(|| invalid("The Antigravity archive was empty."))
        .map_err(Into::into)
}
fn validate(
    engine: &Engine,
    h: Harness,
    bin: &Path,
    version: &str,
    op: &Operation,
    path: &OsStr,
) -> crate::EngineResult<()> {
    let file = tempfile::tempfile()?;
    let mut cmd = Command::new(bin);
    cmd.arg("--version")
        .current_dir(&engine.inner.store.root)
        .env("PATH", path)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(Stdio::null())
        .process_group(0);
    await_child(&mut cmd.spawn()?, op, Duration::from_secs(30))?;
    use std::io::{Seek, SeekFrom};
    let mut file = file;
    file.seek(SeekFrom::Start(0))?;
    let mut text = String::new();
    file.take(4096).read_to_string(&mut text)?;
    if !text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-')
        .any(|word| word.trim_end_matches('.') == version)
    {
        return Err(invalid(format!(
            "{} reported an unexpected executable version.",
            h.label()
        ))
        .into());
    }
    Ok(())
}

pub(super) fn npm_source(h: Harness) -> crate::EngineResult<(&'static str, semver::Version)> {
    let pi = h == Harness::Pi;
    let (package, version) = if pi {
        let p = metadata(
            "https://registry.npmjs.org/@earendil-works%2Fpi-coding-agent/latest",
            1024 * 1024,
        )?;
        if p["name"] != "@earendil-works/pi-coding-agent" {
            return Err(invalid("Unexpected Pi package name.").into());
        }
        (
            "@earendil-works/pi-coding-agent",
            p["version"].as_str().unwrap_or("").to_owned(),
        )
    } else {
        let registry = metadata(REGISTRY, 8 * 1024 * 1024)?;
        let c = registry["agents"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["id"] == "github-copilot-cli"))
            .ok_or_else(|| invalid("GitHub Copilot is absent from the ACP registry."))?;
        let version = c["version"].as_str().unwrap_or("");
        if c["distribution"]["npx"]["package"] != format!("@github/copilot@{version}") {
            return Err(invalid("The ACP registry returned an unexpected Copilot package.").into());
        }
        ("@github/copilot", version.to_owned())
    };
    let version =
        semver::Version::parse(&version).map_err(|_| invalid("Invalid vendor package version."))?;
    if pi && version < semver::Version::new(0, 84, 3) {
        return Err(invalid("This Pi version is unsupported.").into());
    }
    Ok((package, version))
}
pub(super) fn npm(engine: &Engine, h: Harness, op: &Operation) -> crate::EngineResult<()> {
    let (package, version) = npm_source(h)?;
    let version = version.to_string();
    op.verify_version(&version)?;
    let runtime = super::node_runtime::ensure(&engine.inner.store.base, op)?;
    install_npm_package(engine, h, op, package, &version, runtime.as_deref())
}

pub(super) fn install_npm_package(
    engine: &Engine,
    h: Harness,
    op: &Operation,
    package: &str,
    version: &str,
    runtime: Option<&Path>,
) -> crate::EngineResult<()> {
    install_npm_package_from(
        engine,
        h,
        op,
        package,
        version,
        runtime,
        "https://registry.npmjs.org",
    )
}

pub(super) fn install_npm_package_from(
    engine: &Engine,
    h: Harness,
    op: &Operation,
    package: &str,
    version: &str,
    runtime: Option<&Path>,
    registry: &str,
) -> crate::EngineResult<()> {
    let pi = h == Harness::Pi;
    let name = if pi { "pi" } else { "copilot" };
    let tools = engine.inner.store.base.join("engine/tools");
    let dest = if pi {
        tools.join("pi")
    } else {
        tools
            .join("github-copilot-cli")
            .join(version.replace('+', "%2B"))
            .join("npm")
    };
    let parent = dest
        .parent()
        .ok_or_else(|| invalid("Invalid harness install destination."))?;
    private_dir(parent)?;
    if op.action == SetupAction::Update && pi && !dest.is_dir() {
        return Err(invalid("Use the original installer to update this external Pi.").into());
    }
    let path = engine.runtime_path()?;
    let (manager, path) = if let Some(bin) = runtime {
        (bin.join("npm"), super::node_runtime::prepend(bin, &path)?)
    } else {
        let manager = std::env::split_paths(&path)
            .find_map(|p| crate::harness::resolve(p.join("npm").as_os_str()))
            .ok_or_else(|| invalid("This vendor's package requires npm on this computer."))?;
        (manager, path)
    };
    let stage = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(parent)?;
    let prefix = stage.path().join("prefix");
    fs::create_dir(&prefix)?;
    let clean_config = stage.path().join("global.npmrc");
    fs::File::create_new(&clean_config)?;
    let mut cmd = Command::new(&manager);
    cmd.arg("--globalconfig").arg(&clean_config);
    cmd.args(["install", "--global", "--prefix"])
        .arg(&prefix)
        .args([
            "--ignore-scripts",
            "--no-audit",
            "--no-fund",
            "--userconfig=/dev/null",
            "--cache",
        ])
        .arg(stage.path().join("npm-cache"))
        .arg(format!("--registry={registry}"))
        .arg(format!("{package}@{version}"))
        .current_dir(stage.path())
        .env_clear()
        .env("HOME", stage.path())
        .env("PATH", &path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    op.check()?;
    await_child(&mut cmd.spawn()?, op, Duration::from_secs(300))?;
    let manifest: Value = serde_json::from_slice(&fs::read(
        prefix
            .join("lib/node_modules")
            .join(package)
            .join("package.json"),
    )?)?;
    let executable = prefix.join("bin").join(name);
    if manifest["name"] != package
        || manifest["version"] != version
        || !executable.canonicalize()?.starts_with(&prefix)
    {
        return Err(
            invalid("The package manager did not install the selected vendor package.").into(),
        );
    }
    validate(engine, h, &executable, version, op, &path)?;
    op.check()?;
    if dest.exists() {
        if dest.canonicalize()? != dest {
            return Err(invalid("The installed vendor package directory moved.").into());
        }
        swap_directories(&prefix, &dest)?;
    } else {
        fs::rename(&prefix, &dest)?;
    }
    fs::File::open(parent)?.sync_all()?;
    if !pi {
        let caches = engine.inner.store.base.join("engine/caches");
        private_dir(&caches)?;
        let file = caches.join("copilot.json");
        let mut row = if file.exists() {
            serde_json::from_slice(&fs::read(&file)?)?
        } else {
            json!({})
        };
        row["version"] = json!(version);
        let dir = caches.join("acp-registry/package-installs");
        private_dir(&dir)?;
        let mut hash = Sha256::new();
        hash.update(b"npx\0");
        use std::os::unix::ffi::OsStrExt;
        hash.update(manager.as_os_str().as_bytes());
        let tag = format!("{:x}", hash.finalize());
        let receipt = dir.join(format!("github-copilot-cli-{}.json", &tag[..16]));
        let meta = json!({
            "agentId": "github-copilot-cli",
            "agentVersion": version,
            "distribution": "npx",
            "packageSpec": format!("{package}@{version}"),
            "managerPath": manager,
            "binDirectory": dest.join("bin"),
            "executablePath": dest.join("bin/copilot"),
            "packageRoot": dest.join("lib/node_modules").join(package),
            "packageVersion": version
        });
        crate::store::atomic(&receipt, &serde_json::to_vec(&meta)?)?;
        crate::store::atomic(&file, &serde_json::to_vec(&row)?)?;
    }
    op.progress(100);
    Ok(())
}
fn swap_directories(a: &Path, b: &Path) -> crate::EngineResult<()> {
    use std::os::unix::ffi::OsStrExt;
    let a = std::ffi::CString::new(a.as_os_str().as_bytes())?;
    let b = std::ffi::CString::new(b.as_os_str().as_bytes())?;
    #[cfg(target_os = "linux")]
    // SAFETY: both paths are live, NUL-terminated strings for the duration of renameat2.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    #[cfg(target_os = "macos")]
    // SAFETY: both paths are live, NUL-terminated strings for the duration of renamex_np.
    let result = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) };
    if result != 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vendor_archive_accepts_exactly_one_regular_bounded_executable() {
        let base = tempfile::tempdir().unwrap();
        let op = Operation::new(SetupAction::Install);
        for (i, files) in [
            vec!["antigravity"],
            vec!["wrong"],
            vec!["antigravity", "extra"],
        ]
        .into_iter()
        .enumerate()
        {
            let dest = base.path().join(i.to_string());
            fs::create_dir(&dest).unwrap();
            let path = dest.join("bundle.gz");
            let mut t = tar::Builder::new(flate2::write::GzEncoder::new(
                fs::File::create_new(&path).unwrap(),
                flate2::Compression::fast(),
            ));
            for file in files {
                let mut header = tar::Header::new_gnu();
                header.set_size(4);
                header.set_mode(0o755);
                header.set_cksum();
                t.append_data(&mut header, file, &b"test"[..]).unwrap();
            }
            t.into_inner().unwrap().finish().unwrap();
            assert_eq!(unpack_antigravity(&path, &dest, &op).is_ok(), i == 0);
        }
    }
    #[test]
    fn rejects_switched_platform_url_digest_and_incompatible_version() {
        let invalid_urls = [
            "https://storage.googleapis.com.evil.test/antigravity-public/antigravity-cli/1.5.25-1/linux-x64/cli_linux_x64.tar.gz",
            "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.5.25-1/linux-x64/../other/cli_linux_x64.tar.gz",
        ];
        for u in invalid_urls {
            assert!(
                verified_url(&json!({"version":"1.5.25","url":u,"sha512":"a".repeat(128)}))
                    .is_err()
            );
        }
        assert!(verified_url(&json!({
            "version": "1.4.9",
            "url": "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.4.9-1/linux-x64/cli_linux_x64.tar.gz",
            "sha512": "a".repeat(128)
        })).is_err());
    }
}
