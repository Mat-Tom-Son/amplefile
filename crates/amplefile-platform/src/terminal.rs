//! Open a terminal at a folder chosen in the file window.
use rustix::fs::{Mode, OFlags, fstat, openat};
use std::{
    io,
    os::fd::OwnedFd,
    path::{Component, Path},
    process::{Command, Stdio},
};

const CHOOSE_FOLDER: &str = "Choose a folder to open in a terminal.";
const FOLDER_CHANGED: &str = "That folder changed. Try opening it in a terminal again.";

fn pin(folder: &Path) -> crate::PlatformResult<OwnedFd> {
    let mut components = folder.components();
    if components.next() != Some(Component::RootDir) {
        return Err(crate::PlatformError::failure(CHOOSE_FOLDER));
    }
    let mut parent = crate::directory(Path::new("/"))?;
    for component in components {
        let Component::Normal(name) = component else {
            return Err(crate::PlatformError::failure(CHOOSE_FOLDER));
        };
        if name == ".amplefile" || name == ".pi" {
            return Err(crate::PlatformError::failure(CHOOSE_FOLDER));
        }
        #[cfg(target_os = "linux")]
        let access = OFlags::PATH;
        #[cfg(not(target_os = "linux"))]
        let access = OFlags::RDONLY;
        parent = openat(
            &parent,
            name,
            access | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
    }
    Ok(parent)
}

fn identity(fd: &OwnedFd) -> crate::PlatformResult<(u64, u64)> {
    let info = fstat(fd)?;
    Ok((info.st_dev as _, info.st_ino as _))
}

fn launch(
    folder: &Path,
    choice: impl FnOnce() -> io::Result<Command>,
) -> crate::PlatformResult<()> {
    let original = pin(folder).map_err(|_| io::Error::other(CHOOSE_FOLDER))?;
    let mut command = choice()?;
    if pin(folder).and_then(|fd| identity(&fd)).ok() != Some(identity(&original)?) {
        return Err(crate::PlatformError::failure(FOLDER_CHANGED));
    }
    let mut child = command
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            eprintln!("Open Terminal Here failed: {error}");
            #[cfg(target_os = "macos")]
            let message = "AmpleFile couldn’t open Terminal.";
            #[cfg(target_os = "linux")]
            let message = "AmpleFile couldn’t open a terminal.";
            io::Error::other(message)
        })?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn open(folder: &Path) -> crate::PlatformResult<()> {
    launch(folder, || {
        #[cfg(target_os = "linux")]
        {
            linux::select(
                folder,
                std::env::var_os("PATH").as_deref(),
                std::env::var_os("TERMINAL").as_deref(),
            )
            .map_err(Into::into)
        }
        #[cfg(target_os = "macos")]
        {
            let mut directory = folder.as_os_str().to_owned();
            directory.push("/");
            let mut command = Command::new("/usr/bin/open");
            command.args(["-b", "com.apple.Terminal"]).arg(directory);
            Ok(command)
        }
    })
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::linux_file_manager::open_with::launch_command;
    use std::{
        env,
        ffi::{OsStr, OsString},
        fs,
        io::Read,
        os::unix::ffi::OsStrExt,
        path::PathBuf,
        time::{Duration, Instant},
    };

    const TERMINALS: &[&str] = &[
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

    fn executable(name: &OsStr, search: &[PathBuf]) -> Option<PathBuf> {
        let candidate = Path::new(name);
        let usable = |path: &Path| {
            rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
                && fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
        };
        if candidate.is_absolute() {
            usable(candidate).then(|| candidate.to_owned())
        } else if name.as_bytes().contains(&b'/') {
            None
        } else {
            search
                .iter()
                .map(|dir| dir.join(candidate))
                .find(|path| usable(path))
        }
    }

    fn has_default(path: &Path) -> bool {
        let Ok(mut child) = launch_command(path)
            .arg("--print-id")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return false;
                    }
                    let Some(stdout) = child.stdout.take() else {
                        return false;
                    };
                    if rustix::fs::fcntl_setfl(&stdout, OFlags::NONBLOCK).is_err() {
                        return false;
                    }
                    let mut output = Vec::new();
                    let result = stdout.take(16_385).read_to_end(&mut output);
                    return result.is_ok()
                        && output.len() <= 16_384
                        && output.iter().any(|byte| !byte.is_ascii_whitespace());
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }

    pub(super) fn select(
        folder: &Path,
        path: Option<&OsStr>,
        terminal: Option<&OsStr>,
    ) -> crate::PlatformResult<Command> {
        let search =
            env::split_paths(path.unwrap_or_else(|| OsStr::new("/usr/local/bin:/usr/bin:/bin")))
                .filter(|dir| dir.is_absolute())
                .collect::<Vec<_>>();
        if let Some(program) =
            executable(OsStr::new("xdg-terminal-exec"), &search).filter(|p| has_default(p))
        {
            let mut command = launch_command(&program);
            command.arg(directory_flag("--dir=", folder));
            return Ok(command);
        }
        let explicit = terminal.and_then(|value| configured(value, &search));
        let (program, args) = explicit
            .or_else(|| {
                TERMINALS
                    .iter()
                    .find_map(|name| executable(OsStr::new(name), &search))
                    .map(|program| (program, Vec::new()))
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "AmpleFile couldn’t find an installed terminal.",
                )
            })?;
        let mut command = launch_command(&program);
        match program.file_name().and_then(OsStr::to_str) {
            Some("kitty") => {
                command.arg("--directory").arg(folder);
            }
            Some("konsole") => {
                command.arg("--workdir").arg(folder);
            }
            Some("alacritty") => {
                command.arg("--working-directory").arg(folder);
            }
            Some(
                "gnome-terminal" | "ghostty" | "foot" | "kgx" | "xfce4-terminal" | "mate-terminal",
            ) => {
                command.arg(directory_flag("--working-directory=", folder));
            }
            _ => {}
        }
        command.args(args);
        Ok(command)
    }

    fn directory_flag(prefix: &str, folder: &Path) -> OsString {
        let mut arg = OsString::from(prefix);
        arg.push(folder);
        arg
    }

    fn configured(value: &OsStr, search: &[PathBuf]) -> Option<(PathBuf, Vec<String>)> {
        let setting = value.to_str()?.trim();
        if setting.is_empty() || setting.contains(['\0', '\r', '\n']) {
            return None;
        }
        if let Some(program) = executable(OsStr::new(setting), search) {
            return Some((program, Vec::new()));
        }
        let args = words(setting)?;
        let (name, args) = args.split_first()?;
        executable(OsStr::new(name), search).map(|program| (program, args.to_vec()))
    }

    // The launcher receives argv directly. Quotes and escapes group arguments
    // but never trigger shell expansion.
    fn words(input: &str) -> Option<Vec<String>> {
        let mut input = input.chars().peekable();
        let mut words = Vec::new();
        let mut word = None::<String>;
        while let Some(ch) = input.next() {
            if matches!(ch, ' ' | '\t') {
                words.extend(word.take());
                continue;
            }
            let word = word.get_or_insert_with(String::new);
            match ch {
                '\'' | '"' => loop {
                    let next = input.next()?;
                    if next == ch {
                        break;
                    }
                    if ch == '"'
                        && next == '\\'
                        && input
                            .peek()
                            .is_some_and(|c| matches!(c, '"' | '\\' | '$' | '`'))
                    {
                        word.push(input.next()?);
                    } else {
                        word.push(next);
                    }
                },
                '\\' => word.push(input.next().unwrap_or(ch)),
                _ => word.push(ch),
            }
        }
        words.extend(word);
        Some(words)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{ffi::OsStr, fs};
    use std::{
        thread,
        time::{Duration, Instant},
    };

    /// Write an executable fixture without this process ever holding a writable
    /// handle on it. A test thread that forks while such a handle is open passes
    /// it to the child until exec, and launching the fixture then fails with
    /// "text file busy". `install` writes and closes the file in its own process.
    fn script(path: &Path, text: &str) -> crate::PlatformResult<()> {
        let source = path.with_extension("source");
        fs::write(&source, text)?;
        let status = std::process::Command::new("install")
            .args(["-m", "0700"])
            .arg(&source)
            .arg(path)
            .status()?;
        fs::remove_file(&source)?;
        if status.success() {
            Ok(())
        } else {
            Err(crate::PlatformError::failure(format!(
                "install failed for {}",
                path.display()
            )))
        }
    }

    #[test]
    fn configured_terminal_receives_literal_arguments_in_the_selected_folder() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("Folder with spaces");
        fs::create_dir(&folder)?;
        script(
            &temp.path().join("wezterm"),
            "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\" > .terminal-pending\nmv .terminal-pending launched\n",
        )?;
        launch(&folder, || {
            linux::select(
                &folder,
                Some(temp.path().as_os_str()),
                Some(OsStr::new("wezterm start --class 'literal $(false)' \"\"")),
            )
            .map_err(Into::into)
        })?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while !folder.join("launched").is_file() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(
            fs::read_to_string(folder.join("launched"))?,
            format!("{}\nstart\n--class\nliteral $(false)\n\n", folder.display())
        );
        Ok(())
    }

    #[test]
    fn desktop_terminal_precedes_terminal_override_only_with_a_default() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("Working Folder");
        fs::create_dir(&folder)?;
        let launcher = temp.path().join("xdg-terminal-exec");
        let explicit = temp.path().join("Terminal With Spaces");
        script(&explicit, "#!/bin/sh\nexit 0\n")?;
        let terminal = Some(explicit.as_os_str());
        let path = Some(temp.path().as_os_str());
        script(
            &launcher,
            "#!/bin/sh\n[ \"$1\" = --print-id ] && printf 'fixture.desktop\\n'\n",
        )?;
        let selected = linux::select(&folder, path, terminal)?;
        assert_eq!(selected.get_program(), launcher.as_os_str());
        let expected = format!("--dir={}", folder.display());
        assert_eq!(
            selected.get_args().collect::<Vec<_>>(),
            [OsStr::new(&expected)]
        );

        script(&launcher, "#!/bin/sh\nprintf '  \\n'\n")?;
        let selected = linux::select(&folder, path, terminal)?;
        assert_eq!(selected.get_program(), explicit.as_os_str());
        assert_eq!(selected.get_args().len(), 0);
        Ok(())
    }

    #[test]
    fn launch_refuses_replaced_and_reserved_folders_and_reports_spawn_failures() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("Selected");
        fs::create_dir(&folder)?;
        let error = launch(&folder, || {
            fs::rename(&folder, temp.path().join("Moved"))?;
            fs::create_dir(&folder)?;
            Ok(Command::new(temp.path().join("missing-terminal")))
        })
        .unwrap_err();
        assert_eq!(error.to_string(), FOLDER_CHANGED);
        let error = launch(&folder, || {
            Ok(Command::new(temp.path().join("missing-terminal")))
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "AmpleFile couldn’t open a terminal.");
        let metadata = folder.join(".amplefile");
        fs::create_dir(&metadata)?;
        let error = launch(&metadata, || {
            panic!("A reserved folder reached terminal selection.")
        })
        .unwrap_err();
        assert_eq!(error.to_string(), CHOOSE_FOLDER);
        Ok(())
    }
}
