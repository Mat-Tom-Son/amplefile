//! Give a 0.4.1 shell shim a prompt, headless answer after package replacement.
//! The Rust CLI owns act admission. Requests in the old broker never dispatch here.
use serde_json::{Value, json};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::Path,
};
use uuid::{Uuid, Variant};

const SWITCH: &str = "--amplefile-cli-request";

pub(super) fn request(args: &[OsString]) -> Option<io::Result<Uuid>> {
    let mut id = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let candidate = if arg == SWITCH {
            args.next().and_then(|arg| arg.to_str()).unwrap_or("")
        } else if let Some(value) = arg
            .to_str()
            .and_then(|arg| arg.strip_prefix("--amplefile-cli-request="))
        {
            value
        } else {
            continue;
        };
        let candidate = candidate.trim();
        let valid = Uuid::parse_str(candidate).ok().filter(|uuid| {
            uuid.get_variant() == Variant::RFC4122
                && (1..=8).contains(&uuid.get_version_num())
                && uuid
                    .hyphenated()
                    .to_string()
                    .eq_ignore_ascii_case(candidate)
        });
        if id.is_some() || valid.is_none() {
            return Some(Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "The CLI launch must carry one request UUID.",
            )));
        }
        id = valid;
    }
    id.map(Ok)
}

fn private_directory(path: &Path) -> io::Result<()> {
    let info = fs::symlink_metadata(path)?;
    if !info.is_dir() || info.uid() != nix::unistd::geteuid().as_raw() || info.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "The CLI broker directory is not private.",
        ));
    }
    Ok(())
}

pub(super) fn refuse(state: &Path, id: Uuid) -> io::Result<()> {
    let broker = state.join("cli");
    let requests = broker.join("requests");
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&broker)?;
    private_directory(&broker)?;
    let name = format!("{id}.json");
    let json_output =
        match private_directory(&requests).and_then(|()| request_wants_json(&requests, &name)) {
            Ok(json) => json,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };
    let message = format!(
        "AmpleFile was upgraded. Add the command again in Settings → Command Line, or run '{} help'.",
        amplefile_core::identity::CLI_COMMAND
    );
    let result = json!({"ok": false, "error": {"code": "unavailable", "message": message}});
    let stderr = if json_output {
        format!("{result}\n")
    } else {
        format!("{message}\n")
    };
    let response = json!({
        "protocolVersion": 1, "id": id.to_string(), "exitCode": 6,
        "stdout": "", "stderr": stderr, "result": result,
        "completedAt": chrono::Utc::now().to_rfc3339(),
    });
    let responses = broker.join("responses");
    match fs::DirBuilder::new().mode(0o700).create(&responses) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    private_directory(&responses)?;
    let mut output = tempfile::NamedTempFile::new_in(&responses)?;
    serde_json::to_writer(&mut output, &response)?;
    output.write_all(b"\n")?;
    match output.persist_noclobber(responses.join(OsStr::new(&name))) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.error),
    }
}

fn request_wants_json(requests: &Path, name: &str) -> io::Result<bool> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(requests.join(name))?;
    let info = file.metadata()?;
    if !info.is_file() || info.uid() != nix::unistd::geteuid().as_raw() || info.mode() & 0o077 != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "The CLI request is not private.",
        ));
    }
    // Old requests can carry very large payloads. Read a short prefix solely
    // to detect the JSON preference. The checked UUID names the response.
    let mut prefix = Vec::new();
    Read::by_ref(&mut file)
        .take(128 * 1024)
        .read_to_end(&mut prefix)?;
    Ok(
        serde_json::from_slice::<Value>(&prefix).is_ok_and(|request| {
            request["argv"]
                .as_array()
                .is_some_and(|args| args.iter().any(|arg| arg == "--json"))
        }),
    )
}
