// External Linux pilot. Both implementations are judged at the installed CLI.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn run_text(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn trial(cli: &Path, parent: &Path) -> io::Result<Value> {
    let profile = tempfile::tempdir_in(parent)?.keep();
    let cwd = fs::canonicalize(&profile)?;
    let state = cwd.join("state");
    let mut command = Command::new("timeout");
    command
        .arg("--kill-after=2s")
        .arg("15s")
        .arg(cli)
        .args(["context", "--json"])
        .current_dir(&cwd)
        .env("AMPLEFILE_DISABLE_LOGIN_SHELL_ENV", "1")
        .env("AMPLEFILE_CLI_TIMEOUT_MS", "12000")
        .env("AMPLEFILE_CLI_STATE_DIR", &state)
        .env("AMPLEFILE_DESKTOP_STATE_DIR", &state)
        .env("AMPLEFILE_STATE_DIR", &state)
        .env("XDG_CACHE_HOME", cwd.join("cache"))
        .env("XDG_DATA_HOME", cwd.join("data"))
        .env("XDG_CONFIG_HOME", cwd.join("config"));
    let start = Instant::now();
    let output = command.output()?;
    let ms = start.elapsed().as_secs_f64() * 1_000.0;
    let actual = serde_json::from_slice::<Value>(&output.stdout).ok();
    let expected = json!({"ok":true,"command":"context","data":{
        "cwd":cwd,"connectedFolder":null,"selectedPath":null,"activeSurface":null}});
    let valid = output.status.success() && actual == Some(expected);
    let mut result = json!({"ms":ms,"correct":valid,"exit_code":output.status.code()});
    if !valid {
        result["error"] = json!(if !output.status.success() {
            "CLI failed or timed out"
        } else {
            "Unexpected context JSON"
        });
    }
    Ok(result)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 4 {
        return Err("Usage: amplefile-benchmark CLI DESKTOP BUILD_ID NEW_RECEIPT.json".into());
    }
    let cli = fs::canonicalize(&args[0])?;
    let desktop = fs::canonicalize(&args[1])?;
    let mut receipt = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&args[3])?;
    let root = TempDir::new()?;
    let mut rounds = Vec::new();
    let mut samples = Vec::new();
    for round in 0..22 {
        let result = trial(&cli, root.path())?;
        if round >= 2 {
            samples.push(result["ms"].as_f64().unwrap());
        }
        rounds.push(result);
        // Each invocation has a fresh profile. Let its short-lived host settle between samples.
        std::thread::sleep(Duration::from_millis(1100));
    }
    let passed = rounds.iter().all(|r| r["correct"] == true);
    samples.sort_by(f64::total_cmp);
    let hash = |path: &Path| -> io::Result<String> {
        let mut file = fs::File::open(path)?;
        let mut sha = Sha256::new();
        io::copy(&mut file, &mut sha)?;
        Ok(format!("{:x}", sha.finalize()))
    };
    let cpu = fs::read_to_string("/proc/cpuinfo").ok().and_then(|s| {
        s.lines()
            .find(|l| l.starts_with("model name"))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| v.trim().to_owned())
    });
    let report = json!({
        "schema":1,"scenario":"CLI-01","build_id":args[2].to_string_lossy(),"valid":passed,
        "timestamp_utc":run_text("date",&["-u","+%Y-%m-%dT%H:%M:%SZ"]),
        "environment":{"kernel":run_text("uname",&["-srmo"]),"cpu":cpu,"os":fs::read_to_string("/etc/os-release").ok().and_then(|s|s.lines().find_map(|l|l.strip_prefix("PRETTY_NAME=").map(str::to_string))),
         "filesystem":run_text("stat",&["-f","-c","%T",root.path().to_str().unwrap()]),
         "power_profile":fs::read_to_string("/sys/firmware/acpi/platform_profile").ok().map(|v|v.trim().to_owned()),"display":env::var("DISPLAY").ok()},
        "identity":{"cli":cli,"cli_sha256":hash(&cli)?,"desktop":desktop,"desktop_sha256":hash(&desktop)?,
        "payload_sha256":desktop.parent().map(|p|p.join("resources/app.asar")).filter(|p|p.is_file()).map(|p|hash(&p)).transpose()?,
        "runner_source_sha256":format!("{:x}",Sha256::digest(include_bytes!("main.rs")))},
        "method":"Independent fresh empty profiles; no existing host for this profile; OS caches warm after two warmups. Timer spans external timeout wrapper launch through CLI output and exit. Oracle checks the exact empty-context JSON and cwd. Linux only.",
        "warmups":2,"measured_runs":samples.len(),"rounds":rounds,
        "median_ms":if passed {Some((samples[9]+samples[10])/2.0)} else {None},
        "min_ms":if passed {Some(samples[0])} else {None},"max_ms":if passed {samples.last().copied()} else {None}
    });
    serde_json::to_writer_pretty(&mut receipt, &report)?;
    writeln!(receipt)?;
    if !passed {
        return Err("At least one outcome failed; see receipt".into());
    }
    println!(
        "{} valid timed runs. Median {} ms.",
        samples.len(),
        report["median_ms"]
    );
    Ok(())
}
