//! Select the released Worker permission mode before submitting a user message.
//! Claude validates each mode against the active project and managed policies.
use crate::process::Wire;
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Restrictions {
    bypass_disabled: bool,
    auto_disabled: bool,
}

impl Restrictions {
    // The runtime loads project/local settings. Also honor restrictions from
    // the person's Claude home without enabling unrelated user hooks or plugins.
    fn from_home(home: &Path) -> Self {
        let mut limits = Self::default();
        for name in ["settings.json", "remote-settings.json"] {
            match read_settings(&home.join(name)) {
                Ok(Some(settings)) => {
                    limits.bypass_disabled |= settings
                        .pointer("/permissions/disableBypassPermissionsMode")
                        .is_some_and(|value| value == "disable");
                    limits.auto_disabled |= settings["disableAutoMode"] == "disable"
                        || settings
                            .pointer("/permissions/disableAutoMode")
                            .is_some_and(|value| value == "disable");
                }
                Ok(None) => {}
                // The release falls back to Auto if it cannot read the policy.
                Err(_) => limits.bypass_disabled = true,
            }
        }
        limits
    }
}

fn read_settings(path: &Path) -> crate::EngineResult<Option<Value>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    const LIMIT: u64 = 1024 * 1024;
    if !file.metadata()?.is_file() {
        return Err(crate::EngineError::failure("Invalid Claude settings file."));
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(crate::EngineError::failure("Claude settings exceed 1 MiB."));
    }
    let json = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
    serde_json_lenient::from_slice(json)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
        .map_err(Into::into)
}

impl Restrictions {
    pub(super) fn local() -> Self {
        let home = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude")
            });
        Self::from_home(&home)
    }

    pub(super) fn launch_args(&self, args: &mut Vec<OsString>) {
        args.extend(["--permission-mode".into(), "default".into()]);
        if !self.bypass_disabled {
            args.push("--allow-dangerously-skip-permissions".into());
        }
    }

    pub(super) fn select(&self, wire: &mut Wire) -> crate::EngineResult<&'static str> {
        if !self.bypass_disabled && select_if_available(wire, "bypassPermissions")? {
            return Ok("full-access");
        }
        if !self.auto_disabled && select_if_available(wire, "auto")? {
            return Ok("auto");
        }
        // Starting explicitly in default mode also covers a refusal of Auto
        // by Claude's current model or an enterprise policy.
        Ok("default")
    }
}

fn select_if_available(wire: &mut Wire, mode: &str) -> crate::EngineResult<bool> {
    let id = format!("amplefile-permission-{mode}");
    wire.send(json!({
        "type": "control_request",
        "request_id": id,
        "request": {
            "subtype": "set_permission_mode",
            "mode": mode
        }
    }))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let event = wire.next(Some(deadline))?;
        let response = &event["response"];
        if event["type"] == "control_request" {
            wire.decline_server_request(&event)?;
            continue;
        }
        if event["type"] == "control_response" && response["request_id"] == id {
            return match response["subtype"].as_str() {
                Some("success") => Ok(response["response"]["mode"]
                    .as_str()
                    .is_none_or(|actual| actual == mode)),
                Some("error") => Ok(false),
                _ => Err(crate::EngineError::failure(
                    "Claude returned an invalid permission response.",
                )),
            };
        }
    }
}
