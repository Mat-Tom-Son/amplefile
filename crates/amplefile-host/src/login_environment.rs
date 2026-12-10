//! Import shell setup into the Engine's child environment once per desktop.
use std::{
    collections::{BTreeMap, HashSet},
    env,
    ffi::{OsStr, OsString},
    io::{self, Read},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        io::AsRawFd,
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

type Environment = BTreeMap<OsString, OsString>;
const MARKER_ENV: &str = "AMPLEFILE_RESOLVING_LOGIN_SHELL";
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub(super) fn apply(command: &mut Command) {
    static SHELL: OnceLock<Environment> = OnceLock::new();
    command.envs(SHELL.get_or_init(|| {
        if env::var("TERM").is_ok_and(|term| !term.trim().is_empty())
            || env::var("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV").as_deref() == Ok("1")
            || env::var(MARKER_ENV).as_deref() == Ok("1")
        {
            return Environment::new();
        }
        let shell = env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute() && path.is_file())
            .unwrap_or_else(|| {
                PathBuf::from(if cfg!(target_os = "macos") {
                    "/bin/zsh"
                } else {
                    "/bin/bash"
                })
            });
        probe(&shell, PROBE_TIMEOUT)
            .map(|shell_env| merge(shell_env, &env::vars_os().collect()))
            .unwrap_or_else(|error| {
                eprintln!("Could not read the AmpleFile login shell environment: {error}");
                Environment::new()
            })
    }));
}

