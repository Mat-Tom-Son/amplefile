//! Claude can list local model options even when its OAuth refresh has failed.
//! Bind that vendor rejection to a single login and recheck it on every discovery.
use crate::{Engine, Harness, HarnessReadiness, lock};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fmt, fs, io, path::Path, sync::atomic::Ordering};

const EXPIRED: &str = "Failed to authenticate: OAuth session expired and could not be refreshed";

#[derive(Debug)]
struct Expired;
impl fmt::Display for Expired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(EXPIRED)
    }
}
impl std::error::Error for Expired {}

/// Only called for a failed terminal result. A successful reply or tool output
/// quoting the vendor message cannot change the account's readiness.
pub(super) fn terminal_error(result: &Value) -> Option<io::Error> {
    (result.as_str()?.trim() == EXPIRED)
        .then(|| io::Error::new(io::ErrorKind::PermissionDenied, Expired))
}

fn fingerprint(program: &Path, status: &Value) -> Option<String> {
    if status["authMethod"] != "claude.ai" || status["apiProvider"] != "firstParty" {
        return None;
    }
    // This is the expiration of the stored sign-in, independent of the shorter
    // lifetime of an access token. A renewed vendor login gets a new expiry.
    let expiry = status["loginExpiresAt"]
        .as_str()
        .filter(|s| !s.is_empty())?;
    let mut digest = Sha256::new();
    digest.update(program.as_os_str().as_encoded_bytes());
    for item in [
        status["configDirectory"].as_str(),
        status["orgId"].as_str(),
        status["email"].as_str(),
        Some(expiry),
    ] {
        digest.update([0u8]);
        digest.update(item.unwrap_or_default());
    }
    Some(format!("{:x}", digest.finalize()))
}

impl Engine {
    fn claude_rejection_file(&self) -> std::path::PathBuf {
        self.inner.store.root.join("claude-oauth-rejection")
    }

    pub(super) fn claude_login_status(
        &self,
        program: &Path,
        status: &Value,
    ) -> crate::EngineResult<HarnessReadiness> {
        let login = fingerprint(program, status);
        let mut observed = lock(&self.inner.claude_login);
        *observed = login.clone();
        let Some(login) = login else {
            return Ok(HarnessReadiness::Connected);
        };
        let grant_expired = status["loginExpiresAt"]
            .as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .is_some_and(|t| i128::from(t.timestamp_millis()) <= i128::from(crate::now()));
        let rejected = match fs::read_to_string(self.claude_rejection_file()) {
            Ok(value) => value == login,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(e.into()),
        };
        Ok(if rejected || grant_expired {
            HarnessReadiness::SignInNeeded
        } else {
            HarnessReadiness::Connected
        })
    }

    pub(super) fn claude_turn_login(&self) -> Option<String> {
        if let Some(login) = lock(&self.inner.claude_login).clone() {
            return Some(login);
        }
        self.probe(Harness::ClaudeCode);
        lock(&self.inner.claude_login).clone()
    }

    pub(super) fn observe_claude_result(
        &self,
        login: Option<&str>,
        result: &crate::EngineResult<()>,
    ) -> crate::EngineResult<()> {
        let Some(login) = login else { return Ok(()) };
        let observed = lock(&self.inner.claude_login);
        if observed.as_deref() != Some(login) {
            return Ok(());
        }
        let path = self.claude_rejection_file();
        let rejected = result
            .as_ref()
            .err()
            .and_then(crate::EngineError::get_ref)
            .is_some_and(|e| e.is::<Expired>());
        if rejected {
            crate::store::atomic(&path, login.as_bytes())?;
        } else if result.is_ok() && fs::read_to_string(&path).is_ok_and(|v| v == login) {
            fs::remove_file(&path)?;
            fs::File::open(&self.inner.store.root)?.sync_all()?;
        } else {
            return Ok(());
        }
        self.inner.catalog_stale.store(true, Ordering::Release);
        Ok(())
    }
}
