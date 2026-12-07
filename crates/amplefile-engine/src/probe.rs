//! Probes never start a model turn. An executable or a successful handshake
//! is weaker evidence than a provider explicitly reporting its signed-in state.
use crate::{Engine, Harness, process::Wire, protocol};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    ffi::OsString,
    io,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum HarnessReadiness {
    NotInstalled,
    Unavailable,
    Connected,
    SignInNeeded,
    ProtocolReady,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessStatus {
    pub harness: Harness,
    pub readiness: HarnessReadiness,
    pub detail: Option<String>,
}

impl Engine {
    pub fn probe(&self, harness: Harness) -> HarnessStatus {
        let program = self.executable(harness);
        let Some(program) = program else {
            return HarnessStatus {
                harness,
                readiness: HarnessReadiness::NotInstalled,
                detail: None,
            };
        };
        let working_dir = &self.inner.store.root;
        match probe(self, harness, &program, working_dir) {
            Ok(readiness) => HarnessStatus {
                harness,
                readiness,
                detail: None,
            },
            Err(e) => HarnessStatus {
                harness,
                readiness: HarnessReadiness::Unavailable,
                detail: Some(e.to_string()),
            },
        }
    }
}
fn probe(
    engine: &Engine,
    harness: Harness,
    program: &Path,
    work: &Path,
) -> io::Result<HarnessReadiness> {
    let args: &[&str] = match harness {
        Harness::Codex => &["app-server", "--listen", "stdio://"],
        Harness::ClaudeCode => &["auth", "status", "--json"],
        Harness::Copilot => &["--acp", "--stdio"],
        Harness::Antigravity if program.file_name().is_some_and(|n| n == "antigravity-acp") => &[],
        Harness::Antigravity => &["acp"],
        Harness::Pi => &[
            "--mode",
            "rpc",
            "--no-session",
            "--no-extensions",
            "--no-skills",
            "--no-prompt-templates",
        ],
    };
    let arguments = if harness == Harness::Antigravity {
        crate::setup::auth::antigravity_args(&engine.inner.store.base, program)
    } else {
        args.iter().map(OsString::from).collect::<Vec<_>>()
    };
    let mut wire = Wire::launch_command(
        engine.external_command(harness, program)?,
        &arguments,
        work,
        Arc::new(AtomicBool::new(false)),
    )?;
    let deadline = Some(Instant::now() + Duration::from_secs(20));
    match harness {
        Harness::Codex => {
            protocol::codex_init(&mut wire)?;
            let account = wire.call("account/read", json!({"refreshToken":false}))?;
            if account.get("account").is_some_and(|a| !a.is_null()) {
                Ok(HarnessReadiness::Connected)
            } else if account["requiresOpenaiAuth"] == true {
                Ok(HarnessReadiness::SignInNeeded)
            } else {
                Ok(HarnessReadiness::ProtocolReady)
            }
        }
        Harness::Copilot | Harness::Antigravity => {
            protocol::acp_init(&mut wire)?;
            Ok(HarnessReadiness::ProtocolReady)
        }
        Harness::ClaudeCode => {
            // Claude prints formatted JSON over multiple lines; Wire's live event
            // decoder accepts any single JSON value including a multiline object.
            wire.close_input();
            let status = wire.next(deadline)?;
            match status["loggedIn"].as_bool() {
                Some(true) => Ok(HarnessReadiness::Connected),
                Some(false) => Ok(HarnessReadiness::SignInNeeded),
                None => Err(io::Error::other(
                    "Claude Code did not report a sign-in state.",
                )),
            }
        }
        Harness::Pi => {
            wire.send(json!({"id":"probe","type":"get_state"}))?;
            loop {
                let state = wire.next(deadline)?;
                if state["type"] == "response" && state["id"] == "probe" {
                    return if state["success"] == true {
                        Ok(HarnessReadiness::ProtocolReady)
                    } else {
                        Err(io::Error::other("Pi could not read its state."))
                    };
                }
            }
        }
    }
}
