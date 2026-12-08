use amplefile_host::HostClient;
use serde_json::Value;
use std::{
    env, fs, io,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

struct Profile {
    scratch: PathBuf,
    state: PathBuf,
    process: Option<Child>,
}

impl Profile {
    fn new() -> io::Result<Self> {
        let scratch = env::temp_dir().join(format!("amplefile-cli-test-{}", Uuid::new_v4()));
        fs::create_dir(&scratch)?;
        let profile = Self {
            state: scratch.join("state"),
            scratch,
            process: None,
        };
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(profile.state.join("cli/receipts"))?;
        fs::create_dir(profile.scratch.join("home"))?;
        Ok(profile)
    }

    fn command(&self, binary: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(binary);
        command
            .current_dir(&self.scratch)
            .env("HOME", self.scratch.join("home"))
            .env("XDG_RUNTIME_DIR", &self.scratch)
            .env("XDG_CONFIG_HOME", self.scratch.join("home/config"))
            .env("XDG_DATA_HOME", self.scratch.join("home/data"))
            .env("AMPLEFILE_CLI_STATE_DIR", &self.state)
            .env_remove("DBUS_SESSION_BUS_ADDRESS");
        command
    }

    fn start(&mut self) -> io::Result<HostClient> {
        self.process = Some(
            self.command(env::current_exe()?)
                .args(["--exact", "run_test_host", "--ignored", "--nocapture"])
                .stdin(Stdio::null())
                .spawn()?,
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(host) = HostClient::connect(&self.state) {
                return Ok(host);
            }
            if self.process.as_mut().unwrap().try_wait()?.is_some() || Instant::now() >= deadline {
                return Err(io::Error::other("The test host did not start."));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn cli(&self, args: &[&str]) -> io::Result<Output> {
        self.command(env!("CARGO_BIN_EXE_amplefile"))
            .args(args)
            .arg("--json")
            .output()
    }

    fn success(&self, args: &[&str]) -> io::Result<Value> {
        let result = self.cli(args)?;
        assert!(
            result.status.success(),
            "CLI {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(serde_json::from_slice::<Value>(&result.stdout)?["data"].clone())
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        if let Some(mut process) = self.process.take() {
            let graceful = HostClient::connect(&self.state)
                .and_then(|host| host.shutdown())
                .is_ok();
            if !graceful {
                let _ = process.kill();
            }
            let _ = process.wait();
        }
        let _ = fs::remove_dir_all(&self.scratch);
    }
}

#[test]
#[ignore = "Started by integration tests in an isolated subprocess"]
fn run_test_host() -> io::Result<()> {
    amplefile_host::serve(&PathBuf::from(
        env::var_os("AMPLEFILE_CLI_STATE_DIR").unwrap(),
    ))
}

#[test]
fn cli_opens_and_reads_release_receipts() -> io::Result<()> {
    let mut profile = Profile::new()?;
    fs::write(
        profile.state.join("cli/receipts/act.jsonl"),
        include_str!("fixtures/release-act.jsonl"),
    )?;
    let _host = profile.start()?;
    for (id, state, command) in [
        (
            "settings:7c99a5b4-941c-4d39-aa8c-fd811f02cbea",
            "ok",
            "files.delete",
        ),
        (
            "work-ui:28df5437-22de-4146-acfa-cc76af519b44",
            "error",
            "chat.answer",
        ),
        ("81a99761-c423-4d88-a6dc-d8c6bc96bcfb", "ok", "chat.report"),
    ] {
        let data = profile.success(&["receipts", "show", "--id", id])?;
        assert_eq!(data["state"], state);
        assert_eq!(data["requestId"], id);
        assert_eq!(data["receipt"]["requestId"], id);
        assert_eq!(data["receipt"]["command"], command);
        if command == "files.delete" {
            assert_eq!(data["receipt"]["surface"], "main-window");
            assert_eq!(data["receipt"]["detail"], "Deleted one file.");
            assert_eq!(
                data["summary"],
                "files delete ran and succeeded at 2026-01-10T12:00:00.100Z."
            );
        }
    }
    Ok(())
}
