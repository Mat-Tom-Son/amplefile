//! A Settings check reads the selected installation and its owner's advisory.
//! An update pins that installation and version when the person chooses it.
mod managers;
use super::{Operation, SetupAction, await_child, codex_install, install};
use crate::{Engine, Harness, invalid, lock};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Read},
    os::unix::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, mpsc},
    time::Duration,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallOwner {
    AmpleFile,
    Native,
    Homebrew,
    Npm,
    External,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessUpdate {
    pub harness: Harness,
    pub owner: InstallOwner,
    pub installed_version: Option<String>,
    pub latest_version: Option<String>,
    pub available_version: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct Installation {
    path: PathBuf,
    device: u64,
    inode: u64,
    modified: (i64, i64),
    owner: InstallOwner,
    prefix: Option<PathBuf>,
    brew: Option<managers::Brew>,
}
#[derive(Clone)]
pub(super) struct Offer {
    install: Installation,
    pub version: Version,
    current: Version,
}
// One cancellation signal covers the read-only version checks on this Engine.
// Setup operations that actually change an installation keep their own signal.
pub(crate) struct UpdateChecks {
    probe: Operation,
    pub(super) cache: Mutex<HashMap<Harness, Advisory>>,
}

impl Default for UpdateChecks {
    fn default() -> Self {
        Self {
            probe: Operation::new(SetupAction::Update),
            cache: Mutex::default(),
        }
    }
}

pub(super) struct Advisory {
    pub row: HarnessUpdate,
    offer: Option<Offer>,
}

fn package(h: Harness) -> Option<&'static str> {
    match h {
        Harness::Pi => Some("@earendil-works/pi-coding-agent"),
        Harness::Codex => Some("@openai/codex"),
        Harness::Copilot => Some("@github/copilot"),
        Harness::ClaudeCode => Some("@anthropic-ai/claude-code"),
        _ => None,
    }
}
fn bounded_json(path: &Path) -> Option<Value> {
    let f = fs::File::open(path).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    f.take(512 * 1024 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > 512 * 1024 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}
fn npm_prefix(path: &Path, h: Harness) -> Option<PathBuf> {
    let name = package(h)?;
    let tree = Path::new("lib/node_modules").join(name);
    path.ancestors().find_map(|prefix| {
        let dir = prefix.join(&tree);
        let relative = path.strip_prefix(&dir).ok()?;
        let manifest = bounded_json(&dir.join("package.json"))?;
        if manifest["name"] != name || relative.as_os_str().is_empty() {
            return None;
        }
        // Only global executable links qualify. A project-local package and a
        // package shadowed on PATH must never become a global update.
        let entry = if h == Harness::ClaudeCode {
            "claude"
        } else {
            h.id()
        };
        let linked = prefix.join("bin").join(entry).canonicalize().ok()?;
        (linked == path).then(|| prefix.to_owned())
    })
}
fn installation(engine: &Engine, h: Harness) -> Option<Installation> {
    let resolved = engine.executable(h)?;
    let path = resolved.canonicalize().ok()?;
    let m = fs::metadata(&path).ok()?;
    let tool = match h {
        Harness::Antigravity => "antigravity-acp",
        Harness::Copilot => "github-copilot-cli",
        _ => h.id(),
    };
    let private = engine.inner.store.base.join("engine/tools").join(tool);
    let brew = managers::Brew::from_path(&path);
    let (owner, prefix) = if path.starts_with(&private) && resolved.starts_with(&private) {
        (InstallOwner::AmpleFile, None)
    } else if let Some(p) = npm_prefix(&path, h) {
        (InstallOwner::Npm, Some(p))
    } else if brew.is_some() {
        (InstallOwner::Homebrew, None)
    } else if h == Harness::ClaudeCode
        && path
            .parent()
            .is_some_and(|d| d.ends_with("claude/versions"))
    {
        (InstallOwner::Native, None)
    } else {
        (InstallOwner::External, None)
    };
    Some(Installation {
        path,
        device: m.dev(),
        inode: m.ino(),
        modified: (m.mtime(), m.mtime_nsec()),
        owner,
        prefix,
        brew,
    })
}
fn command_version(
    engine: &Engine,
    i: &Installation,
    op: &Operation,
) -> crate::EngineResult<Version> {
    let mut c = Command::new(&i.path);
    c.arg("--version")
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env("DISABLE_AUTOUPDATER", "1");
    let text = managers::output(engine, &mut c, op, false)?;
    text.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-' | '+'))
        .find_map(|s| Version::parse(s.trim_start_matches('v').trim_end_matches('.')).ok())
        .ok_or_else(|| invalid("The app did not report its installed version."))
        .map_err(Into::into)
}
fn claude_channel(user: &Path, managed: &Path) -> &'static str {
    let mut files = vec![
        user.join("settings.json"),
        managed.join("managed-settings.json"),
    ];
    if let Ok(dir) = fs::read_dir(managed.join("managed-settings.d")) {
        let mut entries = dir
            .flatten()
            .filter(|e| {
                e.path().extension().is_some_and(|ex| ex == "json")
                    && !e.file_name().to_string_lossy().starts_with('.')
            })
            .map(|e| e.path())
            .collect::<Vec<_>>();
        entries.sort();
        files.extend(entries);
    }
    files
        .iter()
        .filter_map(|p| match bounded_json(p)?["autoUpdatesChannel"].as_str()? {
            "stable" => Some("stable"),
            "latest" => Some("latest"),
            _ => None,
        })
        .next_back()
        .unwrap_or("latest")
}
fn latest(
    engine: &Engine,
    h: Harness,
    i: &Installation,
    current: &Version,
    op: &Operation,
) -> crate::EngineResult<Version> {
    op.check()?;
    match i.owner {
        InstallOwner::Homebrew => {
            return i
                .brew
                .as_ref()
                .ok_or_else(|| invalid("Unknown Homebrew owner."))?
                .latest(engine, op);
        }
        InstallOwner::Npm => return managers::npm_latest(engine, i, h, current, op),
        _ => (),
    }
    let owner = i.owner;
    read_release(op, move || published_version(h, owner))
}

// A blocked HTTP read has no cancellation handle. Only the vendor lookup runs
// separately. It owns no Engine, profile lock, cache writer or child process.
// A late answer cannot publish an offer or start an installation.
fn read_release(
    op: &Operation,
    lookup: impl FnOnce() -> crate::EngineResult<Version> + Send + 'static,
) -> crate::EngineResult<Version> {
    op.check()?;
    let (send, response) = mpsc::channel();
    std::thread::Builder::new()
        .name("amplefile-release-query".into())
        .spawn(move || {
            let _ = send.send(lookup());
        })?;
    loop {
        op.check()?;
        match response.recv_timeout(Duration::from_millis(40)) {
            Ok(result) => {
                op.check()?;
                return result;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("The vendor version check stopped.").into());
            }
        }
    }
}

