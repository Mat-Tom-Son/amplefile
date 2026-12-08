use super::SetupAction;
use crate::{Engine, Harness, invalid};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
const SETUP_HEADER: &str = r#"#!/bin/sh
/bin/rm -f -- "$0"
/bin/rmdir -- "${0%/*}"
cd "$HOME" || exit 1
export PATH="$PATH:$HOME/.local/bin"
"#;

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}
pub(super) fn launch(engine: &Engine, h: Harness, action: SetupAction) -> io::Result<()> {
    let run = match (h, action) {
        (Harness::ClaudeCode, SetupAction::Install) => {
            "curl -fsSL https://claude.ai/install.sh | bash".into()
        }
        (_, a) => {
            let program = engine
                .executable(h)
                .ok_or_else(|| invalid("This AI agent app is not installed."))?;
            let cmd = quote(
                program
                    .to_str()
                    .ok_or_else(|| invalid("Invalid executable path."))?,
            );
            match (h, a) {
                (Harness::ClaudeCode, SetupAction::Update) => format!("exec {cmd} update"),
                (Harness::Copilot, SetupAction::SignIn) => format!("exec {cmd} login"),
                (Harness::ClaudeCode | Harness::Pi, SetupAction::SignIn) => format!("exec {cmd}"),
                _ => return Err(invalid("Unsupported terminal setup action.")),
            }
        }
    };
    let stage = tempfile::Builder::new()
        .prefix("amplefile-setup-")
        .tempdir()?;
    let script = stage.path().join(format!("{}.command", h.label()));
    let mut f = fs::File::create_new(&script)?;
    f.write_all(SETUP_HEADER.as_bytes())?;
    writeln!(f, "{run}")?;
    f.sync_all()?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    drop(f);
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("/usr/bin/open");
        c.args(["-b", "com.apple.Terminal"]).arg(&script);
        c
    } else {
        linux_command(&script)?
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let result = child.wait();
        if result.is_ok_and(|s| s.success()) {
            let _ = stage.keep();
        }
    });
    Ok(())
}
fn linux_command(script: &Path) -> io::Result<Command> {
    let candidates = [
        "xdg-terminal-exec",
        "ghostty",
        "foot",
        "kitty",
        "alacritty",
        "gnome-terminal",
        "kgx",
        "konsole",
        "xfce4-terminal",
        "mate-terminal",
        "xterm",
    ];
    let mut programs = Vec::new();
    if let Some(v) = env::var_os("TERMINAL") {
        programs.push(PathBuf::from(v));
    }
    programs.extend(candidates.map(PathBuf::from));
    for p in programs {
        if let Some(p) = crate::harness::resolve(p.as_os_str()) {
            let mut c = Command::new(&p);
            match p.file_name().and_then(|v| v.to_str()).unwrap_or("") {
                "xdg-terminal-exec" | "gnome-terminal" | "kgx" => {
                    c.arg("--");
                }
                "kitty" | "foot" => {}
                "xfce4-terminal" => {
                    c.arg("--execute");
                }
                _ => {
                    c.arg("-e");
                }
            }
            c.arg(script);
            return Ok(c);
        }
    }
    Err(invalid(
        "Install a terminal to open the vendor's setup program.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_terminal_keeps_inherited_path_and_can_find_local_tools() -> io::Result<()> {
        let scratch = tempfile::tempdir()?;
        let terminal_home = scratch.path().join("home");
        let local = terminal_home.join(".local/bin");
        let stage = scratch.path().join("stage");
        fs::create_dir_all(&local)?;
        fs::create_dir(&stage)?;
        let utility = local.join("local-fixture-command");
        fs::write(&utility, b"#!/bin/sh\nprintf 'tool ran\n'")?;
        fs::set_permissions(&utility, fs::Permissions::from_mode(0o700))?;
        let file = stage.join("setup.command");
        fs::write(
            &file,
            format!("{SETUP_HEADER}printf '%s\\n' \"$PATH\"\nexec local-fixture-command\n"),
        )?;
        let output = Command::new("/bin/sh")
            .arg(file)
            .env_clear()
            .env("HOME", &terminal_home)
            .env("PATH", "/private/inherited/bin")
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("/private/inherited/bin:{}\ntool ran\n", local.display())
        );
        Ok(())
    }
}
