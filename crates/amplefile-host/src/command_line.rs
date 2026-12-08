//! The native Skill has its own directory. The released app manages its
//! separate amplefile Skill and can coexist with this installation.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

const SKILL: &str = include_str!("../../amplefile-cli/src/outside-agent.md");
const NATIVE_NAME: &str = "amplefile-native";
const RELEASED_NAME: &str = "amplefile";
const TARGETS: [&str; 2] = ["codex", "claude"];

struct CommandLine {
    home: PathBuf,
    binary: Option<PathBuf>,
    appimage: bool,
    local: PathBuf,
    packaged: Option<PathBuf>,
    shadow_warning: Option<String>,
    other_command: Option<String>,
}

fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn same_command(path: &Path, binary: &Path) -> bool {
    executable(path) && fs::canonicalize(path).ok().as_deref() == Some(binary)
}

fn agent_directory(home: &Path, target: &str) -> io::Result<PathBuf> {
    let dir = match target {
        "codex" => ".codex",
        "claude" => ".claude",
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose Codex or Claude Code.",
            ));
        }
    };
    Ok(home.join(dir))
}

fn skill(home: &Path, target: &str) -> io::Result<PathBuf> {
    Ok(agent_directory(home, target)?
        .join("skills")
        .join(NATIVE_NAME)
        .join("SKILL.md"))
}