fn probe(shell: &Path, timeout: Duration) -> crate::HostResult<Environment> {
    let marker = format!("AmpleFileShell-{}", uuid::Uuid::new_v4());
    let script = format!("printf '%s' '{marker}'; /usr/bin/env -0; printf '%s' '{marker}'");
    let flags = match shell.file_name().and_then(OsStr::to_str) {
        Some("csh" | "tcsh") => "-ic",
        _ => "-ilc",
    };
    let mut child = Command::new(shell)
        .args([flags, &script])
        .env(MARKER_ENV, "1")
        .env("DISABLE_AUTO_UPDATE", "true")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let output = (|| {
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Missing shell output"))?;
        // The desktop must remain usable even if a shell startup file prompts or hangs.
        // SAFETY: stdout is an open descriptor owned by this child capture.
        if unsafe { libc::fcntl(stdout.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let deadline = Instant::now() + timeout;
        let mut output = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "The login shell did not answer within 10 seconds.",
                ));
            }
            match stdout.read(&mut buffer) {
                Ok(0) if child.try_wait()?.is_some() => return Ok(output),
                Ok(0) => thread::sleep(Duration::from_millis(15)),
                Ok(n) if output.len() + n <= MAX_OUTPUT => output.extend_from_slice(&buffer[..n]),
                Ok(_) => {
                    return Err(io::Error::other(
                        "The login shell produced too much output.",
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15))
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    })();
    if output.is_err() {
        // The shell may have spawned children that inherited its stdout.
        // SAFETY: the unreaped child owns the shell process group created at spawn.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
        let _ = child.wait();
    }
    parse(&output?, marker.as_bytes())
        .ok_or_else(|| io::Error::other("The login shell did not report its environment."))
        .map_err(Into::into)
}

fn parse(output: &[u8], marker: &[u8]) -> Option<Environment> {
    let start = output
        .windows(marker.len())
        .position(|bytes| bytes == marker)?
        + marker.len();
    let end = output
        .windows(marker.len())
        .rposition(|bytes| bytes == marker)?;
    let span = output.get(start..end)?;
    Some(
        span.split(|&byte| byte == 0)
            .filter_map(|entry| {
                let separator = entry.iter().position(|&byte| byte == b'=')?;
                let (key, value) = entry.split_at(separator);
                let (first, rest) = key.split_first()?;
                if !(*first == b'_' || first.is_ascii_alphabetic())
                    || rest
                        .iter()
                        .any(|byte| !(*byte == b'_' || byte.is_ascii_alphanumeric()))
                {
                    return None;
                }
                Some((
                    OsStr::from_bytes(key).to_owned(),
                    OsString::from_vec(value[1..].to_vec()),
                ))
            })
            .collect(),
    )
}

fn merge(mut shell: Environment, process: &Environment) -> Environment {
    let shell_path = shell.remove(OsStr::new("PATH")).unwrap_or_default();
    shell.retain(|key, _| {
        let key = key.to_string_lossy();
        let probe_local = matches!(
            key.as_ref(),
            "_" | "SHLVL"
                | "PWD"
                | "OLDPWD"
                | "HOME"
                | "USER"
                | "LOGNAME"
                | "TMPDIR"
                | "TERM"
                | "TERM_PROGRAM"
                | "TERM_PROGRAM_VERSION"
                | "TERM_SESSION_ID"
                | "COLUMNS"
                | "LINES"
                | "NODE_OPTIONS"
                | "NODE_CHANNEL_FD"
                | "DISABLE_AUTO_UPDATE"
                | "DISPLAY"
                | "WAYLAND_DISPLAY"
        );
        let session = ["AMPLEFILE_", "XDG_", "DBUS_"]
            .iter()
            .any(|prefix| key.starts_with(prefix));
        let explicit = [
            "PI_",
            "ELECTRON_",
            "__CF",
            "XPC_",
            "MallocNanoZone",
            "OSLogRateLimit",
        ]
        .iter()
        .any(|prefix| key.starts_with(prefix))
            && process.contains_key(OsStr::new(key.as_ref()));
        !(probe_local || session || explicit)
    });
    let process_path = process
        .get(OsStr::new("PATH"))
        .map_or(OsStr::new(""), OsString::as_os_str);
    let mut seen = HashSet::new();
    let paths = env::split_paths(&shell_path)
        .chain(env::split_paths(process_path))
        .filter(|path| !path.as_os_str().is_empty() && seen.insert(path.clone()));
    if let Ok(path) = env::join_paths(paths)
        && !path.is_empty()
    {
        shell.insert("PATH".into(), path);
    }
    shell
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn shell_probe_imports_tools_and_keeps_explicit_profile_and_fallback_path() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let tool_dir = fixture.path().join("shell tools");
        std::fs::create_dir(&tool_dir)?;
        let tool = tool_dir.join("fixture-coding-tool");
        std::fs::write(&tool, "#!/bin/sh\nprintf '%s' \"$PROFILE_TEXT\"\n")?;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700))?;

        let shell = fixture.path().join("fixture-shell");
        std::fs::write(
            &shell,
            "#!/bin/sh\n[ \"$1\" = -ilc ] || exit 2\n[ \"$DISABLE_AUTO_UPDATE\" = true ] || exit 3\nprintf 'profile startup message\\n'\nexport PATH=\"$(dirname \"$0\")/shell tools:/bin\" PROFILE_TEXT='configured by the shell'\nexport AMPLEFILE_DESKTOP_STATE_DIR=/ignore-this\n/bin/sh -c \"$2\"\nprintf 'profile shutdown message\\n'\n",
        )?;
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o700))?;

        let process = Environment::from([
            ("PATH".into(), "/usr/bin:/bin".into()),
            (
                "AMPLEFILE_DESKTOP_STATE_DIR".into(),
                "/private-profile".into(),
            ),
        ]);
        let overrides = merge(probe(&shell, PROBE_TIMEOUT)?, &process);
        assert_eq!(
            env::split_paths(&overrides[OsStr::new("PATH")]).collect::<Vec<_>>(),
            [tool_dir, "/bin".into(), "/usr/bin".into()]
        );
        assert!(!overrides.contains_key(OsStr::new("AMPLEFILE_DESKTOP_STATE_DIR")));
        let output = Command::new("fixture-coding-tool")
            .envs(overrides)
            .output()?;
        assert!(output.status.success());
        assert_eq!(output.stdout, b"configured by the shell");
        Ok(())
    }

    #[test]
    fn times_out_and_reaps_a_stalled_login_shell() -> io::Result<()> {
        let fixture = tempfile::tempdir()?;
        let shell = fixture.path().join("fixture-shell");
        std::fs::write(&shell, "#!/bin/sh\nsleep 30 &\nwait\n")?;
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o700))?;
        let start = Instant::now();
        let error = probe(&shell, Duration::from_millis(100)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(3));
        Ok(())
    }
}
