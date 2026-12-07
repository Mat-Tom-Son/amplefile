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
    writeln!(
        f,
        "#!/bin/sh\n/bin/rm -f -- \"$0\"\n/bin/rmdir -- \"${{0%/*}}\"\ncd \"$HOME\" || exit 1\nexport PATH={}",
        quote(&engine.runtime_path()?.to_string_lossy())
    )?;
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
