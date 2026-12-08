//! Host-owned, turn-scoped Computer Control. The native Linux backend is derived
//! from the shipped MIT-licensed linux-bridge. See LICENSE-linux-bridge.
use serde_json::{json, Value};
use std::{io, sync::Mutex};

#[cfg(target_os = "linux")]
mod atspi;
#[cfg(target_os = "linux")]
mod error;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod session;
#[cfg(target_os = "linux")]
mod sharing;
#[cfg(target_os = "linux")]
mod state;
#[cfg(target_os = "linux")]
mod transport;
#[cfg(target_os = "linux")]
mod wayland;
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
mod x11_transport;
#[cfg(target_os = "linux")]
use error::{ErrorCode, ProtocolError};

pub fn catalog() -> &'static [Value] {
    use std::sync::LazyLock;
    #[cfg(target_os = "linux")]
    {
        static WAYLAND: LazyLock<Vec<Value>> = LazyLock::new(|| {
            serde_json::from_str(include_str!("catalog.json"))
                .expect("The checked-in Linux catalog contains valid tool schema JSON")
        });
        static WITHOUT_SHARING: LazyLock<Vec<Value>> = LazyLock::new(|| {
            let mut tools = WAYLAND.clone();
            if let Some(roots) = tools.iter_mut().find(|tool| tool["name"] == "find_roots") {
                let kind = &mut roots["inputSchema"]["properties"]["kind"];
                if let Some(values) = kind["enum"].as_array_mut() {
                    values.retain(|value| value != "shared_screen");
                }
                kind["description"] = json!("Filter by root kind.");
            }
            tools
        });
        if x11::SessionKind::detect() == x11::SessionKind::Wayland {
            &WAYLAND
        } else {
            &WITHOUT_SHARING
        }
    }
    #[cfg(target_os = "macos")]
    {
        static MAC: LazyLock<Vec<Value>> = LazyLock::new(|| {
            serde_json::from_str(include_str!("catalog-mac.json"))
                .expect("The checked-in Mac catalog contains valid tool schema JSON")
        });
        &MAC
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    &[]
}

pub struct ComputerControl {
    last_check: Mutex<Value>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    service: session::Service,
}
impl Default for ComputerControl {
    fn default() -> Self {
        Self::new()
    }
}
impl ComputerControl {
    pub fn new() -> Self {
        Self {
            last_check: Mutex::new(if cfg!(target_os = "linux") {
                json!({"state":"unknown","detail":"Check Linux accessibility to use Computer Control."})
            } else if cfg!(target_os = "macos") {
                json!({"state":"unknown","detail":"Check Accessibility and Screen Recording for AmpleFile Computer."})
            } else {
                json!({"state":"unavailable","detail":"Computer Control is unavailable on this platform."})
            }),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            service: session::Service::default(),
        }
    }
    pub fn for_profile(path: &std::path::Path) -> Self {
        #[cfg(target_os = "macos")]
        {
            let mut v = Self::new();
            v.service.mac = std::sync::Arc::new(mac::Bridge::new(Some(path.to_owned())));
            v
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = path;
            Self::new()
        }
    }
    #[cfg(target_os = "linux")]
    pub fn sharing_owner(&self) -> Option<uuid::Uuid> {
        self.service.sharing.owner()
    }

    pub fn sharing_scope_task(&self) -> Option<uuid::Uuid> {
        #[cfg(target_os = "linux")]
        return self.service.sharing.scope_task();
        #[cfg(not(target_os = "linux"))]
        None
    }

