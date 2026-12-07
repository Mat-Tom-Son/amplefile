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
    if h == Harness::Antigravity && entry["driver"] == "antigravity" {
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
        let dir = tools.join("antigravity-acp").join(format!("{os}-{arch}"));
        if dir.join("active.json").exists() {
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
            return bin(p);
        }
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
    pub(crate) fn runtime_path(&self) -> io::Result<OsString> {
        let mut dirs = shell_dirs();
        dirs.insert(0, self.inner.store.base.join("engine/tools/pi/bin"));
        if let Some(bin) = env::current_exe()?.parent()
            && harness::resolve(bin.join("amplefile").as_os_str()).is_some_and(|p| {
                p.canonicalize().ok().as_deref().and_then(Path::parent) == Some(bin)
            })
        {
            dirs.insert(0, bin.into());
        }
        env::join_paths(dirs).map_err(io::Error::other)
    }
    pub(crate) fn external_command(&self, h: Harness, program: &Path) -> io::Result<Command> {
        let mut cmd = if h == Harness::Antigravity {
            crate::setup::auth::antigravity_command(program, &self.inner.store.base)?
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
