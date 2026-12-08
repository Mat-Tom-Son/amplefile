use super::SetupAction;
use crate::{Engine, Harness, invalid};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}
fn command(
    h: Harness,
    action: SetupAction,
    installed: impl FnOnce() -> Option<PathBuf>,
) -> io::Result<String> {
    if (h, action) == (Harness::ClaudeCode, SetupAction::Install) {
        return Ok("curl -fsSL https://claude.ai/install.sh | bash".into());
    }
    let program = installed().ok_or_else(|| invalid("This AI agent app is not installed."))?;
    let cmd = quote(
        program
            .to_str()
            .ok_or_else(|| invalid("Invalid executable path."))?,
    );
    match (h, action) {
        (Harness::ClaudeCode, SetupAction::Update) => Ok(format!("{cmd} update")),
        (Harness::Copilot, SetupAction::SignIn) => Ok(format!("{cmd} login")),
        (Harness::ClaudeCode | Harness::Pi, SetupAction::SignIn) => Ok(cmd),
        _ => Err(invalid("Unsupported terminal setup action.")),
    }
}

impl Engine {
    pub fn terminal_setup_command(&self, h: Harness, action: SetupAction) -> io::Result<String> {
        let run = command(h, action, || self.executable(h))?;
        let path = self.runtime_path()?;
        let command = if (h, action) == (Harness::ClaudeCode, SetupAction::Install) {
            format!("exec /bin/sh -c {}", quote(&run))
        } else {
            format!("exec {run}")
        };
        Ok(format!(
            "cd \"$HOME\" && export PATH={} && {command}",
            quote(&path.to_string_lossy())
        ))
    }
}

fn write_script(script: &Path, invocation: &str) -> io::Result<()> {
    let mut file = fs::File::create_new(script)?;
    writeln!(
        file,
        "#!/bin/sh\n/bin/rm -f -- \"$0\"\n/bin/rmdir -- \"${{0%/*}}\""
    )?;
    writeln!(file, "{invocation}")?;
    file.sync_all()?;
    fs::set_permissions(script, fs::Permissions::from_mode(0o700))
}

pub(super) fn launch(engine: &Engine, h: Harness, action: SetupAction) -> io::Result<()> {
    let invocation = engine.terminal_setup_command(h, action)?;
    let stage = tempfile::Builder::new()
        .prefix("amplefile-setup-")
        .tempdir()?;
    let script = stage.path().join(format!("{}.command", h.label()));
    write_script(&script, &invocation)?;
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
    use std::collections::HashMap;

    #[test]
    fn the_copied_and_launched_commands_use_the_engine_executable_and_path() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let program = home.path().join("copilot's fixture");
        fs::write(
            &program,
            b"#!/bin/sh\nprintf '%s\\n' \"$1\" \"$PWD\" \"$PATH\"\n",
        )?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700))?;
        let engine = Engine::open_with_programs(
            &home.path().join("state"),
            HashMap::from([(Harness::Copilot, program)]),
        )?;
        let invocation = engine.terminal_setup_command(Harness::Copilot, SetupAction::SignIn)?;
        let stage = tempfile::tempdir_in(home.path())?;
        let script = stage.path().join("Copilot.command");
        write_script(&script, &invocation)?;
        let mut outputs = Vec::new();
        for args in [
            vec![std::ffi::OsStr::new("-c"), invocation.as_ref()],
            vec![script.as_os_str()],
        ] {
            let output = Command::new("/bin/sh")
                .args(args)
                .env("HOME", home.path())
                .output()?;
            assert!(output.status.success(), "{:?}", output.stderr);
            outputs.push(String::from_utf8(output.stdout).unwrap());
        }
        assert_eq!(outputs[0], outputs[1]);
        assert_eq!(
            outputs[0],
            format!(
                "login\\n{}\\n{}\\n",
                home.path().display(),
                engine.runtime_path()?.to_string_lossy()
            )
            .replace("\\n", "\n")
        );
        assert!(!script.exists());
        Ok(())
    }
}