fn read_skill(path: &Path) -> io::Result<Option<String>> {
    match fs::symlink_metadata(path.parent().unwrap()) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "The Skill location is occupied.",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 1024 * 1024 => {
            Ok(Some(fs::read_to_string(path)?))
        }
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "The Skill location is occupied.",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn owned_skill(text: &str) -> bool {
    text.strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---"))
        .is_some_and(|(front, _)| front.lines().any(|s| s.trim() == "name: amplefile-native"))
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
    Some(SKILL.replace("{{command}}", &word))
}

impl CommandLine {
    fn open() -> io::Result<Self> {
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| io::Error::other("The home directory is unavailable."))?;
        let exe = env::current_exe()?;
        #[cfg(target_os = "linux")]
        if let Some(image) = amplefile_platform::appimage::image_for_current_binary() {
            return Ok(Self::at(home, Some(image), true, Path::new("/usr/bin")));
        }
        let binary = [
            exe.clone(),
            exe.with_file_name(RELEASED_NAME),
            exe.with_file_name(NATIVE_NAME),
        ]
        .into_iter()
        .find(|p| {
            p.file_name()
                .is_some_and(|name| name == RELEASED_NAME || name == NATIVE_NAME)
                && executable(p)
        })
        .and_then(|p| fs::canonicalize(p).ok());
        Ok(Self::at(home, binary, false, Path::new("/usr/bin")))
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
        let other_command = binary.as_ref().and_then(|binary| {
            executable(&released)
                .then_some(&released)
                .filter(|path| !same_command(path, binary))
                .map(|path| {
                    format!(
                        "{} is already available in Terminal from another installation.",
                        path.display()
                    )
                })
        });
        let mut local = local_native.clone();
        let mut packaged = None;
        if let Some(binary) = &binary {
            packaged = [system_bin.join(NATIVE_NAME), released]
                .into_iter()
                .find(|path| same_command(path, binary));
            // Preserve the Remove action for a link created by an earlier native build.
            if !same_command(&local_native, binary) && same_command(&local_released, binary) {
                local = local_released;
            }
        }
        Self {
            home,
            binary,
            appimage,
            local,
            packaged,
            shadow_warning,
            other_command,
        }
    }

    fn installed(&self) -> bool {
        self.binary
            .as_deref()
            .is_some_and(|binary| same_command(&self.local, binary))
    }

    fn skill_text(&self) -> Option<String> {
        let command = if self.appimage {
            self.installed().then_some(&self.local)
        } else {
            self.packaged.as_ref().or(self.binary.as_ref())
        }?;
        render_skill(command)
    }

    fn unavailable(&self) -> &'static str {
        if self.appimage {
            "Add this copy of AmpleFile to Terminal before adding its Skill."
        } else {
            "This copy of AmpleFile has no command to add."
        }
    }

    fn status(&self) -> io::Result<Value> {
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
            "shadowWarning":self.shadow_warning, "otherCommand":self.other_command
        }))
    }

    fn install(&self, targets: &[String]) -> io::Result<()> {
        if targets.is_empty() {
            let binary = self
                .binary
                .as_deref()
                .ok_or_else(|| io::Error::other(self.unavailable()))?;
            if self.packaged.is_none() && !self.installed() {
                fs::create_dir_all(self.local.parent().unwrap())?;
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
                return Err(io::Error::new(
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
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("A different Skill occupies {}.", path.display()),
                    ));
                }
            }
            plans.push((path, existing));
        }
        for (path, existing) in plans {
            let directory = path.parent().unwrap();
            fs::create_dir_all(directory)?;
            let mut temp = tempfile::NamedTempFile::new_in(directory)?;
            temp.write_all(text.as_bytes())?;
            temp.as_file().sync_all()?;
            if let Some(previous) = existing {
                if read_skill(&path)?.as_ref() != Some(&previous) {
                    return Err(io::Error::other("The Skill changed while updating it."));
                }
                temp.persist(&path)?;
            } else {
                temp.persist_noclobber(&path)?;
            }
            fs::File::open(directory)?.sync_all()?;
        }
        Ok(())
    }

    fn remove(&self, target: Option<&str>) -> io::Result<()> {
        let path = match target {
            Some(t) => skill(&self.home, t)?,
            None => self.local.clone(),
        };
        if self.appimage && target.is_none() {
            for agent in TARGETS {
                if read_skill(&skill(&self.home, agent)?)
                    .ok()
                    .flatten()
                    .is_some_and(|s| owned_skill(&s))
                {
                    return Err(io::Error::other(
                        "Remove this copy’s Skills before removing its Terminal command.",
                    ));
                }
            }
        }
        remove_owned(&path, |p| {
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
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

pub fn outside_agent_skill() -> io::Result<String> {
    let setup = CommandLine::open()?;
    setup
        .skill_text()
        .ok_or_else(|| io::Error::other(setup.unavailable()))
}

pub(crate) fn status() -> io::Result<Value> {
    CommandLine::open()?.status()
}

pub(crate) fn install(targets: &[String]) -> io::Result<Value> {
    let setup = CommandLine::open()?;
    setup.install(targets)?;
    CommandLine::open()?.status()
}

pub(crate) fn remove(target: Option<&str>) -> io::Result<Value> {
    let setup = CommandLine::open()?;
    setup.remove(target)?;
    CommandLine::open()?.status()
}

fn remove_owned(path: &Path, owned: impl Fn(&Path) -> io::Result<bool>) -> io::Result<()> {
    if !path.try_exists()? && fs::symlink_metadata(&path).is_err() {
        return Ok(());
    }
    let entry = amplefile_platform::Entry::open(path)?;
    if !owned(path)? {
        return Err(io::Error::other(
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
    let held = entry.move_into(staging.path(), entry.name())?;
    // Leave an unexpected occupant intact even if a competing installer won the rename.
    let staged = amplefile_platform::Entry::open(&held)?;
    if staged.identity() != entry.identity() || !matches!(owned(&held), Ok(true)) {
        let dir = staging.keep();
        let moved = staged.move_into(parent, entry.name());
        if moved.is_ok() {
            let _ = fs::remove_dir(dir);
        }
        return Err(io::Error::other(
            "The installation changed while removing it.",
        ));
    }
    fs::remove_file(held)?;
    fs::File::open(parent)?.sync_all()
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
            setup.remove(Some(target))?;
            assert!(!owned.parent().unwrap().exists());
            assert_eq!(fs::read_to_string(&legacy)?, released_skill);
        }

        assert_eq!(fs::canonicalize(system.join(RELEASED_NAME))?, released);
        // A package using the public name identifies itself by its resolved binary.
        fs::remove_file(system.join(NATIVE_NAME))?;
        fs::remove_file(system.join(RELEASED_NAME))?;
        symlink(&native, system.join(RELEASED_NAME))?;
        let setup = CommandLine::at(home, Some(native), false, &system);
        assert_eq!(setup.status()?["command"], RELEASED_NAME);
        setup.install(&[])?;
        assert!(!setup.local.exists());
        assert!(setup.skill_text().unwrap().contains(&format!(
            "{} context --json",
            system.join(RELEASED_NAME).display()
        )));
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
        assert!(
            setup.status()?["otherCommand"]
                .as_str()
                .unwrap()
                .contains("already available")
        );
        setup.remove(None)?;
        symlink(&native, home.join(".local/bin/amplefile"))?;
        let setup = CommandLine::at(home.clone(), Some(native), false, &system);
        let status = setup.status()?;
        assert!(
            status["shadowWarning"]
                .as_str()
                .unwrap()
                .contains("can take precedence")
        );
        assert_eq!(status["installed"], true);
        setup.remove(None)?;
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
        assert!(setup.remove(Some("codex")).is_err());
        assert_eq!(
            fs::read_to_string(&destination)?,
            "---\nname: somebody-else\n---\nKeep this."
        );
        fs::remove_file(&destination)?;
        setup.install(&["codex".into()])?;
        assert!(setup.remove(None).is_err());
        setup.remove(Some("codex"))?;
        setup.remove(None)?;
        assert!(!setup.local.exists());
        Ok(())
    }
}