    /// Reading Settings never requests permissions, enumerates windows or starts native I/O.
    pub fn status(&self) -> Value {
        let stored = self
            .last_check
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        #[cfg(target_os = "linux")]
        {
            let mut v = stored;
            if x11::SessionKind::detect() == x11::SessionKind::Wayland {
                v["computerSession"] = self.service.sharing.summary();
            }
            if v["state"] == "ready"
                && v["checkedAt"]
                    .as_str()
                    .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
                    .is_some_and(|time| {
                        chrono::Utc::now().signed_duration_since(time)
                            >= chrono::TimeDelta::minutes(5)
                    })
            {
                v["state"] = json!("last_check_passed");
            }
            v["activeSessions"] = json!(self.service.active_sessions());
            v
        }
        #[cfg(target_os = "macos")]
        {
            let mut v = stored;
            v["activeSessions"] = json!(self.service.active_sessions());
            v
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            stored
        }
    }
    pub fn recheck(&self) -> Value {
        #[cfg(target_os = "macos")]
        {
            self.refresh_mac("check");
        }
        #[cfg(target_os = "linux")]
        {
            let diagnostics = session::runtime().and_then(|rt| {
                rt.block_on(async {
                    tokio::time::timeout(std::time::Duration::from_secs(10), linux::diagnostics())
                        .await
                        .map_err(io::Error::other)
                })
            });
            let checked = chrono::Utc::now().to_rfc3339();
            let value = match diagnostics {
                Ok(facts) => {
                    let ready = facts["accessibility"] == true;
                    json!({
                        "state": if ready{"ready"}else{"setup_required"},
                        "detail": if ready{"Linux accessibility is ready."}else{"Enable accessibility in your desktop session and check again."},
                        "checkedAt": checked,
                        "facts": {
                            "supportedOS": true,
                            "platform": "linux",
                            "accessibility": ready,
                            "screenRecording": facts["screenRecording"],
                            "sessionType": facts["sessionType"],
                            "waylandPortal": facts["waylandPortal"]
                        }
                    })
                }
                Err(e) => json!({"state":"unavailable","detail":e.to_string(),"checkedAt":checked}),
            };
            *self.last_check.lock().unwrap_or_else(|p| p.into_inner()) = value;
        }
        self.status()
    }
    #[cfg(target_os = "macos")]
    fn refresh_mac(&self, action: &str) {
        let checked = chrono::Utc::now().to_rfc3339();
        let status = self.service.mac.setup(action).unwrap_or_else(
            |e| json!({"state":"unavailable","detail":e.to_string(),"checkedAt":checked}),
        );
        *self.last_check.lock().unwrap_or_else(|p| p.into_inner()) = status;
    }
    pub fn request_permissions(&self) -> io::Result<Value> {
        #[cfg(target_os = "macos")]
        {
            self.refresh_mac("request");
            Ok(self.status())
        }
        #[cfg(not(target_os = "macos"))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "This platform does not use macOS permissions.",
            ))
        }
    }
    pub fn start_sharing(&self) -> io::Result<Value> {
        #[cfg(target_os = "linux")]
        {
            self.service.sharing.start()?;
            Ok(self.status())
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Desktop sharing is unavailable.",
            ))
        }
    }
    pub fn stop_sharing(&self) -> io::Result<Value> {
        #[cfg(target_os = "linux")]
        {
            self.service.sharing.stop()?;
        }
        Ok(self.status())
    }
    pub fn begin(&self, session: &str) -> io::Result<()> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.service.begin(session)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = session;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Computer Control is unavailable on this platform.",
            ))
        }
    }
    /// The host derives `session` from its authorized active turn.
    pub fn call(&self, session: &str, name: &str, args: Value) -> io::Result<Value> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            self.service.call(session, name, args)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = (session, name, args);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Computer Control is unavailable on this platform.",
            ))
        }
    }
    pub fn close(&self, session: &str) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        self.service.close(session);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let _ = session;
    }
    /// An explicit Stop revokes the owning turn's desktop grant as well as its refs.
    pub fn cancel(&self, session: &str) {
        self.revoke(session)();
    }
    /// Revoke immediately. Invoke the returned shutdown after releasing host locks.
    #[must_use = "Run the returned shutdown after releasing host locks."]
    pub fn revoke(&self, session: &str) -> impl FnOnce() + 'static {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        return self.service.revoke(session);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            let _ = session;
            || {}
        }
    }
    pub fn take_over(&self, session: &str) {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        self.service.take_over(session);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let _ = session;
    }
}
#[cfg(all(test, target_os = "linux"))]
mod session_tests {
    use super::*;
    #[test]
    fn successful_desktop_check_becomes_a_historical_observation() {
        let c = ComputerControl::new();
        let now = chrono::Utc::now();
        for (age, state) in [(10, "ready"), (301, "last_check_passed")] {
            *c.last_check.lock().unwrap() = json!({
                "state": "ready",
                "checkedAt": (now - chrono::TimeDelta::seconds(age)).to_rfc3339()
            });
            assert_eq!(c.status()["state"], state);
        }
        *c.last_check.lock().unwrap() = json!({
            "state": "setup_required",
            "checkedAt": (now - chrono::TimeDelta::minutes(6)).to_rfc3339()
        });
        assert_eq!(c.status()["state"], "setup_required");
    }
    #[test]
    fn only_started_turns_can_use_controls_and_takeover_revokes_them() {
        let c = ComputerControl::new();
        assert!(c.call("old", "inspect_ui", json!({})).is_err());
        c.begin("first").unwrap();
        assert_eq!(c.status()["activeSessions"], json!([]));
        assert!(c
            .call(
                "first",
                "inspect_ui",
                json!({"stateId":"invalid","ref":"@e1"})
            )
            .is_err());
        assert_eq!(c.status()["activeSessions"], json!(["first"]));
        c.take_over("first");
        assert!(c.begin("first").is_err());
        assert_eq!(c.status()["activeSessions"], json!([]));
        c.close("first");
        assert!(c.call("first", "find_roots", json!({})).is_err());
    }
}
