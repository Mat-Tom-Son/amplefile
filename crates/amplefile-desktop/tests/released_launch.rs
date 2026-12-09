#![cfg(target_os = "linux")]

use serde_json::{Value, json};
use std::{
    fs::{self, DirBuilder, OpenOptions},
    io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    process::Command,
};

#[test]
fn a_missing_broker_still_gets_a_private_response() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let state = fixture.path().join("profile");
    let id = uuid::Uuid::new_v4().to_string();
    let result = Command::new(env!("CARGO_BIN_EXE_amplefile-desktop"))
        .env_clear()
        .env("HOME", fixture.path())
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
        .args(["--amplefile-cli-request", &id])
        .output()?;
    assert!(result.status.success(), "{:?}", result.stderr);
    let broker = state.join("cli");
    let response: Value = serde_json::from_slice(&fs::read(
        broker.join("responses").join(format!("{id}.json")),
    )?)?;
    assert_eq!(response["id"], id);
    assert_eq!(response["exitCode"], 6);
    assert_eq!(response["result"]["error"]["code"], "unavailable");
    assert!(!broker.join("requests").exists());
    assert!(!state.join("native-host").exists());
    Ok(())
}

#[test]
fn old_shell_shim_gets_a_headless_refusal_without_dispatch() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let profile = fixture.path().join("profile");
    let broker = profile.join("cli");
    let requests = broker.join("requests");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&requests)?;
    let id = uuid::Uuid::new_v4().to_string();
    let request = requests.join(format!("{id}.json"));
    serde_json::to_writer(
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&request)?,
        &json!({"protocolVersion": 3, "id": id, "argv": ["files", "delete", "--json"]}),
    )?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_amplefile-desktop"))
            .env_clear()
            .env("HOME", fixture.path())
            .env("XDG_CONFIG_HOME", fixture.path().join("config"))
            .env("XDG_DATA_HOME", fixture.path().join("data"))
            .env("XDG_CACHE_HOME", fixture.path().join("cache"))
            .env("AMPLEFILE_DESKTOP_STATE_DIR", &profile)
            .args(args)
            .output()
    };
    let output = run(&["--amplefile-cli-request", &id])?;
    assert!(output.status.success(), "{:?}", output.stderr);
    let response = broker.join("responses").join(format!("{id}.json"));
    let saved = fs::read(&response)?;
    let document: Value = serde_json::from_slice(&saved)?;
    assert_eq!(document["protocolVersion"], 1);
    assert_eq!(document["id"], id);
    assert_eq!(document["exitCode"], 6);
    let error: Value = serde_json::from_str(document["stderr"].as_str().expect("stderr string"))?;
    assert_eq!(error["error"]["code"], "unavailable");
    assert!(request.is_file());
    assert!(!profile.join("native-host").exists());
    assert!(!profile.join("native-window").exists());
    assert!(
        run(&[&format!("--amplefile-cli-request={id}")])?
            .status
            .success()
    );
    assert_eq!(fs::read(response)?, saved);
    assert!(
        !run(&["--amplefile-cli-request", "../outside"])?
            .status
            .success()
    );
    Ok(())
}
