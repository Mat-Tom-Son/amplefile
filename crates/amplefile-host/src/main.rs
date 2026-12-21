use std::{env, path::PathBuf, process::ExitCode};

#[cfg(target_os = "macos")]
fn reset_inherited_signal_mask() -> std::io::Result<()> {
    // The desktop can launch the Engine from a libdispatch worker. Its mask
    // survives exec and would block SIGTERM here and SIGCHLD in harnesses.
    // Start with a normal mask before any Engine threads inherit it.
    let mut empty: libc::sigset_t = 0;
    // SAFETY: both calls use a live local signal set and only affect this thread.
    let error = unsafe {
        libc::sigemptyset(&mut empty);
        libc::pthread_sigmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut())
    };
    if error == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(error))
    }
}

fn main() -> ExitCode {
    #[cfg(target_os = "macos")]
    if let Err(error) = reset_inherited_signal_mask() {
        eprintln!("AmpleFile Engine could not reset its signal mask: {error}");
        return ExitCode::FAILURE;
    }
    let mut args = env::args_os().skip(1);
    let flag = args.next();
    #[cfg(target_os = "macos")]
    if flag.as_deref() == Some(std::ffi::OsStr::new("--verify-mac-archive")) && args.len() == 2 {
        let file = PathBuf::from(args.next().unwrap());
        let minimum = args.next().unwrap();
        return match amplefile_platform::mac_update::verify_packaged_archive(
            &file,
            &minimum.to_string_lossy(),
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("The Mac updater cannot read this archive: {error}");
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(target_os = "macos")]
    if flag.as_deref() == Some(std::ffi::OsStr::new("--verify-mac-package")) && args.len() == 0 {
        return match amplefile_engine::verify_mac_installation() {
            Ok(()) => {
                use amplefile_core::identity;
                println!(
                    "{}",
                    serde_json::json!({
                        "appId": identity::APP_ID, "profile": identity::PROFILE,
                        "command": identity::CLI_COMMAND, "version": identity::VERSION,
                        "channel": identity::MAC_BUILD, "team": identity::MAC_TEAM_ID,
                    })
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Mac package check failed: {error}");
                ExitCode::FAILURE
            }
        };
    }
    #[cfg(target_os = "linux")]
    if flag.as_deref() == Some(std::ffi::OsStr::new("--linux-computer-helper")) && args.len() == 0 {
        return match amplefile_engine::run_linux_helper() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("AmpleFile Linux Computer Control helper: {error}");
                ExitCode::FAILURE
            }
        };
    }

    if flag.as_deref() == Some(std::ffi::OsStr::new("--harness-tools")) && args.len() == 0 {
        return match amplefile_engine::serve_harness_tools_with(
            |root, token, task, id, name, args| {
                amplefile_host::HostClient::for_harness(root, token)?
                    .harness_tool(task, id, name.to_owned(), args.clone())
                    .map_err(std::io::Error::from)
            },
        ) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("AmpleFile harness tools: {err}");
                ExitCode::FAILURE
            }
        };
    }
    let (Some(flag), Some(root), None) = (flag, args.next(), args.next()) else {
        eprintln!("Usage: amplefile-engine --state-root PATH");
        return ExitCode::FAILURE;
    };
    let root = PathBuf::from(root);
    let result = if flag == "--desktop-state-root" {
        amplefile_host::serve_process(&root, true)
    } else if flag == "--state-root" {
        amplefile_host::serve_process(&root, false)
    } else {
        return ExitCode::FAILURE;
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("AmpleFile Engine: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn engine_and_worker_threads_can_receive_child_exit_and_termination() {
    // Use a disposable thread so the test runner keeps its own signal mask.
    std::thread::spawn(|| {
        let mut blocked = 0;
        // SAFETY: the set is initialized locally and used only on this thread.
        unsafe {
            libc::sigemptyset(&mut blocked);
            libc::sigaddset(&mut blocked, libc::SIGCHLD);
            libc::sigaddset(&mut blocked, libc::SIGTERM);
            assert_eq!(
                libc::pthread_sigmask(libc::SIG_BLOCK, &blocked, std::ptr::null_mut()),
                0
            );
        }
        reset_inherited_signal_mask().unwrap();
        std::thread::spawn(|| {
            let mut mask = 0;
            // SAFETY: a null input set queries the current mask into local storage.
            unsafe {
                assert_eq!(
                    libc::pthread_sigmask(libc::SIG_SETMASK, std::ptr::null(), &mut mask),
                    0
                );
                assert_eq!(libc::sigismember(&mask, libc::SIGCHLD), 0);
                assert_eq!(libc::sigismember(&mask, libc::SIGTERM), 0);
            }
        })
        .join()
        .unwrap();
    })
    .join()
    .unwrap();
}
