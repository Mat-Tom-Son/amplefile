//! Run only inside the accessibility driver's private HOME and session bus.
use amplefile_host::{ComputerControlAction, HostClient};
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use zbus::blocking::Connection;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) fn unlock(base: &Path) -> Result<()> {
    if std::env::var_os("HOME").as_deref() != Some(base.join("home").as_os_str())
        || std::env::var_os("XDG_DATA_HOME").as_deref() != Some(base.join("data").as_os_str())
    {
        return Err("The provider probe requires its disposable HOME and data directory.".into());
    }
    let mut child = Command::new("gnome-keyring-daemon")
        .args(["--unlock", "--components=secrets"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("Missing keyring input")?
        .write_all(b"disposable-settings-test")?;
    if !child.wait()?.success()
        || !Command::new("gnome-keyring-daemon")
            .args(["--start", "--components=secrets"])
            .stdout(Stdio::null())
            .status()?
            .success()
    {
        return Err("Disposable provider keyring failed to start.".into());
    }
    Ok(())
}

fn until(check: impl Fn() -> Result<bool>, message: &str) -> Result<()> {
    let end = Instant::now() + Duration::from_secs(18);
    loop {
        if check()? {
            return Ok(());
        }
        if Instant::now() > end {
            return Err(message.to_owned().into());
        }
        thread::sleep(Duration::from_millis(80));
    }
}
pub(super) fn install_agent_fixture(base: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tools = base.join("home/.local/bin");
    fs::create_dir_all(&tools)?;
    let program = tools.join("claude");
    fs::write(
        &program,
        r#"#!/bin/sh
case "$1" in
  --version) echo '2.0.0' ;;
  auth) if test -f "$HOME/signed-in"; then echo '{"loggedIn":true}'; else echo '{"loggedIn":false}'; fi ;;
  *) read -r request
     echo '{"type":"control_response","response":{"request_id":"models","subtype":"success","response":{"models":[{"value":"fixture","displayName":"Fixture Model"}]}}}' ;;
esac
"#,
    )?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

// A local protocol peer can change sign-in state while the external sign-in window
// has focus, without using a person's vendor account or making a model request.
fn external_sign_in(
    bus: &Connection,
    base: &Path,
    activate: &impl Fn(&Connection, &str) -> Result<()>,
) -> Result<()> {
    // Explicit person-initiated detection, followed by automatic recheck on return.
    activate(bus, "Check Again")?;
    super::atspi::wait_for(bus, "Sign In Claude Code")?;
    let focus = |title: &str| -> Result<()> {
        if !Command::new("xdotool")
            .args([
                "search",
                "--onlyvisible",
                "--name",
                title,
                "windowfocus",
                "--sync",
            ])
            .stdout(Stdio::null())
            .status()?
            .success()
        {
            return Err(format!("Could not focus private window {title}.").into());
        }
        Ok(())
    };
    focus("^Accessibility folder")?;
    fs::write(base.join("home/signed-in"), b"fixture signed in")?;
    focus("^Settings")?;
    until(
        || {
            Ok(super::atspi::flat(bus).is_ok_and(|nodes| {
                nodes
                    .iter()
                    .any(|n| n.name.starts_with("Claude Code, Ready"))
            }))
        },
        "Settings did not detect the external sign-in on window activation.",
    )
    .map_err(|error| {
        let labels = super::atspi::flat(bus)
            .unwrap_or_default()
            .into_iter()
            .map(|n| n.name)
            .filter(|name| name.starts_with("Claude Code, "))
            .collect::<Vec<_>>();
        let current = |refresh| {
            HostClient::connect(&base.join("state"))
                .and_then(|host| host.model_catalog(refresh))
                .ok()
                .and_then(|list| {
                    list.into_iter()
                        .find(|row| row.status.harness == amplefile_engine::Harness::ClaudeCode)
                })
                .map(|row| (row.status.readiness, row.status.detail, row.models.len()))
        };
        format!(
            "{error} Visible {labels:?}, cached {:?}, refreshed {:?}.",
            current(false),
            current(true)
        )
    })?;
    Ok(())
}
pub(super) fn verify(
    bus: &Connection,
    base: &Path,
    activate: impl Fn(&Connection, &str) -> Result<()>,
) -> Result<()> {
    let run_action = activate;
    let activate = |bus: &Connection, label: &str| -> Result<()> {
        run_action(bus, label).map_err(|e| format!("Settings action ‘{label}’ failed: {e}").into())
    };
    let cli = HostClient::connect(&base.join("state"))?;
    let configured = || -> Result<bool> {
        let s = cli.image_settings()?;
        Ok(s["providers"].as_array().is_some_and(|ps| {
            ps.iter()
                .any(|p| p["id"] == "openai" && p["configured"] == true)
        }))
    };
    if configured()? {
        return Err("Fresh provider fixture inherited an image key.".into());
    }
    activate(bus, "AI Providers")?;
    super::atspi::wait_for(bus, "AI Agent Apps")?;
    super::atspi::wait_for(bus, "Image Providers")?;
    super::atspi::wait_for(bus, "OpenAI, Not Connected")?;
    activate(bus, "Add OpenAI API Key")?;
    super::atspi::wait_for(bus, "OpenAI API Key")?;
    let synthetic = "amplefile-synthetic-private-image-key";
    if !Command::new("xdotool")
        .args(["type", "--clearmodifiers", synthetic])
        .status()?
        .success()
    {
        return Err("Typing in the private API key field failed.".into());
    }
    activate(bus, "Show OpenAI API Key")?;
    activate(bus, "Hide OpenAI API Key")?;
    activate(bus, "AI Models")?;
    activate(bus, "AI Providers")?;
    super::atspi::wait_for(bus, "OpenAI API Key")?;
    activate(bus, "Save OpenAI API Key")?;
    until(
        &configured,
        "The Settings window did not save the provider key.",
    )?;
    activate(bus, "AI Models")?;
    activate(bus, "Image Model")?;
    activate(bus, "Image Model, GPT Image 2")?;
    let choice = base.join("state/image-model.json");
    until(
        || {
            Ok(fs::read(&choice)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .is_some_and(|v| {
                    v["version"] == 1
                        && v["model"]["provider"] == "openai"
                        && v["model"]["id"] == "gpt-image-2"
                }))
        },
        "The selected image model did not persist.",
    )?;
    if cli.image_settings()?.to_string().contains(synthetic) {
        return Err("A provider secret appeared in Settings metadata.".into());
    }
    activate(bus, "AI Providers")?;
    activate(bus, "Change OpenAI API Key")?;
    activate(bus, "Remove OpenAI API Key")?;
    until(
        || Ok(!configured()?),
        "Settings did not remove the provider key.",
    )?;
    external_sign_in(bus, base, &activate)?;
    activate(bus, "Computer Control")?;
    activate(bus, "Check Accessibility")?;
    until(
        || {
            Ok(
                cli.computer_control(ComputerControlAction::Status)?["facts"]["accessibility"]
                    == true,
            )
        },
        "The private X11 accessibility check did not complete.",
    )?;
    activate(bus, "Automations")?;
    activate(bus, "Limits")?;
    for expected in [false, true] {
        activate(bus, "Follow-up turns")?;
        until(
            || Ok(cli.continuation_settings()?["continuationsEnabled"] == expected),
            "The follow-up setting did not persist.",
        )?;
    }
    Ok(())
}
