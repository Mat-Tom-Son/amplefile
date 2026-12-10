//! OAuth runs in the selected vendor executable. Neither codes nor the login
//! URL enter the turn store, request graph, receipts or diagnostic text.
use super::{Operation, SetupPhase, private_dir};
use crate::{Engine, Harness, invalid, lock, process::Wire, protocol};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, BufReader, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use url::Url;
fn url_on(value: &str, host: &str) -> Option<Url> {
    if value.len() > 16384 || value.chars().any(char::is_whitespace) {
        return None;
    }
    let u = Url::parse(value).ok()?;
    (u.scheme() == "https"
        && u.host_str() == Some(host)
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
        && u.fragment().is_none())
    .then_some(u)
}
fn unique(url: &Url, key: &str) -> Option<String> {
    let mut all = url.query_pairs().filter(|(k, _)| k == key);
    let v = all.next()?.1.into_owned();
    (!v.is_empty() && all.next().is_none()).then_some(v)
}
fn google_link(value: &str) -> Option<String> {
    let u = url_on(value, "accounts.google.com")?;
    if u.path() != "/o/oauth2/auth"
        || unique(&u, "response_type")? != "code"
        || unique(&u, "redirect_uri")? != "https://antigravity.google/oauth-callback"
    {
        return None;
    }
    unique(&u, "state").filter(|s| s.len() <= 512 && !s.chars().any(char::is_whitespace))
}
pub(super) fn login_response(expected_state: &str, v: &str) -> Option<String> {
    let v = v.trim();
    if expected_state.is_empty() {
        return None;
    }
    if (1..=2048).contains(&v.len())
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_./~-".contains(&c))
    {
        return Some(v.into());
    }
    let url = url_on(v, "antigravity.google")?;
    (url.path() == "/oauth-callback"
        && unique(&url, "state")?.as_str() == expected_state
        && unique(&url, "code").is_some())
    .then(|| v.into())
}
fn open(url: &str) -> crate::EngineResult<()> {
    let command = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "/usr/bin/xdg-open"
    };
    let mut child = Command::new(command)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
