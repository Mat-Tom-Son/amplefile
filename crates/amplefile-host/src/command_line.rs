//! Install or render the Skill for this build’s command and profile.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

const SKILL: &str = include_str!("../../amplefile-cli/src/outside-agent.md");
use amplefile_core::identity::{CLI_COMMAND as NATIVE_NAME, CLI_EXECUTABLE};
const RELEASED_NAME: &str = "amplefile";
const TARGETS: [&str; 2] = ["codex", "claude"];

struct CommandLine {
    home: PathBuf,
    binary: Option<PathBuf>,
    appimage: bool,
    local: PathBuf,
    packaged: Option<PathBuf>,
    shadow_warning: Option<String>,
    legacy_link: Option<PathBuf>,
}

fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn same_command(path: &Path, binary: &Path) -> bool {
    executable(path) && fs::canonicalize(path).ok().as_deref() == Some(binary)
}

// Older Mac releases can already have a login-shell entry pointing to this
// bundle. Recognize it only when the named command belongs to this exact app.
// An administrator owns the entry. Only the user's own link can be removed.
#[cfg(target_os = "macos")]
fn mac_login_command(binary: &Path, entry: &Path) -> Option<PathBuf> {
    let bin = binary.parent()?.parent()?.join("bin");
    let path = bin.join(NATIVE_NAME);
    let record = fs::read_to_string(entry).ok()?;
    if !record.lines().any(|line| Path::new(line) == bin) {
        return None;
    }
    same_command(&path, binary).then_some(path)
}

fn agent_directory(home: &Path, target: &str) -> crate::HostResult<PathBuf> {
    let dir = match target {
        "codex" => ".codex",
        "claude" => ".claude",
        _ => {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::InvalidInput,
                "Choose Codex or Claude Code.",
            ));
        }
    };
    Ok(home.join(dir))
}

fn skill(home: &Path, target: &str) -> crate::HostResult<PathBuf> {
    Ok(agent_directory(home, target)?
        .join("skills")
        .join(NATIVE_NAME)
        .join("SKILL.md"))
}

fn containing_directory(path: &Path) -> crate::HostResult<&Path> {
    path.parent()
        .ok_or_else(|| io::Error::other("The installation path must have a directory."))
        .map_err(Into::into)
}