fn published_version(h: Harness, owner: InstallOwner) -> crate::EngineResult<Version> {
    match h {
        Harness::Codex if owner == InstallOwner::AmpleFile => codex_install::latest_version(),
        Harness::Antigravity => Version::parse(&install::antigravity_source()?.0)
            .map_err(io::Error::other)
            .map_err(Into::into),
        Harness::Pi | Harness::Copilot => Ok(install::npm_source(h)?.1),
        Harness::ClaudeCode if owner == InstallOwner::Native => {
            let home = env::var_os("CLAUDE_CONFIG_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".claude")
                });
            let managed = if cfg!(target_os = "macos") {
                Path::new("/Library/Application Support/ClaudeCode")
            } else {
                Path::new("/etc/claude-code")
            };
            let channel = claude_channel(&home, managed);
            let response = install::fetch(&format!(
                "https://downloads.claude.ai/claude-code-releases/{channel}"
            ))?;
            let mut text = String::new();
            response.into_reader().take(128).read_to_string(&mut text)?;
            Version::parse(text.trim())
                .map_err(|_| invalid("The Claude release channel returned an invalid version."))
                .map_err(Into::into)
        }
        _ => {
            let name = package(h).ok_or_else(|| invalid("Unknown vendor package."))?;
            let address = format!(
                "https://registry.npmjs.org/{}/latest",
                name.replace('/', "%2F")
            );
            let v = install::metadata(&address, 2 * 1024 * 1024)?;
            if v["name"] != name {
                return Err(invalid("The registry returned another package.").into());
            }
            Version::parse(v["version"].as_str().unwrap_or(""))
                .map_err(|_| invalid("The registry returned an invalid version."))
                .map_err(Into::into)
        }
    }
}
fn inspect(engine: &Engine, h: Harness) -> Option<Advisory> {
    let op = &engine.inner.update_checks.probe;
    op.check().ok()?;
    let install = installation(engine, h)?;
    let mut row = HarnessUpdate {
        harness: h,
        owner: install.owner,
        installed_version: None,
        latest_version: None,
        available_version: None,
        error: None,
    };
    let check = (|| {
        let current = command_version(engine, &install, op)?;
        row.installed_version = Some(current.to_string());
        if install.owner == InstallOwner::External {
            return Ok(None);
        }
        let version = latest(engine, h, &install, &current, op)?;
        row.latest_version = Some(version.to_string());
        if version <= current || !version.pre.is_empty() {
            return Ok(None);
        }
        row.available_version = Some(version.to_string());
        Ok(Some(Offer {
            install,
            version,
            current,
        }))
    })();
    let offer = check.unwrap_or_else(|e: io::Error| {
        row.error = Some(e.to_string());
        None
    });
    Some(Advisory { row, offer })
}
impl Engine {
    /// Called once Quit is committed, before waiting for outstanding requests.
    /// Keep the cache readable and leave actual setup work on its normal path.
    pub fn stop_update_checks(&self) {
        self.inner.update_checks.probe.cancel();
    }

