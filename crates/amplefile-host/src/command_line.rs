//! Settings manages the user-local command and the portable outside-agent Skill.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, symlink},
    path::{Path, PathBuf},
};
use uuid::Uuid;
pub const SKILL: &str = include_str!("../../amplefile-cli/src/outside-agent.md");
fn home() -> io::Result<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("The home directory is unavailable."))
}
fn skill(home: &Path, target: &str) -> io::Result<PathBuf> {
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
    Ok(home.join(dir).join("skills/amplefile/SKILL.md"))
}
fn cli() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(image) = amplefile_platform::appimage::image_for_current_binary() {
        return Ok(image);
    }
    let cli = env::current_exe()?.with_file_name("amplefile");
    if !cli.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "Build the CLI beside the Engine.",
        ));
    }
    Ok(cli)
}
fn read_skill(p: &Path) -> io::Result<Option<String>> {
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_file() && m.len() <= 1024 * 1024 => Ok(Some(fs::read_to_string(p)?)),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "The Skill location is occupied.",
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn owned_skill(text: &str) -> bool {
    text.strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---"))
        .is_some_and(|(front, _)| front.lines().any(|s| s.trim() == "name: amplefile"))
}
fn status_at(home: &Path, cli: &Path) -> io::Result<Value> {
    let path = home.join(".local/bin/amplefile");
    let installed = fs::canonicalize(&path).ok().as_deref() == Some(cli);
    let on_path = env::var_os("PATH")
        .is_some_and(|v| env::split_paths(&v).any(|p| p == path.parent().unwrap()));
    let mut skills = json!({});
    for t in ["codex", "claude"] {
        let p = skill(home, t)?;
        let status = match read_skill(&p) {
            Ok(None) => "none",
            Ok(Some(s)) if s == SKILL => "current",
            Ok(Some(s)) if owned_skill(&s) => "outdated",
            Ok(Some(_)) => "occupied",
            Err(_) => "occupied",
        };
        skills[t] = json!({"path":p,"installed":status});
    }
    let packaged = ["/usr/bin/amplefile-native", "/usr/bin/amplefile"]
        .into_iter()
        .find(|candidate| fs::canonicalize(candidate).ok().as_deref() == Some(cli));
    Ok(
        json!({"packagedCommand":packaged,"command":"amplefile","commandPath":path,"binary":cli,"installed":installed,"onPath":on_path,"skills":skills}),
    )
}
pub(crate) fn status() -> io::Result<Value> {
    status_at(&home()?, &cli()?)
}
pub(crate) fn install(targets: &[String]) -> io::Result<Value> {
    let home = home()?;
    let cli = cli()?;
    let path = home.join(".local/bin/amplefile");
    let mut plans = vec![];
    for target in targets {
        let dest = skill(&home, target)?;
        if let Some(text) = read_skill(&dest)? {
            if text == SKILL {
                continue;
            }
            if !owned_skill(&text) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("A different Skill occupies {}.", dest.display()),
                ));
            }
        }
        plans.push(dest);
    }
    if targets.is_empty() && fs::canonicalize(&path).ok().as_deref() != Some(&cli) {
        fs::create_dir_all(path.parent().unwrap())?;
        symlink(&cli, &path).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                io::Error::new(
                    e.kind(),
                    format!("Another command occupies {}.", path.display()),
                )
            } else {
                e
            }
        })?;
    }
    for dest in plans {
        let dir = dest.parent().unwrap();
        fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".amplefile-{}.tmp", Uuid::new_v4()));
        let result = (|| -> io::Result<()> {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(SKILL.as_bytes())?;
            f.sync_all()?;
            fs::rename(&tmp, &dest)?;
            fs::File::open(dir)?.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result?;
    }
    status_at(&home, &cli)
}

pub(crate) fn remove(target: Option<&str>) -> io::Result<Value> {
    let home = home()?;
    let cli = cli()?;
    remove_at(&home, &cli, target)?;
    status_at(&home, &cli)
}
fn remove_at(home: &Path, cli: &Path, target: Option<&str>) -> io::Result<()> {
    let path = match target {
        Some(t) => skill(home, t)?,
        None => home.join(".local/bin/amplefile"),
    };
    let owned = |p: &Path| -> io::Result<bool> {
        if target.is_some() {
            return Ok(read_skill(p)?.as_deref() == Some(SKILL));
        }
        Ok(fs::symlink_metadata(p)?.file_type().is_symlink() && fs::canonicalize(p)? == cli)
    };
    if !path.try_exists()? && fs::symlink_metadata(&path).is_err() {
        return Ok(());
    }
    let entry = amplefile_platform::Entry::open(&path)?;
    if !owned(&path)? {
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
    #[test]
    fn remove_only_matching_user_local_installation() -> io::Result<()> {
        let t = tempfile::tempdir()?;
        let home = t.path();
        let cli = home.join("native-command");
        fs::write(&cli, b"cli")?;
        fs::create_dir_all(home.join(".local/bin"))?;
        let link = home.join(".local/bin/amplefile");
        symlink(&cli, &link)?;
        remove_at(home, &cli, None)?;
        assert!(!link.exists());
        fs::write(&link, b"mine")?;
        assert!(remove_at(home, &cli, None).is_err());
        assert_eq!(fs::read(&link)?, b"mine");
        let file = skill(home, "codex")?;
        fs::create_dir_all(file.parent().unwrap())?;
        fs::write(&file, SKILL)?;
        remove_at(home, &cli, Some("codex"))?;
        assert!(!file.exists());
        fs::write(&file, "locally changed")?;
        assert!(remove_at(home, &cli, Some("codex")).is_err());
        assert_eq!(fs::read_to_string(file)?, "locally changed");
        Ok(())
    }
}