fn read_skill(path: &Path) -> crate::HostResult<Option<String>> {
    match fs::symlink_metadata(containing_directory(path)?) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(crate::HostError::with_kind(
                io::ErrorKind::AlreadyExists,
                "The Skill location is occupied.",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 1024 * 1024 => {
            Ok(Some(fs::read_to_string(path)?))
        }
        Ok(_) => Err(crate::HostError::with_kind(
            io::ErrorKind::AlreadyExists,
            "The Skill location is occupied.",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn owned_skill(text: &str) -> bool {
    text.strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---"))
        .is_some_and(|(front, _)| {
            front
                .lines()
                .any(|s| s.trim().strip_prefix("name: ") == Some(NATIVE_NAME))
        })
}

fn render_skill(command: &Path) -> Option<String> {
    let path = command.to_str()?;
    if path.contains(['`', '\r', '\n']) {
        return None;
    }
    let word = if path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
    {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\"'\"'"))
    };
    Some(
        SKILL
            .replace("{{preview_cli}}", NATIVE_NAME)
            .replace("{{preview_profile}}", amplefile_core::identity::PROFILE)
            .replace("{{command}}", &word),
    )
}

impl CommandLine {
    fn open() -> crate::HostResult<Self> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| io::Error::other("The home directory is unavailable."))?;
        let exe = env::current_exe()?;
        #[cfg(target_os = "linux")]
        if let Some(image) = amplefile_platform::appimage::image_for_current_binary() {
            return Ok(Self::at(home, Some(image), true, Path::new("/usr/bin")));
        }
        let binary = [exe.clone(), exe.with_file_name(CLI_EXECUTABLE)]
            .into_iter()
            .chain((CLI_EXECUTABLE == RELEASED_NAME).then(|| exe.with_file_name(NATIVE_NAME)))
            .find(|p| {
                p.file_name()
                    .is_some_and(|name| name == CLI_EXECUTABLE || name == NATIVE_NAME)
                    && executable(p)
            })
            .and_then(|p| fs::canonicalize(p).ok());
        let setup = Self::at(home, binary, false, Path::new("/usr/bin"));
        #[cfg(target_os = "macos")]
        if let Some(binary) = setup.binary.as_ref()
            && let Some(command) =
                mac_login_command(binary, &Path::new("/etc/paths.d").join(NATIVE_NAME))
        {
            return Ok(Self {
                packaged: Some(command),
                ..setup
            });
        }
        Ok(setup)
    }

    fn at(home: PathBuf, binary: Option<PathBuf>, appimage: bool, system_bin: &Path) -> Self {
        let local_bin = home.join(".local/bin");
        let released = system_bin.join(RELEASED_NAME);
        let local_released = local_bin.join(RELEASED_NAME);
        let local_native = local_bin.join(NATIVE_NAME);
        let shadows = executable(&released)
            && executable(&local_released)
            && fs::canonicalize(&local_released).ok() != fs::canonicalize(&released).ok();
        let shadow_warning = shadows.then(|| format!(
            "{} can take precedence over {} in Terminal. Use the full path to choose that installation.",
            local_released.display(), released.display()
        ));
        let packaged = binary.as_ref().and_then(|binary| {
            let path = system_bin.join(NATIVE_NAME);
            same_command(&path, binary).then_some(path)
        });
        let legacy_link = binary.as_ref().and_then(|binary| {
            (NATIVE_NAME != RELEASED_NAME
                && fs::symlink_metadata(&local_released)
                    .is_ok_and(|meta| meta.file_type().is_symlink())
                && same_command(&local_released, binary))
            .then_some(local_released)
        });
        Self {
            home,
            binary,
            appimage,
            local: local_native,
            packaged,
            shadow_warning,
            legacy_link,
        }
    }

    fn installed(&self) -> bool {
        self.binary
            .as_deref()
            .is_some_and(|binary| same_command(&self.local, binary))
    }

    fn skill_text(&self) -> Option<String> {
        let command = self
            .packaged
            .as_ref()
            .or_else(|| self.installed().then_some(&self.local))?;
        render_skill(command)
    }

    fn unavailable(&self) -> &'static str {
        if self.binary.is_some() {
            "Add this copy of AmpleFile to Terminal before adding its Skill."
        } else {
            "This copy of AmpleFile has no command to add."
        }
    }

    fn status(&self) -> crate::HostResult<Value> {
        let text = self.skill_text();
        let mut skills = json!({});
        for target in TARGETS {
            let path = skill(&self.home, target)?;
            let installed = match read_skill(&path) {
                Ok(None) => "none",
                Ok(Some(existing)) if text.as_ref() == Some(&existing) => "current",
                Ok(Some(existing)) if owned_skill(&existing) => "outdated",
                Ok(Some(_)) | Err(_) => "occupied",
            };
            skills[target] = json!({
                "path":path,"installed":installed,
                "available":agent_directory(&self.home, target)?.is_dir()
            });
        }
        let on_path = env::var_os("PATH").is_some_and(|p| {
            env::split_paths(&p).any(|p| Some(p.as_path()) == self.local.parent())
        });
        let command = self
            .packaged
            .as_ref()
            .unwrap_or(&self.local)
            .file_name()
            .and_then(|name| name.to_str());
        Ok(json!({
            "packagedCommand":self.packaged, "command":command, "commandPath":self.local,
            "binary":self.binary, "installed":self.installed(), "onPath":on_path, "skills":skills,
            "skillText":text, "setupMessage":text.is_none().then(|| self.unavailable()),
            "shadowWarning":self.shadow_warning, "legacyLink":self.legacy_link
        }))
    }

    fn install(&self, targets: &[String]) -> crate::HostResult<()> {
        if targets.is_empty() {
            let binary = self
                .binary
                .as_deref()
                .ok_or_else(|| io::Error::other(self.unavailable()))?;
            if self.packaged.is_none() && !self.installed() {
                fs::create_dir_all(containing_directory(&self.local)?)?;
                symlink(binary, &self.local).map_err(|error| {
                    if error.kind() == io::ErrorKind::AlreadyExists {
                        io::Error::new(
                            error.kind(),
                            format!("Another command occupies {}.", self.local.display()),
                        )
                    } else {
                        error
                    }
                })?;
            }
            return Ok(());
        }
        let text = self
            .skill_text()
            .ok_or_else(|| io::Error::other(self.unavailable()))?;
        let mut plans = Vec::new();
        for target in targets {
            let path = skill(&self.home, target)?;
            if !agent_directory(&self.home, target)?.is_dir() {
                return Err(crate::HostError::with_kind(
                    io::ErrorKind::NotFound,
                    "Set up the AI agent before adding its Skill.",
                ));
            }
            let existing = read_skill(&path)?;
            if let Some(existing) = &existing {
                if existing == &text {
                    continue;
                }
                if !owned_skill(existing) {
                    return Err(crate::error::HostProblem::SkillOccupied(path).into());
                }
            }
            plans.push((path, existing));
        }
        for (path, existing) in plans {
            let directory = containing_directory(&path)?;
            fs::create_dir_all(directory)?;
            let mut temp = tempfile::NamedTempFile::new_in(directory)?;
            temp.write_all(text.as_bytes())?;
            temp.as_file().sync_all()?;
            if let Some(previous) = existing {
                if read_skill(&path)?.as_ref() != Some(&previous) {
                    return Err(crate::HostError::failure(
                        "The Skill changed while updating it.",
                    ));
                }
                temp.persist(&path)?;
            } else {
                temp.persist_noclobber(&path)?;
            }
            fs::File::open(directory)?.sync_all()?;
        }
        Ok(())
    }

    fn remove(&self, state: &Path, target: Option<&str>) -> crate::HostResult<()> {
        let path = match target {
            Some(t) => skill(&self.home, t)?,
            None if !self.installed() => self.legacy_link.as_ref().unwrap_or(&self.local).clone(),
            None => self.local.clone(),
        };
        if self.appimage && target.is_none() && path == self.local {
            for agent in TARGETS {
                if read_skill(&skill(&self.home, agent)?)
                    .ok()
                    .flatten()
                    .is_some_and(|s| owned_skill(&s))
                {
                    return Err(crate::HostError::failure(
                        "Remove this copy’s Skills before removing its Terminal command.",
                    ));
                }
            }
        }
        remove_owned(state, &path, |p| {
            if target.is_some() {
                return Ok(read_skill(p)?.is_some_and(|text| owned_skill(&text)));
            }
            Ok(fs::symlink_metadata(p)?.file_type().is_symlink()
                && self
                    .binary
                    .as_ref()
                    .is_some_and(|binary| same_command(p, binary)))
        })?;
        if target.is_some()
            && let Some(directory) = path.parent()
        {
            // An agent or the person can keep other files alongside the Skill.
            match fs::remove_dir(directory) {
                Ok(()) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
                    ) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

pub fn outside_agent_skill() -> crate::HostResult<String> {
    let setup = CommandLine::open()?;
    setup
        .skill_text()
        .ok_or_else(|| io::Error::other(setup.unavailable()))
        .map_err(Into::into)
}

pub(crate) fn status() -> crate::HostResult<Value> {
    CommandLine::open()?.status()
}

pub(crate) fn install(targets: &[String]) -> crate::HostResult<Value> {
    let setup = CommandLine::open()?;
    setup.install(targets)?;
    CommandLine::open()?.status()
}

pub(crate) fn remove(state: &Path, target: Option<&str>) -> crate::HostResult<Value> {
    let setup = CommandLine::open()?;
    setup.remove(state, target)?;
    CommandLine::open()?.status()
}

fn remove_owned(
    state: &Path,
    path: &Path,
    owned: impl Fn(&Path) -> io::Result<bool>,
) -> crate::HostResult<()> {
    if !path.try_exists()? && fs::symlink_metadata(path).is_err() {
        return Ok(());
    }
    let entry = amplefile_platform::Entry::open(path)?;
    if !owned(path)? {
        return Err(crate::HostError::failure(
            "This file belongs to another installation or was edited. It was left in place.",
        ));
    }
    let parent = entry
        .path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid installation path."))?;
    let staging = tempfile::Builder::new()
        .prefix(".amplefile-remove-")
        .tempdir_in(parent)?;
    let held = entry.move_into(state, staging.path(), entry.name())?;
    // Leave an unexpected occupant intact even if a competing installer won the rename.
    let staged = amplefile_platform::Entry::open(&held)?;
    if staged.identity() != entry.identity() || !matches!(owned(&held), Ok(true)) {
        let dir = staging.keep();
        let moved = staged.move_into(state, parent, entry.name());
        if moved.is_ok() {
            let _ = fs::remove_dir(dir);
        }
        return Err(crate::HostError::failure(
            "The installation changed while removing it.",
        ));
    }
    fs::remove_file(held)?;
    fs::File::open(parent)?.sync_all().map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_executable(path: &Path) -> io::Result<PathBuf> {
        fs::write(path, "#!/bin/sh\nexit 0\n")?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        path.canonicalize()
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn mac_login_entry_must_resolve_to_this_bundle() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        let bundle = tmp
            .path()
            .canonicalize()?
            .join("A Folder/AmpleFile.app/Contents");
        let bin = bundle.join("bin");
        fs::create_dir_all(&bin)?;
        fs::create_dir_all(bundle.join("MacOS"))?;
        let binary = test_executable(&bundle.join("MacOS/amplefile-cli"))?;
        let entry = tmp.path().join("entry");
        fs::write(&entry, format!("{}\n", bin.display()))?;
        assert!(mac_login_command(&binary, &entry).is_none());
        symlink("../MacOS/amplefile-cli", bin.join(NATIVE_NAME))?;
        assert_eq!(
            mac_login_command(&binary, &entry),
            Some(bin.join(NATIVE_NAME))
        );
        fs::write(&entry, "/Applications/A Different.app/Contents/bin\n")?;
        assert!(mac_login_command(&binary, &entry).is_none());
        fs::write(&entry, format!("{}\n", bin.display()))?;
        fs::remove_file(bin.join(NATIVE_NAME))?;
        test_executable(&bin.join(NATIVE_NAME))?;
        assert!(mac_login_command(&binary, &entry).is_none());
        Ok(())
    }

    #[test]
    fn skill_uses_the_build_command_and_names_current_operations() {
        let command = format!("/usr/bin/{NATIVE_NAME}");
        let skill = render_skill(Path::new(&command)).unwrap();
        assert!(skill.contains(&format!("name: {NATIVE_NAME}\n")));
        assert!(skill.contains(amplefile_core::identity::PROFILE));
        assert!(skill.contains(&format!("{command} requests checklist")));
        assert!(skill.contains(&format!("{command} automations restore")));
        assert!(!skill.to_ascii_lowercase().contains("preview"));
    }

    #[test]
    fn released_and_native_packages_keep_separate_skills() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("home");
        let system = temp.path().join("usr/bin");
        fs::create_dir_all(&system)?;
        let native = test_executable(&temp.path().join("native binary"))?;
        let released = test_executable(&system.join(RELEASED_NAME))?;
        symlink(&native, system.join(NATIVE_NAME))?;
        let setup = CommandLine::at(home.clone(), Some(native.clone()), false, &system);

        for target in TARGETS {
            let agent_dir = agent_directory(&home, target)?;
            let legacy = agent_dir.join("skills/amplefile/SKILL.md");
            let released_skill = "---\nname: amplefile\ndescription: Drive AmpleFile on this computer from the command line.\n---\n\nRun `amplefile context --json`.\n";
            fs::create_dir_all(legacy.parent().unwrap())?;
            fs::write(&legacy, released_skill)?;
            assert_eq!(setup.status()?["skills"][target]["installed"], "none");
            setup.install(&[target.into()])?;
            assert_eq!(setup.status()?["skills"][target]["installed"], "current");
            assert_eq!(fs::read_to_string(&legacy)?, released_skill);
            let owned = skill(&home, target)?;
            assert!(fs::read_to_string(&owned)?.contains(&format!(
                "{} context --json",
                system.join(NATIVE_NAME).display()
            )));
            fs::write(
                &owned,
                "---\nname: amplefile-native\n---\nOld native instructions",
            )?;
            assert_eq!(setup.status()?["skills"][target]["installed"], "outdated");
            setup.remove(temp.path(), Some(target))?;
            assert!(!owned.parent().unwrap().exists());
            assert_eq!(fs::read_to_string(&legacy)?, released_skill);
        }

        assert_eq!(fs::canonicalize(system.join(RELEASED_NAME))?, released);
        Ok(())
    }

    #[test]
    fn add_to_terminal_uses_a_private_alias_and_warns_about_an_existing_shadow() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("home");
        let system = temp.path().join("usr/bin");
        fs::create_dir_all(&system)?;
        let released = test_executable(&system.join(RELEASED_NAME))?;
        let native = test_executable(&temp.path().join("bundle-cli"))?;
        let setup = CommandLine::at(home.clone(), Some(native.clone()), false, &system);
        assert_eq!(setup.status()?["skills"]["codex"]["available"], false);
        setup.install(&[])?;
        assert_eq!(
            fs::canonicalize(home.join(".local/bin/amplefile-native"))?,
            native
        );
        assert!(!home.join(".local/bin/amplefile").exists());
        assert_eq!(fs::canonicalize(system.join(RELEASED_NAME))?, released);
        assert!(setup.status()?["shadowWarning"].is_null());
        setup.remove(temp.path(), None)?;
        symlink(&native, home.join(".local/bin/amplefile"))?;
        let setup = CommandLine::at(home.clone(), Some(native), false, &system);
        let status = setup.status()?;
        assert!(
            status["shadowWarning"]
                .as_str()
                .unwrap()
                .contains("can take precedence")
        );
        assert_eq!(status["installed"], false);
        assert_eq!(
            status["legacyLink"],
            json!(home.join(".local/bin/amplefile"))
        );
        assert!(setup.skill_text().is_none());
        setup.remove(temp.path(), None)?;
        assert!(!home.join(".local/bin/amplefile").exists());
        Ok(())
    }

    #[test]
    fn missing_commands_and_other_skills_remain_safe() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path().join("home");
        let system = temp.path().join("sys");
        let destination = skill(&home, "codex")?;
        fs::create_dir_all(destination.parent().unwrap())?;
        fs::write(&destination, "---\nname: somebody-else\n---\nKeep this.")?;
        let missing = CommandLine::at(home.clone(), None, false, &system);
        assert_eq!(
            missing.status()?["skills"]["codex"]["installed"],
            "occupied"
        );
        assert!(missing.status()?["setupMessage"].is_string());
        assert!(missing.skill_text().is_none());

        let image = test_executable(&temp.path().join("AmpleFile.AppImage"))?;
        let setup = CommandLine::at(home.clone(), Some(image.clone()), true, &system);
        assert!(setup.skill_text().is_none());
        assert!(setup.install(&["codex".into()]).is_err());
        setup.install(&[])?;
        let setup = CommandLine::at(home, Some(image), true, &system);
        assert!(
            setup
                .skill_text()
                .unwrap()
                .contains(".local/bin/amplefile-native context --json")
        );
        assert!(setup.install(&["codex".into()]).is_err());
        assert!(setup.remove(temp.path(), Some("codex")).is_err());
        assert_eq!(
            fs::read_to_string(&destination)?,
            "---\nname: somebody-else\n---\nKeep this."
        );
        fs::remove_file(&destination)?;
        setup.install(&["codex".into()])?;
        assert!(setup.remove(temp.path(), None).is_err());
        setup.remove(temp.path(), Some("codex"))?;
        setup.remove(temp.path(), None)?;
        assert!(!setup.local.exists());
        Ok(())
    }
}