    pub fn harness_updates(&self, refresh: bool) -> Vec<HarnessUpdate> {
        let checks = &self.inner.update_checks;
        if refresh && !checks.probe.cancelled() {
            let rows = std::thread::scope(|s| {
                Harness::ALL
                    .map(|h| s.spawn(move || inspect(self, h)))
                    .map(|t| t.join().ok().flatten())
            });
            let mut cache = lock(&checks.cache);
            if !checks.probe.cancelled() {
                cache.clear();
                cache.extend(rows.into_iter().flatten().map(|r| (r.row.harness, r)));
            }
        }
        let cache = lock(&checks.cache);
        Harness::ALL
            .iter()
            .filter_map(|h| cache.get(h).map(|a| a.row.clone()))
            .collect()
    }
    pub(super) fn update_offer(&self, h: Harness, version: &str) -> crate::EngineResult<Offer> {
        lock(&self.inner.update_checks.cache)
            .get(&h)
            .and_then(|a| a.offer.clone())
            .filter(|o| o.version.to_string() == version)
            .ok_or_else(|| invalid("Check for updates to this app first."))
            .map_err(Into::into)
    }
}
impl Offer {
    pub fn verify(&self, engine: &Engine, h: Harness) -> crate::EngineResult<()> {
        if installation(engine, h).as_ref() != Some(&self.install)
            || command_version(engine, &self.install, &Operation::new(SetupAction::Update))?
                != self.current
        {
            return Err(
                invalid("The selected installation changed. Check for updates again.").into(),
            );
        }
        Ok(())
    }
    pub fn external_update(
        &self,
        engine: &Engine,
        h: Harness,
        op: &Operation,
    ) -> crate::EngineResult<bool> {
        let mut command = match self.install.owner {
            InstallOwner::AmpleFile => return Ok(false),
            InstallOwner::Native => {
                op.verify_version(
                    &latest(engine, h, &self.install, &self.current, op)?.to_string(),
                )?;
                let mut c = Command::new(&self.install.path);
                c.arg("update");
                c
            }
            InstallOwner::Homebrew => {
                let brew = self
                    .install
                    .brew
                    .as_ref()
                    .ok_or_else(|| invalid("Unknown Homebrew installation."))?;
                op.verify_version(&brew.latest(engine, op)?.to_string())?;
                brew.upgrade()
            }
            InstallOwner::Npm => managers::npm_upgrade(engine, &self.install, h, &self.version)?,
            InstallOwner::External => {
                return Err(invalid("Use the original installer to update this app.").into());
            }
        };
        op.check()?;
        command
            .current_dir(&engine.inner.store.root)
            .env("PATH", engine.runtime_path()?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        await_child(&mut command.spawn()?, op, Duration::from_secs(300))?;
        let new = installation(engine, h)
            .filter(|i| i.owner == self.install.owner && i.prefix == self.install.prefix)
            .ok_or_else(|| invalid("The updated installation could not be located."))?;
        if command_version(engine, &new, op)? != self.version {
            return Err(
                invalid("The original installer did not activate the selected version.").into(),
            );
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::HashMap,
        os::unix::fs::{PermissionsExt, symlink},
        time::Instant,
    };
    fn script(file: &Path, body: &str) -> io::Result<()> {
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(file, format!("#!/bin/sh\nset -eu\n{body}\n"))?;
        fs::set_permissions(file, fs::Permissions::from_mode(0o755))
    }
    #[test]
    fn original_npm_installer_must_offer_and_activate_the_selected_version() -> io::Result<()> {
        let t = tempfile::tempdir()?;
        let state = t.path().join("state");
        let prefix = t.path().join("npm prefix");
        let pkg = prefix.join("lib/node_modules/@earendil-works/pi-coding-agent");
        let actual = pkg.join("cli");
        script(&actual, r#"cat "${0%/*}/version""#)?;
        // A real global executable usually receives the bin symlink as argv[0].
        fs::write(pkg.join("version"), "1.7.0\n")?;
        fs::write(
            pkg.join("package.json"),
            r#"{"name":"@earendil-works/pi-coding-agent"}"#,
        )?;
        fs::create_dir_all(prefix.join("bin"))?;
        symlink(&actual, prefix.join("bin/pi"))?;
        let npm = state.join("engine/tools/pi/bin/npm");
        script(
            &npm,
            r#"
case "$1" in
outdated)
  test "$2" = --global && test "$3" = --prefix
  echo '{"@earendil-works/pi-coding-agent":{"latest":"1.8.0"}}'
  exit 1;;
install)
  test "$2" = --global && test "$3" = --prefix
  test "$8" = '@earendil-works/pi-coding-agent@1.8.0'
  echo '1.8.0' > "$4/lib/node_modules/@earendil-works/pi-coding-agent/version";;
*) exit 3;;
esac"#,
        )?;
        let engine = Engine::open_with_programs(
            &state,
            Harness::ALL
                .into_iter()
                .map(|h| {
                    (
                        h,
                        if h == Harness::Pi {
                            prefix.join("bin/pi")
                        } else {
                            t.path().join("absent")
                        },
                    )
                })
                .collect::<HashMap<_, _>>(),
        )?;
        assert!(engine.harness_updates(false).is_empty());
        assert!(
            engine
                .setup(
                    Harness::Pi,
                    crate::SetupRequest::Update {
                        version: "1.8.0".into()
                    }
                )
                .is_err()
        );
        let updates = engine.harness_updates(true);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].owner, InstallOwner::Npm);
        assert_eq!(updates[0].available_version.as_deref(), Some("1.8.0"));
        assert_eq!(fs::read_to_string(pkg.join("version"))?.trim(), "1.7.0");
        assert!(
            engine
                .setup(
                    Harness::Pi,
                    crate::SetupRequest::Update {
                        version: "2.0.0".into()
                    }
                )
                .is_err()
        );
        let offer = engine.update_offer(Harness::Pi, "1.8.0")?;
        engine.setup(
            Harness::Pi,
            crate::SetupRequest::Update {
                version: "1.8.0".into(),
            },
        )?;
        let until = Instant::now() + Duration::from_secs(10);
        while let Some(s) = engine.setup_state(Harness::Pi) {
            assert_ne!(s.phase, crate::SetupPhase::Failed, "{:?}", s.error);
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(fs::read_to_string(pkg.join("version"))?.trim(), "1.8.0");
        assert!(offer.verify(&engine, Harness::Pi).is_err());
        assert!(engine.harness_updates(true)[0].available_version.is_none());
        // An unrecognized wrapper with the same version cannot inherit the old owner's offer.
        fs::remove_file(prefix.join("bin/pi"))?;
        script(&prefix.join("bin/pi"), "echo 1.8.0")?;
        assert_eq!(
            engine.harness_updates(true)[0].owner,
            InstallOwner::External
        );
        assert!(!state.join("engine/userdata/settings.json").exists());
        Ok(())
    }
    #[test]
    fn brew_reads_its_own_release_channel_and_only_upgrades_its_own_keg() -> io::Result<()> {
        let t = tempfile::tempdir()?;
        let prefix = t.path().join("brew");
        let active = prefix.join("Caskroom/claude-code/1.0.0/claude");
        script(&active, r#"cat "${0%/*}/version""#)?;
        let version = active.with_file_name("version");
        fs::write(&version, "1.0.0\n")?;
        let brew = prefix.join("bin/brew");
        script(
            &brew,
            r#"case "$1" in
--prefix) cd "${0%/*}/.." && pwd -P;;
info) echo '{"casks":[{"version":"1.1.0,42"}]}';;
upgrade)
  test ! -t 0
  test "$2" = --cask && test "$3" = claude-code
  prefix="${0%/*}/../Caskroom/claude-code/1.0.0"
  touch "$prefix/updating"
  while test ! -f "$prefix/continue"; do sleep .02; done
  echo 1.1.0 > "$prefix/version";;
