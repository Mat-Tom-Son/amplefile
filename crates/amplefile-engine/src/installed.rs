//! Resolve one external executable for probing, models and turns. The released
//! installer's active pointer selects its private copy. Searching arbitrary
//! version folders would also find half-installed or superseded releases.
use crate::{Engine, Harness, harness};
use serde_json::Value;
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
};

fn json(path: &Path, max: u64) -> Option<Value> {
    let f = File::open(path).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = vec![];
    f.take(max + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > max {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}
fn component(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.as_bytes()[0].is_ascii_alphanumeric()
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
}
fn bin(p: PathBuf) -> Option<PathBuf> {
    harness::resolve(p.as_os_str())
}

/// RPM removes the old release folder at the end of the transaction. A
/// Worker can still launch its CLI and tool server until this Engine retires.
#[cfg(target_os = "linux")]
pub(crate) fn pin_release_helpers(
    root: &Path,
    bundle: &Path,
) -> crate::EngineResult<tempfile::TempDir> {
    let parent = root.join("engine");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&parent)?;
    let helpers = tempfile::Builder::new()
        .prefix(".native-session-")
        .tempdir_in(parent)?;
    for executable in ["amplefile", "amplefile-engine"] {
        fs::copy(bundle.join(executable), helpers.path().join(executable))?;
    }
    Ok(helpers)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn installed_helpers_survive_rpm_removing_their_release_directory() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let install = scratch.path().join("install");
    let profile = scratch.path().join("profile");
    let old = install.join("0.4.5-1");
    let new = install.join("0.4.5-2");
    for (bundle, label) in [(&old, "first release"), (&new, "second release")] {
        fs::create_dir_all(bundle)?;
        for executable in ["amplefile", "amplefile-engine"] {
            fs::write(
                bundle.join(executable),
                format!("{executable} in the {label}"),
            )?;
        }
    }
    let first = pin_release_helpers(&profile, &old)?;
    fs::remove_dir_all(old)?;
    let second = pin_release_helpers(&profile, &new)?;
    for executable in ["amplefile", "amplefile-engine"] {
        assert_eq!(
            fs::read_to_string(first.path().join(executable))?,
            format!("{executable} in the first release")
        );
        assert_eq!(
            fs::read_to_string(second.path().join(executable))?,
            format!("{executable} in the second release")
        );
    }
    let retired = first.path().to_owned();
    drop(first);
    assert!(!retired.exists());
    Ok(())
}
fn home() -> PathBuf {
    env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}
fn shell_dirs() -> Vec<PathBuf> {
    let user = home();
    let mut out = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect::<Vec<_>>();
    if user.is_absolute() {
        out.extend(
            [
                ".local/bin",
                ".volta/bin",
                ".nvm/current/bin",
                ".asdf/shims",
                ".bun/bin",
                "Library/pnpm",
            ]
            .map(|p| user.join(p)),
        );
        let nvm = env::var_os("NVM_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| user.join(".nvm"));
        if let Ok(alias) = fs::read_to_string(nvm.join("alias/default")) {
            let v = alias.trim().trim_start_matches('v');
            if component(v)
                && let Ok(items) = fs::read_dir(nvm.join("versions/node"))
            {
                let mut matches = items
                    .flatten()
                    .filter_map(|entry| {
                        let name = entry.file_name().into_string().ok()?;
                        let n = name.strip_prefix('v')?;
                        let parts = n
                            .split('.')
                            .map(str::parse::<u64>)
                            .collect::<Result<Vec<_>, _>>()
                            .ok()?;
                        (n == v || n.strip_prefix(v).is_some_and(|r| r.starts_with('.')))
                            .then(|| (parts, entry.path().join("bin")))
                    })
                    .collect::<Vec<_>>();
                matches.sort();
                if let Some((_, path)) = matches.pop() {
                    out.push(path);
                }
            }
        }
    }
    out.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    out
}
fn settings(root: &Path, h: Harness) -> Value {
    json(&root.join("engine/userdata/settings.json"),4*1024*1024).unwrap_or_default()["providerInstances"][h.id()].clone()
}
/// The released installer selects one content-addressed version. Never scan a
/// PATH, custom command, or Connected Folder for an existing account's runtime.
fn antigravity_install_dir(root: &Path) -> PathBuf {
    let tools = root.join("engine/tools");
    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        v => v,
    };
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        env::consts::OS
    };
    tools.join("antigravity-acp").join(format!("{os}-{arch}"))
}
fn antigravity_install(root: &Path) -> Option<PathBuf> {
    let dir = antigravity_install_dir(root);
    let active = json(&dir.join("active.json"), 8192)?;
    let id = active["releaseId"]
        .as_str()
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let release = dir.join("versions").join(id);
    let record = json(&release.join(".install-complete.json"), 8192)?;
    let p = release.join("antigravity");
    if record["releaseId"] != id
        || record["executable"]["name"] != "antigravity"
        || record["executable"]["bytes"].as_u64() != Some(fs::metadata(&p).ok()?.len())
    {
        return None;
    }
    bin(p)
}
pub(crate) fn executable_from(root: &Path, h: Harness) -> Option<PathBuf> {
    let entry = settings(root, h);
    if entry["enabled"] == false {
        return None;
    }
    let cfg = &entry["config"];
    let tools = root.join("engine/tools");
    if h == Harness::Pi
        && let Some(p) = bin(tools.join("pi/bin/pi"))
    {
        return Some(p);
    }
    let config = cfg["binaryPath"]
        .as_str()
        .or_else(|| cfg["commandPath"].as_str());
    if let Some(p) = config.map(PathBuf::from).filter(|p| p.is_absolute()) {
        return bin(p);
    }
    if h == Harness::Copilot
        && let Some(cache) = json(&root.join("engine/caches/copilot.json"), 8 * 1024 * 1024)
        && let Some(version) = cache["version"].as_str().filter(|v| component(v))
        && let Some(p) = bin(tools
            .join("github-copilot-cli")
            .join(version.replace('+', "%2B"))
            .join("npm/bin/copilot"))
    {
        return Some(p);
    }
    if h == Harness::Codex && cfg["setupMode"] == "managed" {
        let dir = tools.join("codex");
        let active = json(&dir.join("active.json"), 8192)?;
        let version = active["version"].as_str().filter(|v| component(v))?;
        let release = dir.join(version);
        let record = json(&release.join(".install-complete.json"), 8192)?;
        let manifest = json(&release.join("codex-package.json"), 8192)?;
        if record["version"] != version
            || manifest["version"] != version
            || manifest["entrypoint"] != "bin/codex"
            || manifest["target"] != record["target"]
        {
            return None;
        }
        return bin(release.join("bin/codex"));
    }
    if h == Harness::Antigravity
        && entry["driver"] == "antigravity"
        && antigravity_install_dir(root).join("active.json").exists()
    {
        return antigravity_install(root);
    }
    let candidates = match h {
        Harness::ClaudeCode => &["claude"][..],
        Harness::Antigravity => &["agy", "antigravity-acp"],
        _ => &[h.id()],
    };
    let dirs = shell_dirs();
    config
        .into_iter()
        .chain(candidates.iter().copied())
        .filter(|name| Path::new(name).components().count() == 1 && *name != ".")
        .find_map(|name| {
            dirs.iter().filter_map(|d| bin(d.join(name))).find(|p| {
                h != Harness::Copilot
                    || !p.canonicalize().is_ok_and(|p| {
                        p.parent()
                            .and_then(Path::file_name)
                            .is_some_and(|n| n == "copilot-shim")
                    })
            })
        })
}
impl Engine {
    pub fn executable(&self, h: Harness) -> Option<PathBuf> {
        if let Some(p) = self.inner.programs.get(&h) {
            return harness::resolve(p.as_os_str());
        }
        executable_from(&self.inner.store.base, h)
    }
    pub(crate) fn runtime_path(&self) -> crate::EngineResult<OsString> {
        let mut dirs = shell_dirs();
        dirs.insert(0, self.inner.store.base.join("engine/tools/pi/bin"));
        if let Some(helpers) = &self.inner.release_helpers {
            dirs.insert(0, helpers.path().to_owned());
        } else if let Some(bin) = env::current_exe()?.parent()
            && let Some(cli) = harness::resolve(
                bin.join(amplefile_core::identity::CLI_EXECUTABLE)
                    .as_os_str(),
            )
            .and_then(|path| path.canonicalize().ok())
            && cli.parent() == Some(bin)
        {
            // Worker shells get a preview-specific name even in an unpackaged bundle.
            let private_bin = self.inner.store.base.join("engine/native-bin");
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&private_bin)?;
            let command = private_bin.join(amplefile_core::identity::CLI_COMMAND);
            if fs::read_link(&command).ok().as_deref() != Some(&cli) {
                let staging = tempfile::tempdir_in(&private_bin)?;
                let link = staging.path().join(amplefile_core::identity::CLI_COMMAND);
                std::os::unix::fs::symlink(&cli, &link)?;
                fs::rename(link, &command)?;
            }
            dirs.insert(0, private_bin);
        }
        env::join_paths(dirs)
            .map_err(io::Error::other)
            .map_err(Into::into)
    }

    pub(crate) fn helper_executable(&self) -> crate::EngineResult<PathBuf> {
        match &self.inner.release_helpers {
            Some(helpers) => Ok(helpers.path().join("amplefile-engine")),
            None => env::current_exe().map_err(Into::into),
        }
    }
    pub(crate) fn harness_path(&self, h: Harness, program: &Path) -> crate::EngineResult<OsString> {
        let path = self.runtime_path()?;
        let tools = self.inner.store.base.join("engine/tools");
        let managed = match h {
            Harness::Pi => program.starts_with(tools.join("pi")),
            Harness::Copilot => program.starts_with(tools.join("github-copilot-cli")),
            _ => false,
        };
        if managed && let Some(bin) = crate::setup::node_runtime::bin(&self.inner.store.base) {
            return crate::setup::node_runtime::prepend(&bin, &path);
        }
        Ok(path)
    }
    pub(crate) fn external_command(
        &self,
        h: Harness,
        program: &Path,
    ) -> crate::EngineResult<Command> {
        let mut cmd = if h == Harness::Antigravity {
            crate::setup::auth::antigravity_command(program, &self.inner.store.base)?
        } else {
            Command::new(program)
        };
        cmd.env("PATH", self.harness_path(h, program)?);
        if h == Harness::Codex {
            let cfg = settings(&self.inner.store.base, h);
            let managed = cfg["config"]["setupMode"] == "managed"
                || cfg["config"]["homePath"].as_str().is_some_and(|p| {
                    Path::new(p) == self.inner.store.base.join("engine/codex-managed")
                });
            let dir = self.inner.store.base.join(if managed {
                "engine/codex-managed"
            } else {
                "engine/codex-home"
            });
            fs::DirBuilder::new()
                .mode(0o700)
                .recursive(true)
                .create(&dir)?;
            if !managed {
                let auth = env::var_os("CODEX_HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| home().join(".codex"))
                    .join("auth.json");
                if auth.is_absolute() && auth != dir.join("auth.json") {
                    match std::os::unix::fs::symlink(auth, dir.join("auth.json")) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(e.into()),
                    }
                }
            }
            cmd.env("CODEX_HOME", dir);
        }
        Ok(cmd)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn preview_does_not_discover_a_neighboring_release_install() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("AmpleFile Rust Development");
        let release = tmp.path().join("AmpleFile");
        fs::create_dir(&root)?;
        let configs = release.join("engine/userdata");
        fs::create_dir_all(&configs)?;
        fs::write(configs.join("settings.json"), br#"{"providerInstances":{"antigravity":{"driver":"antigravity","enabled":true,"config":{}}}}"#)?;
        let dir = antigravity_install_dir(&release);
        let id = "a".repeat(64);
        let version = dir.join("versions").join(&id);
        fs::create_dir_all(&version)?;
        fs::write(
            dir.join("active.json"),
            serde_json::to_vec(&serde_json::json!({"releaseId":id}))?,
        )?;
        fs::write(
            version.join(".install-complete.json"),
            serde_json::to_vec(
                &serde_json::json!({"releaseId":id,"executable":{"name":"antigravity","bytes":3}}),
            )?,
        )?;
        let program = version.join("antigravity");
        fs::write(&program, b"agy")?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700))?;

        let result = Command::new(env::current_exe()?)
            .args([
                "--exact",
                "installed::tests::check_default_preview_discovery",
                "--ignored",
            ])
            .env("HOME", tmp.path())
            .env("XDG_CONFIG_HOME", tmp.path())
            .env("AMPLEFILE_TEST_PREVIEW_DISCOVERY", &root)
            .env_remove("AMPLEFILE_STATE_DIR")
            .env_remove("AMPLEFILE_DESKTOP_STATE_DIR")
            .env_remove("AMPLEFILE_CLI_STATE_DIR")
            .output()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
        Ok(())
    }

    #[test]
    #[ignore = "started with a fake default profile by the preview discovery test"]
    fn check_default_preview_discovery() -> io::Result<()> {
        let root = amplefile_core::state_root()?.canonicalize()?;
        assert_eq!(
            env::var_os("AMPLEFILE_TEST_PREVIEW_DISCOVERY").as_deref(),
            Some(root.as_os_str())
        );
        let neighboring_release = root.parent().unwrap().join("AmpleFile");
        let borrowed = antigravity_install(&neighboring_release).unwrap();
        assert_ne!(executable_from(&root, Harness::Antigravity), Some(borrowed));
        Ok(())
    }
}
