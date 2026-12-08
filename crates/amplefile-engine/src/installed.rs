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
fn released_install(root: &Path, harness: Harness) -> Option<(PathBuf, PathBuf)> {
    for k in [
        "AMPLEFILE_STATE_DIR",
        "AMPLEFILE_DESKTOP_STATE_DIR",
        "AMPLEFILE_CLI_STATE_DIR",
    ] {
        if env::var_os(k).is_some_and(|v| !v.is_empty()) {
            return None;
        }
    }
    let default = amplefile_core::state_root().ok()?;
    released_install_for_default(root, &default, harness)
}
fn released_install_for_default(
    root: &Path,
    default: &Path,
    harness: Harness,
) -> Option<(PathBuf, PathBuf)> {
    if default.canonicalize().ok()?.as_path() != root {
        return None;
    }
    let own = settings(root, harness);
    if !own.is_null() {
        // Native ChatGPT sign-in stores only its private account home. That
        // changes which login is used, not which installed CLI serves it.
        let own_account = harness == Harness::Codex
            && own["driver"] == "codex"
            && own["enabled"] == true
            && own.get("environment").is_none()
            && own["config"].as_object().is_some_and(|cfg| cfg.len() == 1)
            && own["config"]["homePath"]
                .as_str()
                .is_some_and(|p| Path::new(p) == root.join("engine/codex-managed"));
        if !own_account {
            return None;
        }
    }
    let released = default.parent()?.canonicalize().ok()?.join("AmpleFile");
    if released.canonicalize().ok()? != released {
        return None;
    }
    let entry = settings(&released, harness);
    let config = &entry["config"];
    if entry["driver"] != harness.id()
        || entry["enabled"] == false
        || config["commandPath"].is_string()
    {
        return None;
    }
    let program = match harness {
        Harness::Antigravity if !config["binaryPath"].is_string() => {
            antigravity_install(&released)?
        }
        Harness::Codex
            if config["setupMode"] == "managed"
                && config["binaryPath"].as_str().is_none_or(|s| s == "codex")
                && config["homePath"]
                    .as_str()
                    .is_none_or(|s| Path::new(s) == released.join("engine/codex-managed")) =>
        {
            crate::setup::registered_codex(&released).ok()?
        }
        _ => return None,
    };
    if program.canonicalize().ok()? != program {
        return None;
    }
    Some((released, program))
}
fn executable_from(root: &Path, h: Harness) -> Option<PathBuf> {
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
    // Explicitly configured native installations retain their existing lookup
    // rules. A borrowed package in another profile requires the installer’s full layout.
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
    if h == Harness::Antigravity {
        if entry["driver"] == "antigravity"
            && antigravity_install_dir(root).join("active.json").exists()
        {
            return antigravity_install(root);
        }
    }
    if matches!(h, Harness::Codex | Harness::Antigravity)
        && let Some((_, program)) = released_install(root, h)
    {
        return Some(program);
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
    pub(crate) fn antigravity_base(&self, program: &Path) -> PathBuf {
        let local = &self.inner.store.base;
        if self.inner.programs.contains_key(&Harness::Antigravity) {
            return local.clone();
        }
        let own = crate::setup::auth::antigravity_profile(local).join("antigravity-acp");
        if ["antigravity-oauth-token", "acp_token.json"]
            .iter()
            .any(|f| own.join(f).exists())
        {
            return local.clone();
        }
        released_install(local, Harness::Antigravity)
            .filter(|(released, path)| {
                if path != program {
                    return false;
                }
                let auth =
                    crate::setup::auth::antigravity_profile(released).join("antigravity-acp");
                ["antigravity-oauth-token", "acp_token.json"]
                    .iter()
                    .any(|name| {
                        let token = auth.join(name);
                        fs::symlink_metadata(&token).is_ok_and(|meta| meta.is_file())
                            && token.canonicalize().ok().as_deref() == Some(&token)
                    })
                    && auth.join("settings.json").is_file()
            })
            .map(|(base, _)| base)
            .unwrap_or_else(|| local.clone())
    }
    pub(crate) fn runtime_path(&self) -> io::Result<OsString> {
        let mut dirs = shell_dirs();
        dirs.insert(0, self.inner.store.base.join("engine/tools/pi/bin"));
        if let Some(bin) = env::current_exe()?.parent()
            && let Some(cli) = harness::resolve(bin.join("amplefile").as_os_str())
                .and_then(|path| path.canonicalize().ok())
            && cli.parent() == Some(bin)
        {
            // Worker shells get a preview-specific name even in an unpackaged bundle.
            let private_bin = self.inner.store.base.join("engine/native-bin");
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&private_bin)?;
            let command = private_bin.join("amplefile-native");
            if fs::read_link(&command).ok().as_deref() != Some(&cli) {
                let staging = tempfile::tempdir_in(&private_bin)?;
                let link = staging.path().join("amplefile-native");
                std::os::unix::fs::symlink(&cli, &link)?;
                fs::rename(link, &command)?;
            }
            dirs.insert(0, private_bin);
        }
        env::join_paths(dirs).map_err(io::Error::other)
    }
    pub(crate) fn external_command(&self, h: Harness, program: &Path) -> io::Result<Command> {
        let mut cmd = if h == Harness::Antigravity {
            crate::setup::auth::antigravity_command(program, &self.antigravity_base(program))?
        } else {
            Command::new(program)
        };
        cmd.env("PATH", self.runtime_path()?);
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
                        Err(e) => return Err(e),
                    }
                }
            }
            cmd.env("CODEX_HOME", dir);
        }
        Ok(cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::{PermissionsExt, symlink};
    fn put(path: &Path, data: Value) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
    }
    #[test]
    fn default_account_uses_only_the_released_managed_executable() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let native = base.join("AmpleFile Rust Development");
        fs::create_dir(&native).unwrap();
        let released = base.join("AmpleFile");
        let cfg = released.join("engine/userdata/settings.json");
        let allowed = json!({"providerInstances":{"antigravity":{"driver":"antigravity","enabled":true,"config":{}}}});
        put(&cfg, allowed.clone());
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
        let dir = released
            .join("engine/tools/antigravity-acp")
            .join(format!("{os}-{arch}"));
        let id = "a".repeat(64);
        let version = dir.join("versions").join(&id);
        let program = version.join("antigravity");
        put(&dir.join("active.json"), json!({"releaseId":id}));
        put(
            &version.join(".install-complete.json"),
            json!({"releaseId":id,"executable":{"name":"antigravity","bytes":3}}),
        );
        fs::write(&program, b"agy").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            released_install_for_default(&native, &native, Harness::Antigravity),
            Some((released.clone(), program.clone()))
        );
        assert!(released_install_for_default(&base, &native, Harness::Antigravity).is_none());
        let local = native.join("engine/userdata/settings.json");
        put(&local, allowed.clone());
        assert!(released_install_for_default(&native, &native, Harness::Antigravity).is_none());
        fs::remove_file(&local).unwrap();
        let mut custom = allowed.clone();
        custom["providerInstances"]["antigravity"]["config"]["binaryPath"] = json!(program);
        put(&cfg, custom);
        assert!(released_install_for_default(&native, &native, Harness::Antigravity).is_none());
        put(&cfg, allowed);
        let other = base.join("external tool");
        fs::rename(&program, &other).unwrap();
        symlink(&other, &program).unwrap();
        assert!(released_install_for_default(&native, &native, Harness::Antigravity).is_none());
    }
    #[test]
    fn desktop_codex_uses_the_complete_release_package_and_keeps_a_new_native_login() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let local = base.join("AmpleFile Rust Development");
        let release = base.join("AmpleFile");
        fs::create_dir(&local).unwrap();
        let released_cfg = release.join("engine/userdata/settings.json");
        let native_cfg = local.join("engine/userdata/settings.json");
        let cfg = |value: Value| json!({"providerInstances":{"codex":{"driver":"codex","enabled":true,"config":value}}});
        put(
            &released_cfg,
            cfg(json!({"setupMode":"managed","homePath":release.join("engine/codex-managed")})),
        );
        let tools = release.join("engine/tools/codex");
        let dir = tools.join("1.2.3");
        let target = match (env::consts::OS, env::consts::ARCH) {
            ("linux", "x86_64") => "x86_64-unknown-linux-musl",
            ("linux", "aarch64") => "aarch64-unknown-linux-musl",
            ("macos", "aarch64") => "aarch64-apple-darwin",
            _ => return,
        };
        put(&tools.join("active.json"), json!({"version":"1.2.3"}));
        put(
            &dir.join(".install-complete.json"),
            json!({"version":"1.2.3","target":target,"sha256":"a".repeat(64)}),
        );
        let manifest = dir.join("codex-package.json");
        put(
            &manifest,
            json!({"version":"1.2.3","target":target,"layoutVersion":1,"entrypoint":"bin/codex"}),
        );
        let lookup = || {
            released_install_for_default(&local, &local, Harness::Codex).map(|(_, binary)| binary)
        };
        for file in ["bin/codex", "bin/codex-code-mode-host", "codex-path/rg"] {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"test").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let program = dir.join("bin/codex");
        assert_eq!(lookup(), Some(program.clone()));
        put(
            &native_cfg,
            cfg(json!({"homePath":local.join("engine/codex-managed")})),
        );
        assert_eq!(lookup(), Some(program.clone()));
        put(&native_cfg, cfg(json!({"binaryPath":"custom"})));
        assert!(lookup().is_none());
        fs::remove_file(native_cfg).unwrap();
        put(
            &released_cfg,
            cfg(json!({"setupMode":"managed","binaryPath":base.join("unrelated")})),
        );
        assert!(lookup().is_none());
        put(&released_cfg, cfg(json!({"setupMode":"managed"})));
        let other = base.join("other");
        fs::rename(&program, &other).unwrap();
        symlink(&other, &program).unwrap();
        assert!(lookup().is_none());
        fs::remove_file(&program).unwrap();
        fs::rename(other, &program).unwrap();
        fs::remove_file(dir.join("codex-path/rg")).unwrap();
        assert!(lookup().is_none());
    }
}