*) exit 3;;
esac"#,
        )?;
        let engine = Engine::open_with_programs(
            t.path().join("state"),
            HashMap::from([(Harness::ClaudeCode, active.clone())]),
        )?;
        let check = inspect(&engine, Harness::ClaudeCode).unwrap();
        assert_eq!(check.row.owner, InstallOwner::Homebrew);
        assert_eq!(check.row.available_version.as_deref(), Some("1.1.0"));
        lock(&engine.inner.update_checks.cache).insert(Harness::ClaudeCode, check);
        let admitted = engine
            .setup(
                Harness::ClaudeCode,
                crate::SetupRequest::Update {
                    version: "1.1.0".into(),
                },
            )?
            .unwrap();
        assert_eq!(admitted.phase, crate::SetupPhase::Waiting);
        let until = Instant::now() + Duration::from_secs(10);
        while !active.with_file_name("updating").exists() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(15));
        }
        let during = engine.setup_state(Harness::ClaudeCode).unwrap();
        assert_eq!(during.id, admitted.id);
        assert_eq!(during.phase, crate::SetupPhase::Working);
        // Cancelling a background check must never signal the active installer.
        engine.stop_update_checks();
        fs::write(active.with_file_name("continue"), [])?;
        while let Some(state) = engine.setup_state(Harness::ClaudeCode) {
            assert_ne!(state.phase, crate::SetupPhase::Failed, "{:?}", state.error);
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(fs::read_to_string(version)?, "1.1.0\n");
        engine.shutdown();
        drop(engine);
        script(&brew, "echo /different-prefix")?;
        let reopened = Engine::open_with_programs(
            t.path().join("state"),
            HashMap::from([(Harness::ClaudeCode, active)]),
        )?;
        let changed = inspect(&reopened, Harness::ClaudeCode).unwrap();
        assert!(changed.row.error.is_some() && changed.offer.is_none());
        Ok(())
    }
    #[test]
    fn quitting_drops_a_slow_release_answer_without_waiting_for_the_network() {
        let probe = Operation::new(SetupAction::Update);
        let (started, waiting) = mpsc::channel();
        let (reply, held) = mpsc::channel();
        let (exited, finished) = mpsc::channel();
        std::thread::scope(|s| {
            let op = &probe;
            let read = s.spawn(move || {
                read_release(op, move || {
                    started.send(()).unwrap();
                    held.recv_timeout(Duration::from_secs(10)).unwrap();
                    exited.send(()).unwrap();
                    Ok(Version::new(2, 0, 0))
                })
            });
            waiting.recv_timeout(Duration::from_secs(5)).unwrap();
            probe.cancel();
            let error = read.join().unwrap().unwrap_err();
            assert_eq!(io::Error::from(error).kind(), io::ErrorKind::Interrupted);
            // The version arrives only after the server can release its peer.
            reply.send(()).unwrap();
            finished.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        assert!(read_release(&probe, || panic!("started after Quit")).is_err());
    }

    #[test]
    fn quit_reaps_a_stalled_brew_check_and_keeps_the_last_complete_result() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let prefix = temp.path().join("brew");
        let active = prefix.join("Caskroom/claude-code/1.0.0/claude");
        script(&active, "echo 1.0.0")?;
        let brew = prefix.join("bin/brew");
        let marker = prefix.join("waiting");
        script(
            &brew,
            r#"test "$HOMEBREW_NO_AUTO_UPDATE" = 1
cd "${0%/*}/.."
case "$1" in
--prefix) pwd -P;;
info)
  if test -f hold; then
    echo $$ > waiting
    exec sleep 12
  fi
  echo '{"casks":[{"version":"1.1.0,42"}]}';;
*) exit 3;;
esac"#,
        )?;
        let programs = Harness::ALL
            .into_iter()
            .map(|h| {
                let path = if h == Harness::ClaudeCode {
                    active.clone()
                } else {
                    temp.path().join("absent")
                };
                (h, path)
            })
            .collect();
        let engine = Engine::open_with_programs(temp.path().join("state"), programs)?;
        let check = || {
            let rows = engine.harness_updates(true);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].available_version.as_deref(), Some("1.1.0"));
        };
        check();
        fs::write(prefix.join("hold"), [])?;
        std::thread::scope(|s| -> io::Result<()> {
            let pending = s.spawn(check);
            let until = Instant::now() + Duration::from_secs(5);
            let pid = loop {
                if let Some(pid) = fs::read_to_string(&marker)
                    .ok()
                    .and_then(|s| s.trim().parse::<libc::pid_t>().ok())
                {
                    break pid;
                }
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(10));
            };
            let now = Instant::now();
            engine.stop_update_checks();
            pending.join().unwrap();
            assert!(now.elapsed() < Duration::from_secs(3));
            // SAFETY: signal zero only checks whether the owned test child remains.
            assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
            assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
            Ok(())
        })?;
        fs::remove_file(&marker)?;
        check();
        assert!(!marker.exists());
        engine.shutdown();
        Ok(())
    }

    #[test]
    fn claude_management_settings_take_precedence_over_user_channel() -> io::Result<()> {
        let t = tempfile::tempdir()?;
        let u = t.path().join("user");
        let m = t.path().join("managed");
        fs::create_dir(&u)?;
        fs::create_dir_all(m.join("managed-settings.d"))?;
        fs::write(
            u.join("settings.json"),
            r#"{"autoUpdatesChannel":"stable"}"#,
        )?;
        assert_eq!(claude_channel(&u, &m), "stable");
        fs::write(
            m.join("managed-settings.d/10-policy.json"),
            r#"{"autoUpdatesChannel":"latest"}"#,
        )?;
        fs::write(
            m.join("managed-settings.d/.inactive.json"),
            r#"{"autoUpdatesChannel":"stable"}"#,
        )?;
        assert_eq!(claude_channel(&u, &m), "latest");
        Ok(())
    }
}