pub(super) fn codex(engine: &Engine, op: &Operation) -> crate::EngineResult<()> {
    let program = engine
        .executable(Harness::Codex)
        .ok_or_else(|| invalid("Codex is not installed."))?;
    let home = engine.inner.store.base.join("engine/codex-managed");
    private_dir(&home)?;
    let mut cmd = Command::new(program);
    cmd.env("CODEX_HOME", &home)
        .env("PATH", engine.runtime_path()?)
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY");
    let args = ["app-server", "--listen", "stdio://"].map(Into::into);
    let mut wire = Wire::launch_command(cmd, &args, &home, op.cancel.clone())?;
    protocol::codex_init(&mut wire)?;
    let response = wire.call("account/login/start", json!({"type":"chatgpt"}))?;
    let login = response["loginId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("Codex did not start a login."))?;
    let url = response["authUrl"]
        .as_str()
        .and_then(|url| url_on(url, "auth.openai.com"))
        .ok_or_else(|| invalid("Codex returned an unexpected sign-in address."))?;
    wire.set_cancel(json!({"id":99999,"method":"account/login/cancel","params":{"loginId":login}}));
    op.check()?;
    open(url.as_str())?;
    let deadline = Instant::now() + Duration::from_secs(600);
    loop {
        let v = wire.next(Some(deadline))?;
        if v["method"] == "account/login/completed" && v["params"]["loginId"] == login {
            if v["params"]["success"] != true {
                return Err(invalid("Codex sign-in did not complete.").into());
            }
            break;
        }
    }
    let result = wire.call("account/read", json!({"refreshToken":false}))?;
    if !result["account"].is_object() {
        return Err(invalid("Codex could not verify the signed-in account.").into());
    }
    // A user-installed Codex executable can use the app's account without
    // changing its binary resolution or writing through a personal auth symlink.
    let _guard = lock(&engine.inner.choice_writer);
    let dir = engine.inner.store.base.join("engine/userdata");
    private_dir(&dir)?;
    let path = dir.join("settings.json");
    let mut settings: Value = if path.exists() {
        serde_json::from_slice(&fs::read(&path)?)?
    } else {
        json!({})
    };
    if !settings.is_object()
        || !(settings["providerInstances"].is_null() || settings["providerInstances"].is_object())
    {
        return Err(invalid("The existing harness settings could not be updated.").into());
    }
    let provider = &mut settings["providerInstances"]["codex"];
    if !provider.is_object() {
        *provider = json!({"driver":"codex","enabled":true});
    }
    if !provider["config"].is_object() {
        provider["config"] = json!({});
    }
    provider["config"]["homePath"] = json!(home);
    crate::store::atomic(&path, &serde_json::to_vec_pretty(&settings)?).map_err(Into::into)
}
pub(crate) fn antigravity_profile(base: &Path) -> PathBuf {
    base.join("engine/userdata/providers/antigravity")
        .join(format!("{:x}", Sha256::digest(b"antigravity")))
}
pub(crate) fn antigravity_args(base: &Path, program: &Path) -> Vec<std::ffi::OsString> {
    if program.file_name().is_some_and(|p| p == "antigravity-acp") {
        return vec![];
    }
    vec![
        "acp".into(),
        "--gemini-dir".into(),
        antigravity_profile(base).into(),
        "--app-data-dir".into(),
        "antigravity-acp".into(),
    ]
}
pub(crate) fn antigravity_command(program: &Path, base: &Path) -> crate::EngineResult<Command> {
    let profile = antigravity_profile(base);
    let acp = profile.join("antigravity-acp");
    private_dir(&acp)?;
    let settings = acp.join("settings.json");
    if !settings.exists() {
        crate::store::atomic(&settings, b"{\"auth\":{\"type\":\"oauth-personal\"}}\n")?;
    }
    let mut cmd = Command::new(program);
    for k in [
        "GEMINI_API_KEY",
        "GOOGLE_API_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "GOOGLE_CLOUD_PROJECT",
        "GOOGLE_CLOUD_LOCATION",
        "GOOGLE_CLOUD_QUOTA_PROJECT",
        "GOOGLE_GENAI_USE_VERTEXAI",
        "GCLOUD_PROJECT",
        "CLOUDSDK_CORE_PROJECT",
        "AGY_ACP_CCPA_PROJECT",
        "AGY_ACP_ENABLE_OAUTH",
        "ELECTRON_RUN_AS_NODE",
    ] {
        cmd.env_remove(k);
    }
    cmd.env("GEMINI_HOME", profile)
        .env("AGY_ACP_FORCE_FILE_STORAGE", "1")
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env("BROWSER", "/usr/bin/false")
        .env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0");
    if cfg!(target_os = "linux")
        && std::env::var_os("SSL_CERT_FILE").is_none()
        && std::env::var_os("SSL_CERT_DIR").is_none()
        && let Some(cert) = [
            "/etc/pki/tls/certs/ca-bundle.crt",
            "/etc/ssl/certs/ca-certificates.crt",
        ]
        .into_iter()
        .find(|p| Path::new(p).is_file())
    {
        cmd.env("SSL_CERT_FILE", cert);
    }
    Ok(cmd)
}
pub(super) fn antigravity(engine: &Engine, op: &Operation) -> crate::EngineResult<()> {
    let program = engine
        .executable(Harness::Antigravity)
        .ok_or_else(|| invalid("Antigravity is not installed."))?;
    let profile = antigravity_profile(&engine.inner.store.base);
    let mut child = antigravity_command(&program, &engine.inner.store.base)?
        .args(["acp", "--gemini-dir"])
        .arg(&profile)
        .args(["--app-data-dir", "antigravity-acp", "--login"])
        .current_dir(&profile)
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .expect("The sign-in command is spawned with piped stdout");
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = Vec::new();
        while let Ok(true) = crate::process::read_line(&mut reader, &mut line) {
            if line.len() > 32768 {
                break;
            }
            if let Ok(l) = std::str::from_utf8(&line) {
                let l = l.trim();
                if l.starts_with("https://accounts.google.com/") {
                    let _ = tx.try_send(l.to_owned());
                }
            }
            line.clear();
        }
    });
    let res = (|| {
        let until = Instant::now() + Duration::from_secs(600);
        let mut submitted = false;
        loop {
            op.check()?;
            if Instant::now() >= until {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Google sign-in expired.",
                ));
            }
            if let Ok(value) = rx.try_recv() {
                let state = google_link(&value).ok_or_else(|| {
                    invalid("Antigravity returned an unexpected Google sign-in link.")
                })?;
                if lock(&op.oauth_state).is_none() {
                    open(&value)?;
                    *lock(&op.oauth_state) = Some(state);
                    op.phase(SetupPhase::Code);
                }
            }
            if let Some(code) = lock(&op.code).take() {
                let mut input = child
                    .stdin
                    .take()
                    .ok_or_else(|| invalid("Antigravity is not accepting a sign-in code."))?;
                writeln!(input, "{code}")?;
                submitted = true;
            }
            if let Some(status) = child.try_wait()? {
                return if status.success() && submitted {
                    Ok(())
                } else {
                    Err(invalid("Antigravity could not complete Google sign-in."))
                };
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    })();
    if res.is_err() && child.try_wait()?.is_none() {
        // SAFETY: the unreaped child owns the process group configured at launch.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.wait();
    }
    res?;
    let mut wire = Wire::launch_command(
        antigravity_command(&program, &engine.inner.store.base)?,
        &[
            "acp".into(),
            "--gemini-dir".into(),
            profile.as_os_str().into(),
            "--app-data-dir".into(),
            "antigravity-acp".into(),
        ],
        &profile,
        op.cancel.clone(),
    )?;
    let info = protocol::acp_init(&mut wire)?;
    protocol::authenticate_acp(&mut wire, &info, Harness::Antigravity)?;
    let result = wire.call("session/new", json!({"cwd":profile,"mcpServers":[]}))?;
    if result["sessionId"].as_str().is_none_or(str::is_empty) {
        return Err(invalid("Antigravity could not verify its signed-in session.").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_offered_google_callback_can_settle_code_login() {
        let valid = "https://accounts.google.com/o/oauth2/auth?response_type=code&redirect_uri=https%3A%2F%2Fantigravity.google%2Foauth-callback&state=scope-a";
        assert_eq!(google_link(valid).as_deref(), Some("scope-a"));
        for url in [
            valid.replace("accounts.google.com", "accounts.google.com.example"),
            valid.replace("https://accounts", "https://person@accounts"),
            format!("{valid}&state=scope-b"),
            valid.replace("oauth-callback", "other"),
            valid.replace("https://", "http://"),
        ] {
            assert!(google_link(&url).is_none());
        }
        assert!(
            login_response(
                "scope-a",
                "https://antigravity.google/oauth-callback?code=123&state=scope-a"
            )
            .is_some()
        );
        for bad in [
            "hello\nextra",
            "https://antigravity.google/oauth-callback?code=123&state=scope-b",
            "https://other/oauth-callback?code=1&state=scope-a",
        ] {
            assert!(login_response("scope-a", bad).is_none());
        }
    }
}
