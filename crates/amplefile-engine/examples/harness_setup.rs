//! Install real external vendor releases only in a temporary profile. The
//! child inherits no credentials, user configuration, display or session bus.
use amplefile_engine::{Engine, Harness, SetupPhase, SetupRequest};
use std::{
    env, fs, io,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
fn main() -> io::Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_none_or(|s| s != "--isolated") {
        let root = tempfile::tempdir()?;
        let home = root.path().join("home");
        fs::create_dir(&home)?;
        let bin = root.path().join("bin");
        fs::create_dir(&bin)?;
        for name in ["node", "npm"] {
            let file = env::split_paths(&env::var_os("PATH").unwrap_or_default())
                .map(|p| p.join(name))
                .find(|p| p.is_file())
                .ok_or_else(|| {
                    io::Error::other("Put the external Node and npm vendor tools on PATH.")
                })?;
            std::os::unix::fs::symlink(file, bin.join(name))?;
        }
        let mut cmd = Command::new(env::current_exe()?);
        cmd.arg("--isolated")
            .args(&args)
            .env_clear()
            .env("HOME", &home)
            .env("TMPDIR", env::temp_dir())
            .env(
                "PATH",
                env::join_paths([bin, PathBuf::from("/usr/bin"), PathBuf::from("/bin")])
                    .map_err(io::Error::other)?,
            );
        for key in [
            "HTTPS_PROXY",
            "HTTP_PROXY",
            "NO_PROXY",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
        ] {
            if let Some(v) = env::var_os(key) {
                cmd.env(key, v);
            }
        }
        let receipt = args
            .iter()
            .position(|v| v == "--receipt")
            .and_then(|i| args.get(i + 1));
        let output = cmd.output()?;
        use std::io::Write;
        io::stdout().write_all(&output.stdout)?;
        io::stderr().write_all(&output.stderr)?;
        if !output.status.success() {
            return Err(io::Error::other("Isolated harness setup gate failed."));
        }
        if let Some(receipt) = receipt {
            use sha2::{Digest, Sha256};
            let mut digest = Sha256::new();
            io::copy(&mut fs::File::open(env::current_exe()?)?, &mut digest)?;
            let body = serde_json::json!({
                "scenario": "fresh-harness-setup",
                "platform": env::consts::OS,
                "architecture": env::consts::ARCH,
                "measuredAt": chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now()).to_rfc3339(),
                "passed": true,
                "source": "crates/amplefile-engine/examples/harness_setup.rs",
                "sourceSha256": format!("{:x}",Sha256::digest(include_bytes!("harness_setup.rs"))),
                "verifierSha256": format!("{:x}",digest.finalize()),
                "observations": String::from_utf8_lossy(&output.stdout).lines().collect::<Vec<_>>(),
                "reproduce": "cargo run --offline -p amplefile-engine --example harness_setup -- antigravity copilot pi --receipt <output.json>",
                "isolation": "temporary empty HOME and application state, clear credential environment, no display or user session bus; only official vendor downloads, no cloud inference"
            });
            let path = std::path::Path::new(receipt);
            let mut f = tempfile::NamedTempFile::new_in(
                path.parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(std::path::Path::new(".")),
            )?;
            serde_json::to_writer_pretty(&mut f, &body)?;
            writeln!(f)?;
            f.persist(path)?;
        }
        return Ok(());
    }
    let home = PathBuf::from(
        env::var_os("HOME").ok_or_else(|| io::Error::other("Expected an empty temporary HOME."))?,
    );
    if !home.starts_with(env::temp_dir())
        || home.file_name() != Some(std::ffi::OsStr::new("home"))
        || fs::read_dir(&home)?.next().is_some()
    {
        return Err(io::Error::other("Expected an empty temporary HOME."));
    }
    let state = home.join("AmpleFile");
    let engine = Engine::open(&state)?;
    let mut installed = Vec::new();
    for name in args[1..].iter().take_while(|s| *s != "--receipt") {
        let h = name.parse::<Harness>()?;
        installed.push(h);
        if !matches!(h, Harness::Antigravity | Harness::Copilot | Harness::Pi) {
            return Err(io::Error::other("Use pi, copilot or antigravity."));
        }
        if engine.executable(h).is_some() {
            return Err(io::Error::other(format!(
                "The fresh environment already has {name}."
            )));
        }
        let accepted = engine
            .setup(h, SetupRequest::Install)?
            .ok_or_else(|| io::Error::other("Installation was not accepted."))?;
        if engine
            .setup(h, SetupRequest::Install)?
            .ok_or_else(|| io::Error::other("Installation was not accepted."))?
            .id
            != accepted.id
        {
            return Err(io::Error::other("Duplicate install dispatched."));
        }
        let until = Instant::now() + Duration::from_secs(320);
        while let Some(s) = engine.setup_state(h) {
            if s.phase == SetupPhase::Failed {
                return Err(io::Error::other(format!("{name}: {:?}", s.error)));
            }
            if Instant::now() > until {
                return Err(io::Error::other("Installation deadline exceeded."));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let p = engine
            .executable(h)
            .ok_or_else(|| io::Error::other("Installed executable was undiscoverable."))?;
        if !p.canonicalize()?.starts_with(&state) {
            return Err(io::Error::other(
                "Installation escaped the disposable profile.",
            ));
        }
        let ver = Command::new(&p)
            .arg("--version")
            .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
            .output()?;
        let r = engine.probe(h);
        if !matches!(
            r.readiness,
            amplefile_engine::HarnessReadiness::ProtocolReady
                | amplefile_engine::HarnessReadiness::SignInNeeded
        ) {
            return Err(io::Error::other(format!(
                "Installed executable failed protocol probe: {r:?}"
            )));
        }
        println!(
            "PASS fresh-profile {} install, duplicate operation, released path and native protocol handshake: {}.",
            h.label(),
            String::from_utf8_lossy(&ver.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim_end_matches('.')
        );
    }
    if !engine.harness_updates(false).is_empty() {
        return Err(io::Error::other(
            "An installation issued an unsolicited update check.",
        ));
    }
    let checks = engine.harness_updates(true);
    for h in installed {
        let check = checks
            .iter()
            .find(|c| c.harness == h)
            .ok_or_else(|| io::Error::other("Missing installed harness update result."))?;
        let invalid_check = || io::Error::other(format!("Invalid version check: {check:?}"));
        if check.owner != amplefile_engine::InstallOwner::AmpleFile || check.error.is_some() {
            return Err(invalid_check());
        }
        let installed = check.installed_version.as_ref().ok_or_else(invalid_check)?;
        let latest = check.latest_version.as_ref().ok_or_else(invalid_check)?;
        if engine
            .setup(
                h,
                SetupRequest::Update {
                    version: installed.clone(),
                },
            )
            .is_ok()
        {
            return Err(io::Error::other("An ineligible reinstall was accepted."));
        }
        println!(
            "PASS {} read-only update check, installed {installed}, vendor {latest}; reinstall refused.",
            h.label()
        );
    }
    engine.shutdown();
    Ok(())
}
