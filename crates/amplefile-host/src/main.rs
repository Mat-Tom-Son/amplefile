use std::{env, path::PathBuf, process::ExitCode};
fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let flag = args.next();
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
                amplefile_host::HostClient::for_harness(root, token)?.harness_tool(
                    task,
                    id,
                    name.to_owned(),
                    args.clone(),
                )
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
