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
        match probe_program(self, harness, &program, Arc::new(AtomicBool::new(false))) {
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

pub(super) fn probe_program(
    engine: &Engine,
    harness: Harness,
    program: &Path,
    cancelled: Arc<AtomicBool>,
) -> crate::EngineResult<HarnessReadiness> {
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
        &engine.inner.store.root,
        cancelled,
    )?;
    let deadline = Some(Instant::now() + Duration::from_secs(20));
    match harness {
        Harness::Codex => codex_account(&mut wire),
        Harness::Copilot | Harness::Antigravity => {
            protocol::acp_init(&mut wire)?;
            Ok(HarnessReadiness::ProtocolReady)
        }
        Harness::ClaudeCode => {
            // Claude prints formatted JSON over multiple lines; Wire's live event
            // decoder accepts any single JSON value including a multiline object.
            wire.close_input();
            let status = wire.next(deadline)?;
            // auth status is a one-shot command that can retire a rejected
            // credential after printing its initial JSON. Let it finish.
            loop {
                match wire.next(deadline) {
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
                    Err(e) => return Err(e),
                    Ok(_) => continue,
                }
            }
            match status["loggedIn"].as_bool() {
                Some(true) => engine.claude_login_status(program, &status),
                Some(false) => {
                    *crate::lock(&engine.inner.claude_login) = None;
                    Ok(HarnessReadiness::SignInNeeded)
                }
                None => Err(crate::EngineError::failure(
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
                        Err(crate::EngineError::failure("Pi could not read its state."))
                    };
                }
            }
        }
    }
}

pub(super) fn codex_account(wire: &mut Wire) -> crate::EngineResult<HarnessReadiness> {
    protocol::codex_init(wire)?;
    let account = wire.call("account/read", json!({"refreshToken":false}))?;
    Ok(if account.get("account").is_some_and(|a| !a.is_null()) {
        HarnessReadiness::Connected
    } else if account["requiresOpenaiAuth"] == true {
        HarnessReadiness::SignInNeeded
    } else {
        HarnessReadiness::ProtocolReady
    })
}
